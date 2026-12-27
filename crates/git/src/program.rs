//! Finds Git and runs it.

use std::env;
use std::ffi::OsStr;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use clover_toolchain::compiler::apple_tools_installed;
use clover_toolchain::process;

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
            Self::Stopped => formatter.write_str("it was stopped"),
            Self::Refused(words) => formatter.write_str(words),
        }
    }
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::Refused(format!("Git can't be started: {error}"))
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
        ])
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

/// The Git of the computer, if it has one.
pub fn find() -> Option<PathBuf> {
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
}

/// On a Mac without Apple's tools, this file only opens their installer.
fn is_only_an_installer(program: &Path) -> bool {
    cfg!(target_os = "macos") && program.starts_with("/usr/bin") && !apple_tools_installed()
}

/// A repository, and the Git to use for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    program: PathBuf,
    /// The folder with the files.
    pub root: PathBuf,
    /// Where Git keeps what it knows.
    pub data: PathBuf,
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
        })
    }

    /// Makes a repository of a folder.
    pub fn create(program: &Path, folder: &Path) -> Result<Self, Problem> {
        run(program, folder, &["init", "-b", "main"], None, &NEVER)?;
        Self::around(program, folder)
            .ok_or_else(|| Problem::Refused("The new repository can't be read".into()))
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
        run(&self.program, &self.root, arguments, None, stop)
    }

    pub fn run_with<S: AsRef<OsStr>>(
        &self,
        arguments: &[S],
        input: &[u8],
    ) -> Result<Vec<u8>, Problem> {
        run(&self.program, &self.root, arguments, Some(input), &NEVER)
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
        // Some answers are recognized by their words. Names stay as they are.
        .env("LANGUAGE", "en")
        .args(["-c", "core.quotePath=false"])
        .args(arguments)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }
    let mut child = command.spawn()?;
    let output = child.stdout.take().map(read_all);
    let errors = child.stderr.take().map(read_all);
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

fn read_all(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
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
    }
}
