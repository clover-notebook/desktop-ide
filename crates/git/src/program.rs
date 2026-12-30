//! Finds Git and runs it.

use std::env;
use std::ffi::OsStr;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::thread;
use std::time::Duration;

use clover_toolchain::compiler::is_only_an_installer;
use clover_toolchain::process;
use clover_words::t;

use crate::own;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Someone stopped it.
    Stopped,
    /// What Git says, without its marks.
    Refused(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Stopped => formatter.write_str(t("it was stopped")),
            Self::Refused(words) => formatter.write_str(words),
        }
    }
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::Refused(t!("Git can't be started: {error}", error))
    }
}

impl Problem {
    fn says(&self, words: &[&str]) -> bool {
        match self {
            Self::Stopped => false,
            Self::Refused(answer) => words.iter().any(|words| answer.contains(words)),
        }
    }

    /// The server has commits that are missing here.
    pub fn is_behind(&self) -> bool {
        self.says(&["(fetch first)", "(non-fast-forward)", "[rejected]"])
    }

    /// The server wants to know who this is.
    pub fn is_locked_out(&self) -> bool {
        self.says(&[
            "could not read Username",
            "could not read Password",
            "terminal prompts disabled",
            "Authentication failed",
            "Permission denied (publickey",
            "Host key verification failed",
        ])
    }

    /// Git would have to overwrite changes that aren't in a commit.
    pub fn needs_a_commit(&self) -> bool {
        self.says(&[
            "would be overwritten by",
            "commit your changes or stash them",
            "contains modified or untracked files",
        ])
    }

    /// Git never removes a folder with submodules by itself.
    pub(crate) fn is_about_submodules(&self) -> bool {
        self.says(&["containing submodules"])
    }

    /// The branch has commits that no other one has.
    pub fn would_lose_commits(&self) -> bool {
        self.says(&["is not fully merged"])
    }

    /// A commit would have nothing in it.
    pub fn changes_nothing(&self) -> bool {
        self.says(&[
            "is now empty",
            "nothing to commit",
            "nothing added to commit",
        ])
    }

    /// Two lines of commits changed the same places.
    pub fn is_conflict(&self) -> bool {
        self.says(&[
            "CONFLICT",
            "could not apply",
            "could not revert",
            "fix conflicts",
            // The changes that were put aside came back, but not without a conflict.
            "Index was not unstashed",
        ])
    }
}

/// Whether a folder belongs to a repository. This only looks for a name, so it is
/// safe for folders that nobody trusts yet.
pub fn root_around(folder: &Path) -> Option<&Path> {
    folder
        .ancestors()
        .find(|folder| folder.join(".git").exists())
}

/// The Git of the computer, or else the one that was downloaded to `shelf`.
pub fn find(shelf: &Path) -> Option<PathBuf> {
    let name = format!("git{}", env::consts::EXE_SUFFIX);
    let path = env::var_os("PATH").unwrap_or_default();
    let usual: Vec<PathBuf> = if cfg!(windows) {
        let folders = ["ProgramFiles", "LOCALAPPDATA"].map(env::var_os);
        let folders = folders.into_iter().flatten().map(PathBuf::from);
        folders
            .flat_map(|folder| [folder.join(r"Git\cmd"), folder.join(r"Programs\Git\cmd")])
            .collect()
    } else {
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
            .map(PathBuf::from)
            .to_vec()
    };
    env::split_paths(&path)
        .chain(usual)
        // Never one that lies in the open folder.
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .find(|program| program.is_file() && !is_only_an_installer(program))
        .or_else(|| own::on_shelf(shelf))
}

/// How to get into a server that the app signed in to.
#[derive(Clone)]
pub struct Access {
    /// Such as `https://github.com`. Git gives the key to no other server.
    pub server: String,
    pub name: String,
    pub key: String,
}

impl fmt::Debug for Access {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "Access to {}", self.server)
    }
}

