//! The compilers inside of WSL, the Linux in Windows. A program of it is named by the
//! path that Windows has for it, such as `\\wsl.localhost\Ubuntu\usr\bin\gcc`. `wrap` then
//! has WSL start it, with the names of files that Linux knows, and what it says comes back
//! with those of Windows. So the rest of the app needs to know little about it.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::compiler::{self, Compiler};
use crate::language::Language;
use crate::process;

/// How Windows names the files of all Linux systems. Older versions only know the second.
const ROOTS: [&str; 2] = [r"\\wsl.localhost\", r"\\wsl$\"];
/// These belong to other programs and have no compiler.
const NOT_FOR_PEOPLE: [&str; 3] = ["docker-desktop", "rancher-desktop", "podman-"];
/// Where programs with checks and people have their files, apart from the disks of Windows.
const PLACES: [&str; 7] = [
    "/home/", "/root/", "/opt/", "/tmp/", "/srv/", "/var/", "/work/",
];

/// Options that have the name of a file right behind them, such as `-Ifolder`.
const GLUED: [&str; 7] = ["-I", "-L", "-o", "-B", "-iquote", "-isystem", "-idirafter"];
/// Runs a program and everything that it starts until its input ends. Windows can only stop
/// what is its own. It is one line, so the shell knows all of it before it starts.
const UNTIL_INPUT_ENDS: &str = "{ exec 3<&0; setsid \"$@\" </dev/null 3<&- & all=$!; \
    (cat <&3; kill -TERM -$all; sleep 2; kill -KILL -$all) >/dev/null 2>&1 & guard=$!; \
    wait $all; code=$?; kill $guard; exit $code; }\n";

/// One Linux of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wsl {
    pub distribution: String,
    /// How Windows names its files, such as `\\wsl.localhost\Ubuntu`.
    root: String,
    /// Where it has the disks of Windows, usually `/mnt/`.
    drives: String,
}

/// What only a compiler in WSL has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inside {
    pub distribution: String,
    /// The folders of its own headers, by the names of Windows. clangd can't ask it.
    c: Vec<String>,
    cpp: Vec<String>,
}

impl Inside {
    /// Has Clang, and so clangd, read its headers instead of its own.
    pub fn flags_for_clang(&self, target: &str, language: Language) -> Vec<String> {
        let folders = match language {
            Language::C => &self.c,
            Language::Cpp => &self.cpp,
        };
        let mut flags = vec![format!("--target={target}"), "-nostdlibinc".to_owned()];
        for folder in folders {
            flags.extend(["-isystem".to_owned(), folder.clone()]);
        }
        flags
    }
}

impl Wsl {
    /// The one that a file belongs to.
    pub fn of(path: &Path) -> Option<Self> {
        let path = without_mark(path.to_str()?);
        let path = path.as_str();
        let start = ROOTS.iter().find(|start| begins_with(path, start))?;
        let rest = &path[start.len()..];
        let name = rest.split(['\\', '/']).next().filter(|it| !it.is_empty())?;
        Some(Self {
            distribution: name.to_owned(),
            root: path[..start.len() + name.len()].to_owned(),
            drives: drives(name),
        })
    }

    /// The one in which this command starts something, as [`Self::start`] makes it.
    pub fn of_start(program: &Path, arguments: &[OsString]) -> Option<Self> {
        let [option, distribution, ..] = arguments else {
            return None;
        };
        let is_start = option == "-d" && program == program_of_windows();
        is_start.then(|| {
            Self::of(Path::new(&format!(
                "{}{}",
                ROOTS[0],
                distribution.to_str()?
            )))
        })?
    }

    /// The place in Windows of a file that Linux names, whatever it is.
    pub fn file(&self, inside: &str) -> PathBuf {
        if is_place(inside) {
            return inside.into();
        }
        let known = self.outside(inside);
        match known.starts_with('/') && !known.starts_with("//") {
            true => self.path(&known),
            false => known.into(),
        }
    }

    /// A program that is installed there, which `sudo apt install` puts in one of these.
    pub fn program(&self, name: &str) -> Option<PathBuf> {
        let mut places = self.programs().into_iter().map(|folder| folder.join(name));
        places.find(|place| is_there(place))
    }

    /// The folders for programs that people install.
    pub fn programs(&self) -> [PathBuf; 2] {
        ["/usr/local/bin", "/usr/bin"].map(|folder| self.path(folder))
    }