/// Knows the access that is right at the moment, because keys can end.
pub trait Door: Send + Sync {
    /// This may ask the server, so it can take a while.
    fn access(&self) -> Option<Access>;
}

/// Git asks this for the name and the key. They come in the environment, where other
/// people of the computer can't read them, unlike the options of a program.
const ANSWER: &str = r#"!f() { test "$1" = get && printf 'username=%s\npassword=%s\n' "$CLOVER_GIT_NAME" "$CLOVER_GIT_KEY"; }; f"#;

/// A repository, and the Git to use for it.
#[derive(Clone)]
pub struct Repository {
    program: PathBuf,
    /// The folder with the files.
    pub root: PathBuf,
    /// Where Git keeps what it knows.
    pub data: PathBuf,
    door: Option<Arc<dyn Door>>,
}

impl Repository {
    /// The repository that a folder belongs to.
    pub fn around(program: &Path, folder: &Path) -> Option<Self> {
        let ask = |what: &str| {
            let answer = run(program, folder, &["rev-parse", what], None, &NEVER).ok()?;
            let text = String::from_utf8(answer).ok()?;
            Some(PathBuf::from(text.trim_end_matches(['\r', '\n'])))
        };
        let root = as_opened(folder, ask("--show-toplevel")?);
        // Relative to the folder that was asked about.
        let data = folder.join(ask("--git-dir")?);
        Some(Self {
            program: program.to_owned(),
            root,
            data,
            door: None,
        })
    }

    /// Makes a repository of a folder.
    pub fn create(program: &Path, folder: &Path) -> Result<Self, Problem> {
        run(program, folder, &["init", "-b", "main"], None, &NEVER)?;
        Self::around(program, folder)
            .ok_or_else(|| Problem::Refused(t("The new repository can't be read").into()))
    }

    /// Downloads a repository into a new folder. `percent` tells how far it is.
    pub fn download(
        program: &Path,
        address: &str,
        folder: &Path,
        door: Option<&dyn Door>,
        stop: &AtomicBool,
        percent: &Arc<AtomicU8>,
    ) -> Result<(), Problem> {
        let parent = folder.parent().unwrap_or(folder);
        std::fs::create_dir_all(parent)?;
        // Git removes what it made when it fails by itself, but not when it is stopped.
        let was_there = folder.exists();
        let mut arguments: Vec<&OsStr> = ["clone", "--progress", "--recurse-submodules", "--"]
            .map(OsStr::new)
            .to_vec();
        arguments.extend([OsStr::new(address), folder.as_os_str()]);
        let mut command = command(program, parent, &arguments);
        if let Some(access) = door.and_then(Door::access) {
            open_door(&mut command, &access);
        }
        let result = finish(command, None, stop, Some(percent.clone()));
        if result == Err(Problem::Stopped) && !was_there {
            let _ = std::fs::remove_dir_all(folder);
        }
        result.map(|_| ())
    }

    /// The same repository, which can now get into a server.
    pub fn with_door(mut self, door: Option<Arc<dyn Door>>) -> Self {
        self.door = door;
        self
    }

    pub fn run<S: AsRef<OsStr>>(&self, arguments: &[S]) -> Result<Vec<u8>, Problem> {
        run(&self.program, &self.root, arguments, None, &NEVER)
    }

    /// For what can take long, such as anything with a server.
    pub fn run_until<S: AsRef<OsStr>>(
        &self,
        arguments: &[S],
        stop: &AtomicBool,
    ) -> Result<Vec<u8>, Problem> {
        let mut command = command(&self.program, &self.root, arguments);
        // Hooks of the repository can see the key too, as with any other way to sign
        // in. That is why nothing runs before its folder is trusted.
        if let Some(access) = self.door.as_ref().and_then(|door| door.access()) {
            open_door(&mut command, &access);
        }
        finish(command, None, stop, None)
    }

    /// Asks a server something that no person asked for, so nothing may open a window to
    /// ask for a password.
    pub(crate) fn run_silently<S: AsRef<OsStr>>(
        &self,
        arguments: &[S],
        stop: &AtomicBool,
    ) -> Result<Vec<u8>, Problem> {
        let mut all: Vec<&OsStr> = [
            "-c",
            "core.askPass=",
            "-c",
            "http.lowSpeedLimit=1",
            "-c",
            "http.lowSpeedTime=20",
        ]
        .map(OsStr::new)
        .to_vec();
        all.extend(arguments.iter().map(AsRef::as_ref));
        let mut command = command(&self.program, &self.root, &all);
        if let Some(access) = self.door.as_ref().and_then(|door| door.access()) {
            open_door(&mut command, &access);
        }
        command
            // The usual keeper of passwords on Windows and macOS.
            .env("GCM_INTERACTIVE", "never")
            .env_remove("GIT_ASKPASS")
            .env_remove("SSH_ASKPASS");
        finish(command, None, stop, None)
    }

    pub fn run_with<S: AsRef<OsStr>>(
        &self,
        arguments: &[S],
        input: &[u8],
    ) -> Result<Vec<u8>, Problem> {
        run(&self.program, &self.root, arguments, Some(input), &NEVER)
    }

    /// With a few variables of Git, such as whose name a commit gets.
    pub(crate) fn run_as<S: AsRef<OsStr>>(
        &self,
        arguments: &[S],
        input: &[u8],
        variables: &[(&str, &OsStr)],
    ) -> Result<Vec<u8>, Problem> {
        let mut command = command(&self.program, &self.root, arguments);
        command.envs(variables.iter().copied());
        finish(command, Some(input), &NEVER, None)
    }

    pub fn text<S: AsRef<OsStr>>(&self, arguments: &[S]) -> Result<String, Problem> {
        let answer = self.run(arguments)?;
        Ok(String::from_utf8_lossy(&answer).trim_end().to_owned())
    }

    /// The path of a file as Git writes it. `None` for one outside.
    pub fn name_of(&self, path: &Path) -> Option<String> {
        let name = path.strip_prefix(&self.root).ok()?.to_str()?;
        Some(name.replace('\\', "/"))
    }
}

/// Git follows links and writes paths in its own way. The app needs the root as a
/// part of the path that was opened.
fn as_opened(folder: &Path, root: PathBuf) -> PathBuf {
    let Ok(real) = root.canonicalize() else {
        return root;
    };
    let same = |parent: &&Path| parent.canonicalize().is_ok_and(|parent| parent == real);
    folder.ancestors().find(same).map_or(root, Path::to_owned)
}

static NEVER: AtomicBool = AtomicBool::new(false);

fn run<S: AsRef<OsStr>>(
    program: &Path,
    folder: &Path,
    arguments: &[S],
    input: Option<&[u8]>,
    stop: &AtomicBool,
) -> Result<Vec<u8>, Problem> {
    finish(command(program, folder, arguments), input, stop, None)
}

/// Makes Git use the app's own sign-in for one server, in place of what the computer
/// would ask there.
fn open_door(command: &mut Command, access: &Access) {
    let setting = format!("credential.{}.helper", access.server);
    command
        .env("GIT_CONFIG_COUNT", "2")
        .env("GIT_CONFIG_KEY_0", &setting)
        .env("GIT_CONFIG_VALUE_0", "")
        .env("GIT_CONFIG_KEY_1", &setting)
        .env("GIT_CONFIG_VALUE_1", ANSWER)
        .env("CLOVER_GIT_NAME", &access.name)
        .env("CLOVER_GIT_KEY", &access.key);
}