    /// Changes a list in the form of `compile_commands.json` so that Windows finds its files.
    pub fn commands_outside(&self, commands: &mut [Value]) {
        for entry in commands {
            for name in ["directory", "file", "output"] {
                if let Some(path) = entry[name].as_str().filter(|path| path.starts_with('/')) {
                    entry[name] = forward(&self.file(path)).into();
                }
            }
            if let Some(command) = entry["command"].as_str() {
                let words = split(command).into_iter();
                let words: Vec<_> = words.map(|word| quoted(&self.option(&word))).collect();
                entry["command"] = words.join(" ").into();
            }
        }
    }

    /// One word of such a command.
    fn option(&self, word: &str) -> String {
        let start = GLUED.iter().find(|start| word.starts_with(**start));
        let (start, path) = word.split_at(start.map_or(0, |start| start.len()));
        match path.starts_with('/') {
            true => format!("{start}{}", forward(&self.file(path))),
            false => word.to_owned(),
        }
    }

    /// The path of Windows for one of Linux.
    fn path(&self, inside: &str) -> PathBuf {
        PathBuf::from(format!("{}{}", self.root, inside.replace('/', r"\")))
    }

    /// The name in Linux of a file, if it can reach it.
    fn name_of(&self, path: &str) -> Option<String> {
        let path = without_mark(path);
        let path = path.as_str();
        if is_drive(path) {
            let drive = path[..1].to_lowercase();
            return Some(format!(
                "{}{drive}{}",
                self.drives,
                path[2..].replace('\\', "/")
            ));
        }
        let path = path.replace('/', r"\");
        ROOTS.iter().find_map(|start| {
            let whole = format!("{start}{}", self.distribution);
            let rest = path.get(whole.len()..)?;
            let is_here = begins_with(&path, &whole) && (rest.is_empty() || rest.starts_with('\\'));
            is_here.then(|| match rest {
                "" => "/".to_owned(),
                _ => rest.replace('\\', "/"),
            })
        })
    }

    /// An option or a value with the names of files that Linux has for them.
    pub fn inside(&self, text: &str) -> String {
        // What a macro stands for is a part of the program.
        if text.starts_with("-D") {
            return text.to_owned();
        }
        let is_list = text.starts_with("-Wl,");
        let mut made = String::new();
        let mut rest = text;
        let mut before = None;
        if let Some(start) = GLUED.iter().find(|start| text.starts_with(**start)) {
            made.push_str(start);
            rest = &text[start.len()..];
        }
        while let Some(first) = rest.chars().next() {
            let can_start = matches!(before, None | Some('=' | ',' | '"' | '\''));
            if can_start && is_place(rest) {
                let end = match before {
                    Some(quote @ ('"' | '\'')) => rest.find(quote),
                    _ if is_list => rest.find(','),
                    _ => None,
                };
                let (path, after) = rest.split_at(end.unwrap_or(rest.len()));
                match self.name_of(path) {
                    Some(name) => made.push_str(&name),
                    None => made.push_str(path),
                }
                rest = after;
                before = None;
                if let Some(next) = rest.chars().next() {
                    made.push(next);
                    before = Some(next);
                    rest = &rest[next.len_utf8()..];
                }
                continue;
            }
            made.push(first);
            before = Some(first);
            rest = &rest[first.len_utf8()..];
        }
        made
    }

    /// What a tool said, with names of files that Windows can open. They keep the strokes
    /// of Linux, because lists for Make have others before spaces.
    pub fn outside(&self, text: &str) -> String {
        if !text.contains('/') {
            return text.to_owned();
        }
        let root = self.root.replace('\\', "/");
        let mut made = String::with_capacity(text.len());
        let mut before = None;
        let mut rest = text;
        while let Some(at) = rest.find('/') {
            made.push_str(&rest[..at]);
            before = rest[..at].chars().next_back().or(before);
            rest = &rest[at..];
            // Addresses of files have one stroke more before a drive.
            let is_address = made.ends_with("file://");
            let can_start = is_address
                || before.is_none_or(|it| it.is_whitespace() || "\"'`(<[=:,;‘“".contains(it));
            let drive = rest.strip_prefix(&*self.drives).filter(|rest| {
                let mut letters = rest.chars();
                letters.next().is_some_and(|it| it.is_ascii_lowercase())
                    && letters.next() == Some('/')
            });
            if let Some(after) = drive.filter(|_| can_start) {
                if is_address {
                    made.push('/');
                }
                made.push(after.as_bytes()[0].to_ascii_uppercase().into());
                made.push(':');
                rest = &after[1..];
            } else if can_start && has_files(rest) {
                made.push_str(&root);
            }
            made.push('/');
            before = Some('/');
            rest = &rest[1..];
        }
        made.push_str(rest);
        made
    }

    /// What starts a program there. It only gets these variables, none of Windows.
    pub fn start(
        &self,
        program: &Path,
        variables: impl IntoIterator<Item = (String, String)>,
    ) -> (PathBuf, Vec<OsString>) {
        let mut arguments: Vec<OsString> = ["-d", &self.distribution, "--exec", "/usr/bin/env"]
            .map(Into::into)
            .into();
        arguments.extend(
            variables
                .into_iter()
                .map(|(name, value)| format!("{name}={}", self.inside(&value)).into()),
        );
        arguments.push(self.inside(&program.to_string_lossy()).into());
        (program_of_windows(), arguments)
    }
}

/// Whether there is such a file. Windows can't follow the links of Linux, but it sees them.
pub fn is_there(file: &Path) -> bool {
    file.symlink_metadata().is_ok_and(|it| !it.is_dir())
}

/// The signal that ended a program in WSL, which only says it with its number.
pub fn signal(starter: &Path, code: Option<i32>) -> Option<i32> {
    let is_signal = |code: &i32| (129..160).contains(code);
    let code = code.filter(is_signal)?;
    let name = starter.file_name()?;
    name.eq_ignore_ascii_case("wsl.exe").then_some(code - 128)
}

/// Compilers and CMake write these strokes, also on Windows.
fn forward(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The words of a command as a shell reads them.
fn split(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut letters = command.chars().peekable();
    while let Some(letter) = letters.next() {
        match (letter, quote) {
            ('\'' | '"', None) => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            (_, Some(open)) if open == letter => quote = None,
            ('\\', None) => word.get_or_insert_default().extend(letters.next()),
            ('\\', Some('"')) => {
                let next = letters.next_if(|next| matches!(next, '"' | '\\' | '$' | '`'));
                word.get_or_insert_default().push(next.unwrap_or('\\'));
            }
            (_, None) if letter.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

/// A word that Windows and a shell read in the same way.
fn quoted(word: &str) -> String {
    let is_plain = |letter: char| letter.is_alphanumeric() || "-_./:=+,@%~".contains(letter);
    match !word.is_empty() && word.chars().all(is_plain) {
        true => word.to_owned(),
        false => format!("\"{}\"", word.replace('"', "\\\"")),
    }
}

/// Windows puts `\\?\` before the real name of a file, and `\\?\UNC\` where that starts with
/// two strokes.
fn without_mark(path: &str) -> String {
    match path.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => rest.to_owned(),
        },
        None => path.to_owned(),
    }
}

/// Whether two texts begin in the same way, for names whose capitals don't count.
fn begins_with(text: &str, start: &str) -> bool {
    let begin = text.get(..start.len());
    begin.is_some_and(|begin| begin.eq_ignore_ascii_case(start))
}

fn is_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn is_place(text: &str) -> bool {
    is_drive(text) || text.starts_with(r"\\") || text.starts_with("//")
}

/// Whether a path names a file that people open. The compiler's own programs and libraries
/// only stand in messages that others read.
fn has_files(path: &str) -> bool {
    if path.starts_with("/usr/") {
        let end = path.find(|it: char| it.is_whitespace() || it == ':');
        return path[..end.unwrap_or(path.len())].contains("/include/");
    }
    PLACES.iter().any(|place| path.starts_with(place))
}

fn program_of_windows() -> PathBuf {
    let windows = env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    windows.join("System32").join("wsl.exe")
}

/// Where a Linux has the disks of Windows. People can change it, so it is asked once.
fn drives(distribution: &str) -> String {
    static KNOWN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(drives) = known.get(distribution) {
        return drives.clone();
    }
    let usual = "/mnt/".to_owned();
    if cfg!(not(windows)) {
        return usual;
    }
    let mut command = process::command(&program_of_windows());
    command.args(["-d", distribution, "--exec", "wslpath", "-u", "C:/"]);
    let answer = process::run(command, &AtomicBool::new(false))
        .ok()
        .flatten();
    let Some(answer) = answer.filter(|answer| answer.status.success()) else {
        // It may only be slow to start, so the next one asks again.
        return usual;
    };
    let place = answer.output.trim().trim_end_matches('/');
    let drives = place.strip_suffix('c').map_or(usual, str::to_owned);
    known.insert(distribution.to_owned(), drives.clone());
    drives
}

/// The same as `wrap` for a program that starts others, such as Ninja. All of them end when
/// its input does, which has to begin with the text that comes back.
pub fn wrap_with_all(command: Command) -> (Command, Option<(Wsl, &'static str)>) {
    let (command, wsl) = wrap_behind(command, &["/bin/sh", "-s"]);
    (command, wsl.map(|wsl| (wsl, UNTIL_INPUT_ENDS)))
}

/// Changes the start of a program in WSL so that Windows can do it. Every other command
/// stays as it is.
pub fn wrap(command: Command) -> (Command, Option<Wsl>) {
    wrap_behind(command, &[])
}

/// `starter` is what starts the program there.
fn wrap_behind(command: Command, starter: &[&str]) -> (Command, Option<Wsl>) {
    let Some(wsl) = Wsl::of(Path::new(command.get_program())) else {
        return (command, None);
    };
    let variables = command.get_envs().filter_map(|(name, value)| {
        let (name, value) = (name.to_str()?, value?.to_str()?);
        // The folders of Windows are of no use there.
        let value = match name.ends_with("FLAGS") {
            // These are lists of options.
            true => {
                let options = value.split(' ').map(|option| wsl.inside(option));
                options.collect::<Vec<_>>().join(" ")
            }
            false => value.to_owned(),
        };
        (!name.eq_ignore_ascii_case("PATH")).then(|| (name.to_owned(), value))
    });
    let (program, mut first) = wsl.start(Path::new(command.get_program()), variables);
    let last = first.len() - 1;
    first.splice(last..last, starter.iter().map(Into::into));
    let mut wrapped = process::command(&program);
    wrapped.args(first);
    wrapped.args(command.get_args().map(|it| match it.to_str() {
        Some(text) => wsl.inside(text).into(),
        None => it.to_owned(),
    }));
    if let Some(folder) = command.get_current_dir() {
        // WSL starts in the same folder by itself.
        wrapped.current_dir(folder);
    }
    (wrapped, Some(wsl))
}

/// Asks for everything at once, because each start takes a moment.
const QUESTION: &str = r#"
for pair in "clang clang++" "gcc g++"; do
  set -- $pair
  c=$(command -v "$1") && cpp=$(command -v "$2") || continue
  echo "== $c $cpp"
  "$1" -xc -E -v /dev/null 2>&1
  echo "=="
  "$2" -xc++ -E -v /dev/null 2>&1
done
echo "== end"
"#;

/// The answers of before. To ask again starts the Linux, which takes some seconds and
/// much memory, also for people who never use it here.
#[derive(Default, Serialize, Deserialize)]
struct Known {
    /// For each Linux what it answered, and the state of it back then.
    answers: BTreeMap<String, (String, String)>,
}

/// All compilers in WSL. `memory` is a file for what is known about them.
pub fn find(memory: &Path) -> Vec<Compiler> {
    let all = distributions();
    if all.is_empty() {
        return Vec::new();
    }
    let known = fs::read_to_string(memory).unwrap_or_default();
    let mut known: Known = serde_json::from_str(&known).unwrap_or_default();
    let mut answers = BTreeMap::new();
    let mut found = Vec::new();
    for (name, state) in all {
        let before = known.answers.remove(&name).filter(|(of, _)| *of == state);
        let answer = before.or_else(|| Some((state, ask(&name).ok()??)));
        if let Some(answer) = answer {
            found.extend(read(&name, &answer.1));
            answers.insert(name, answer);
        }
    }
    if let Ok(text) = serde_json::to_string(&Known { answers }) {
        // Without it, the next start only asks again.
        let _ = fs::write(memory, text);
    }
    found
}

fn ask(distribution: &str) -> io::Result<Option<String>> {
    let mut command = process::command(&program_of_windows());
    command.args(["-d", distribution, "--exec", "/bin/sh", "-s"]);
    let answer = process::run_with(command, &AtomicBool::new(false), QUESTION.as_bytes())?;
    let text = answer.map(|answer| answer.output);
    Ok(text.filter(|text| text.contains("== end")))
}

fn read(distribution: &str, answer: &str) -> Vec<Compiler> {
    let start = ROOTS.into_iter().find(|start| {
        let folder = format!(r"{start}{distribution}\usr");
        Path::new(&folder).is_dir()
    });
    let wsl = Wsl {
        distribution: distribution.to_owned(),
        root: format!("{}{distribution}", start.unwrap_or(ROOTS[0])),
        drives: String::new(),
    };
    let parts = answer.split("== ").skip(1);
    let mut found = Vec::new();
    for part in parts {
        let Some((names, rest)) = part.split_once('\n') else {
            continue;
        };
        let Some((c, cpp)) = names.trim().split_once(' ') else {
            continue;
        };
        let (of_c, of_cpp) = rest.split_once("==\n").unwrap_or((rest, ""));
        let folders = |text| {
            let all = headers(text).into_iter();
            all.map(|it| wsl.path(it).to_string_lossy().into_owned())
                .collect()
        };
        let known = compiler::describe(of_c, wsl.path(c), wsl.path(cpp), false);
        found.extend(known.map(|known| Compiler {
            wsl: Some(Inside {
                distribution: distribution.to_owned(),
                c: folders(of_c),
                cpp: folders(of_cpp),
            }),
            ..known
        }));
    }
    found
}

/// The folders that a compiler lists with `-v`, without those that only fit itself.
fn headers(text: &str) -> Vec<&str> {
    let list = text.split_once("#include <...> search starts here:\n");
    let list = list.map_or("", |(_, rest)| rest);
    let lines = list.lines().take_while(|line| line.starts_with(' '));
    let folders = lines.map(str::trim).filter(|folder| {
        let is_own = (folder.contains("/gcc/") || folder.contains("/clang/"))
            && (folder.ends_with("/include") || folder.ends_with("/include-fixed"));
        !is_own
    });
    folders.collect()
}

/// The names of all Linux systems, each with what changes when someone installs in it.
#[cfg(windows)]
fn distributions() -> Vec<(String, String)> {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let Ok(all) = windows_registry::CURRENT_USER.open(key) else {
        return Vec::new();
    };
    let Ok(names) = all.keys() else {
        return Vec::new();
    };
    let found = names.filter_map(|id| {
        let one = all.open(id).ok()?;
        let name = one.get_string("DistributionName").ok()?;
        let of_others = NOT_FOR_PEOPLE.iter().any(|start| name.starts_with(start));
        let place = PathBuf::from(one.get_string("BasePath").unwrap_or_default());
        (!of_others).then(|| (name, state(&place)))
    });
    found.collect()
}

#[cfg(not(windows))]
fn distributions() -> Vec<(String, String)> {
    let _ = (NOT_FOR_PEOPLE, state(Path::new("")));
    Vec::new()
}

/// A day later, or after it was installed again, it may have another compiler.
fn state(place: &Path) -> String {
    let made = fs::metadata(place).and_then(|facts| facts.created()).ok();
    let since = |time: std::time::SystemTime| {
        let passed = time.duration_since(std::time::UNIX_EPOCH);
        passed.map_or(0, |passed| passed.as_secs())
    };
    let day = since(std::time::SystemTime::now()) / (24 * 60 * 60);
    format!("{day} {}", made.map_or(0, since))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ubuntu() -> Wsl {
        Wsl::of(Path::new(r"\\wsl.localhost\Ubuntu\usr\bin\gcc")).unwrap()
    }

    #[test]
    fn knows_what_ended_a_program() {
        let starter = Path::new("wsl.exe");
        assert_eq!(signal(starter, Some(139)), Some(11));
        assert_eq!(signal(starter, Some(3)), None);
        assert_eq!(signal(Path::new("app.exe"), Some(139)), None);
    }

    #[test]
    fn knows_what_is_in_wsl() {
        assert_eq!(ubuntu().distribution, "Ubuntu");
        assert_eq!(
            Wsl::of(Path::new(r"\\WSL$\Debian")).unwrap().distribution,
            "Debian"
        );
        for other in [
            r"C:\gcc.exe",
            r"\\server\share\gcc",
            r"\\wsl.localhost\",
            "/usr/bin/gcc",
        ] {
            assert_eq!(Wsl::of(Path::new(other)), None, "{other}");
        }
    }

    #[test]
    fn names_files_as_linux_does() {
        for (windows, linux) in [
            (r"C:\my code\é.c", "/mnt/c/my code/é.c"),
            (r"\\?\D:\a.c", "/mnt/d/a.c"),
            (r"\\?\UNC\wsl.localhost\Ubuntu\home\a.c", "/home/a.c"),
            (r"-IC:\inc", "-I/mnt/c/inc"),
            (r"-iquoteC:\a b", "-iquote/mnt/c/a b"),
            (r"-Iinclude", "-Iinclude"),
            (r"\\wsl.localhost\Ubuntu\home\me\a.c", "/home/me/a.c"),
            (r"//wsl$/ubuntu/home/me/a.c", "/home/me/a.c"),
            (
                r"\\wsl.localhost\Ubuntu2\a.c",
                r"\\wsl.localhost\Ubuntu2\a.c",
            ),
            (r"-Wl,-rpath,C:\a,-z,now", "-Wl,-rpath,/mnt/c/a,-z,now"),
            (r"-Wl,-rpath,\$ORIGIN", r"-Wl,-rpath,\$ORIGIN"),
            (r#"-DHOME="C:\x""#, r#"-DHOME="C:\x""#),
            (
                r#"log_path="C:\a b\report":print_stacktrace=1"#,
                r#"log_path="/mnt/c/a b/report":print_stacktrace=1"#,
            ),
            ("-std=c++23", "-std=c++23"),
            ("a//b", "a//b"),
        ] {
            assert_eq!(ubuntu().inside(windows), linux);
        }
    }

    #[test]
    fn changes_what_a_build_tool_wrote() {
        let mut commands = [serde_json::json!({
            "directory": "/mnt/c/a b/build",
            "command": "/usr/bin/cc -DNAME=\\\"x\\\" '-DT=a b' -I/opt/kit -I\"/mnt/c/a b\" -Iown -o m.o -c /mnt/c/a\\ b/m.c",
            "file": "/mnt/c/a b/m.c",
        })];
        ubuntu().commands_outside(&mut commands);
        // Once more changes nothing.
        ubuntu().commands_outside(&mut commands);
        assert_eq!(commands[0]["directory"], "C:/a b/build");
        assert_eq!(commands[0]["file"], "C:/a b/m.c");
        assert_eq!(
            commands[0]["command"],
            r#"//wsl.localhost/Ubuntu/usr/bin/cc "-DNAME=\"x\"" "-DT=a b" -I//wsl.localhost/Ubuntu/opt/kit "-IC:/a b" -Iown -o m.o -c "C:/a b/m.c""#
        );
    }

    #[test]
    fn starts_a_tool_with_all_that_belongs_to_it() {
        let mut command = process::command(Path::new(r"\\wsl.localhost\Ubuntu\usr\bin\ninja"));
        command.env("LDFLAGS", r"-pg C:\a\sampler.o").arg(r"C:\a b");
        let (command, wsl) = wrap_with_all(command);
        assert!(wsl.is_some());
        let words: Vec<_> = command.get_args().map(|it| it.to_str().unwrap()).collect();
        assert!(
            words.contains(&"LDFLAGS=-pg /mnt/c/a/sampler.o"),
            "{words:?}"
        );
        assert_eq!(
            words[words.len() - 4..],
            ["/bin/sh", "-s", "/usr/bin/ninja", "/mnt/c/a b"]
        );
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn everything_ends_with_the_input() {
        use std::io::{Read, Write};
        use std::process::Stdio;
        let start = |line: &str| {
            let mut child = Command::new("/bin/sh")
                .args(["-s", "/bin/sh", "-c", line, "x", "a \"b\" $HOME"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut input = child.stdin.take().unwrap();
            input.write_all(UNTIL_INPUT_ENDS.as_bytes()).unwrap();
            (child, input)
        };
        let (mut child, input) = start("echo \"$1\"; exit 7");
        let mut said = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut said)
            .unwrap();
        assert_eq!(said, "a \"b\" $HOME\n");
        assert_eq!(child.wait().unwrap().code(), Some(7));
        drop(input);

        let began = std::time::Instant::now();
        let (mut child, input) = start("sleep 30 & sleep 30");
        drop(input);
        // The pipe is open until the last of them has ended.
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut said)
            .unwrap();
        child.wait().unwrap();
        assert!(began.elapsed().as_secs() < 20);
    }

    #[test]
    fn names_files_as_windows_does() {
        for (linux, windows) in [
            ("/mnt/c/a/m.c:3:1: error: x", "C:/a/m.c:3:1: error: x"),
            (
                "\"/mnt/c/a.txt;8;add_test;/mnt/c/a.txt;0;\"",
                "\"C:/a.txt;8;add_test;C:/a.txt;0;\"",
            ),
            (
                "In file included from /mnt/c/a.c:1:",
                "In file included from C:/a.c:1:",
            ),
            (r"m.o: /mnt/c/my\ code/m.c \", r"m.o: C:/my\ code/m.c \"),
            (
                "/usr/bin/ld: /mnt/c/m.o: in function",
                "/usr/bin/ld: C:/m.o: in function",
            ),
            (
                "/usr/include/stdio.h:3: note",
                "//wsl.localhost/Ubuntu/usr/include/stdio.h:3: note",
            ),
            ("‘/home/me/a.h’", "‘//wsl.localhost/Ubuntu/home/me/a.h’"),
            ("x /b/ y = 1/mnt/c/2", "x /b/ y = 1/mnt/c/2"),
            ("https://gcc.gnu.org/home/x", "https://gcc.gnu.org/home/x"),
            ("nothing", "nothing"),
            ("\"file:///mnt/c/a%20b.c\"", "\"file:///C:/a%20b.c\""),
            (
                "\"file:///home/a.c\"",
                "\"file:////wsl.localhost/Ubuntu/home/a.c\"",
            ),
        ] {
            assert_eq!(ubuntu().outside(linux), windows);
        }
    }

    #[test]
    fn finds_the_file_that_linux_means() {
        for (linux, windows) in [
            ("/mnt/c/a.c", "C:/a.c"),
            ("/home/me/a.c", "//wsl.localhost/Ubuntu/home/me/a.c"),
            (
                "/usr/lib/libc.so.6",
                r"\\wsl.localhost\Ubuntu\usr\lib\libc.so.6",
            ),
        ] {
            assert_eq!(ubuntu().file(linux), Path::new(windows));
        }
    }

    #[test]
    fn starts_a_tool_through_wsl() {
        let mut command = Command::new(r"\\wsl.localhost\Ubuntu\usr\bin\gcc");
        command
            .args(["-c", r"C:\a.c"])
            .env("PATH", r"C:\bin")
            .env("LC_ALL", "C.UTF-8");
        let (wrapped, wsl) = wrap(command);
        assert!(wsl.is_some());
        assert!(wrapped.get_program().to_string_lossy().ends_with("wsl.exe"));
        let words: Vec<_> = wrapped.get_args().map(Into::into).collect();
        let place = Path::new(wrapped.get_program());
        assert_eq!(Wsl::of_start(place, &words), wsl);
        assert_eq!(Wsl::of_start(Path::new("/bin/sh"), &words), None);
        let arguments: Vec<_> = wrapped.get_args().map(|it| it.to_string_lossy()).collect();
        assert_eq!(
            arguments,
            [
                "-d",
                "Ubuntu",
                "--exec",
                "/usr/bin/env",
                "LC_ALL=C.UTF-8",
                "/usr/bin/gcc",
                "-c",
                "/mnt/c/a.c",
            ]
        );
        assert!(wrap(Command::new("gcc")).1.is_none());
    }

    #[test]
    fn reads_the_answer_of_a_linux() {
        let of = |folders: &str| {
            format!(
                "Target: x86_64-linux-gnu\ngcc version 13.3.0 (Ubuntu)\n\
                 #include <...> search starts here:\n{folders}End of search list.\n"
            )
        };
        let own = " /usr/lib/gcc/x86_64-linux-gnu/13/include\n /usr/include\n";
        let answer = format!(
            "welcome\n== /usr/bin/gcc /usr/bin/g++\n{}==\n{}== end\n",
            of(own),
            of(&format!(" /usr/include/c++/13\n{own}"))
        );
        let found = read("Ubuntu", &answer);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].c, Path::new(r"\\wsl.localhost\Ubuntu\usr\bin\gcc"));
        assert_eq!(found[0].name(), "GCC 13.3.0 in WSL (Ubuntu)");
        let inside = found[0].wsl.as_ref().unwrap();
        assert_eq!(inside.c, [r"\\wsl.localhost\Ubuntu\usr\include"]);
        assert_eq!(inside.cpp.len(), 2);
        assert!(read("Ubuntu", "== end\n").is_empty());
    }
}