fn command<S: AsRef<OsStr>>(program: &Path, folder: &Path, arguments: &[S]) -> Command {
    let mut command = process::command(program);
    command
        .current_dir(folder)
        // Looking must not get in the way of a Git that someone runs elsewhere.
        .env("GIT_OPTIONAL_LOCKS", "0")
        // There is nobody at this terminal who could answer.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        // For merges and the like: the message that Git proposes is taken.
        .env("GIT_EDITOR", "true")
        // Names stay as they are.
        .args(["-c", "core.quotePath=false"])
        .args(arguments);
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }
    own::tell_places(&mut command, program);
    command
}

fn finish(
    mut command: Command,
    input: Option<&[u8]>,
    stop: &AtomicBool,
    percent: Option<Arc<AtomicU8>>,
) -> Result<Vec<u8>, Problem> {
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let output = child.stdout.take().map(|pipe| read_all(pipe, None));
    let errors = child.stderr.take().map(|pipe| read_all(pipe, percent));
    let writer = child.stdin.take().zip(input).map(|(mut pipe, input)| {
        let input = input.to_vec();
        // Git may say much before it has read all, so this can't come first.
        thread::spawn(move || {
            let _ = pipe.write_all(&input);
        })
    });
    let status = wait(&mut child, stop)?;
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    let read = |reader: Option<thread::JoinHandle<Vec<u8>>>| {
        let bytes = reader.and_then(|reader| reader.join().ok());
        bytes.unwrap_or_default()
    };
    let (output, errors) = (read(output), read(errors));
    if status {
        return Ok(output);
    }
    let words = plain(&String::from_utf8_lossy(&errors));
    // Some refusals, such as those of a merge, are no errors for Git.
    Err(Problem::Refused(if words.is_empty() {
        plain(&String::from_utf8_lossy(&output))
    } else {
        words
    }))
}

fn wait(child: &mut Child, stop: &AtomicBool) -> Result<bool, Problem> {
    let mut pause = Duration::from_millis(1);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Problem::Stopped);
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    }
}

fn read_all(
    mut pipe: impl Read + Send + 'static,
    percent: Option<Arc<AtomicU8>>,
) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let Some(percent) = percent else {
            let _ = pipe.read_to_end(&mut bytes);
            return bytes;
        };
        let mut part = [0; 1024];
        while let Ok(count @ 1..) = pipe.read(&mut part) {
            bytes.extend_from_slice(&part[..count]);
            let last = &bytes[bytes.len().saturating_sub(200)..];
            if let Some(done) = how_far(&String::from_utf8_lossy(last)) {
                percent.store(done, Ordering::Relaxed);
            }
        }
        bytes
    })
}

/// Git writes "Receiving objects:  45% (9/20)" over and over. The other steps are
/// short.
fn how_far(words: &str) -> Option<u8> {
    let (_, rest) = words.rsplit_once("Receiving objects:")?;
    rest.split_once('%')?.0.trim().parse().ok()
}

/// Git's words without the hints about its commands and the marks before lines.
fn plain(words: &str) -> String {
    let lines = words.lines().filter(|line| !line.starts_with("hint:"));
    let lines = lines.map(|line| {
        // Progress is written over itself.
        let line = line.rsplit('\r').next().unwrap_or(line);
        let marks = ["fatal: ", "error: ", "remote: "];
        let mark = marks.iter().find_map(|mark| line.strip_prefix(mark));
        mark.unwrap_or(line).trim_end()
    });
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_git_says_in_plain_words() {
        assert_eq!(
            plain(
                "error: failed to push some refs\nhint: Updates were rejected\nhint: See the note\n"
            ),
            "failed to push some refs"
        );
        assert_eq!(
            plain("fatal: not a git repository\n"),
            "not a git repository"
        );
        assert_eq!(plain("50%\r100%, done.\n"), "100%, done.");
        let words = "Receiving objects:   5% (1/20)\rReceiving objects:  45% (9/20)\rRes";
        assert_eq!(how_far(words), Some(45));
        assert_eq!(how_far("Receiving objects:   5"), None);
    }
}
