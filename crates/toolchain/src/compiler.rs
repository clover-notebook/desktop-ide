//! Finds the compiler: the one that comes with the app first, then the ones
//! installed on the computer.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use crate::language::Language;
use crate::process;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Clang,
    Gcc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compiler {
    pub family: Family,
    /// It came with the app.
    pub included: bool,
    pub c: PathBuf,
    pub cpp: PathBuf,
    /// Such as "18.1.3".
    pub version: String,
    pub major: u32,
    /// Such as "x86_64-w64-windows-gnu".
    pub target: String,
    pub for_windows: bool,
    /// The safe box. Its programs are WebAssembly and only run inside it, so they
    /// are no new programs for Windows to block. See `crates/safe-box`.
    pub boxed: bool,
    /// A folder with the libraries that every program can use, see `headers.rs`.
    pub headers: Option<PathBuf>,
}

impl Compiler {
    /// Starts it without options.
    pub(crate) fn command(&self, language: Language) -> Command {
        let mut command = process::command(self.for_language(language));
        if self.boxed {
            // One program that is both compilers.
            command.arg(match language {
                Language::C => "cc",
                Language::Cpp => "c++",
            });
        }
        command
    }

    /// What to start to run a program that it built: a file, and what comes
    /// before the program's own arguments. A program in the box only gets the
    /// variables given here, none of the computer.
    pub fn launch(
        &self,
        program: &Path,
        environment: &BTreeMap<String, String>,
    ) -> (PathBuf, Vec<OsString>) {
        if !self.boxed {
            return (program.to_owned(), Vec::new());
        }
        let mut arguments = vec!["run".into()];
        for (name, value) in environment {
            arguments.extend(["--env".into(), format!("{name}={value}").into()]);
        }
        arguments.push(program.into());
        (self.c.clone(), arguments)
    }

    pub fn for_language(&self, language: Language) -> &Path {
        match language {
            Language::C => &self.c,
            Language::Cpp => &self.cpp,
        }
    }

    pub fn name(&self) -> String {
        let family = match self.family {
            Family::Clang => "Clang",
            Family::Gcc => "GCC",
        };
        let place = if self.boxed { " in the safe box" } else { "" };
        format!("{family} {}{place}", self.version)
    }

    /// Folders that programs need in `PATH` to find libraries of the compiler.
    pub fn library_folders(&self) -> Vec<PathBuf> {
        let Some(bin) = self.c.parent().filter(|_| self.for_windows) else {
            return Vec::new();
        };
        let mut folders = vec![bin.to_owned()];
        if let Some(root) = bin.parent() {
            let architecture = self.target.split('-').next().unwrap_or_default();
            folders.push(root.join(format!("{architecture}-w64-mingw32")).join("bin"));
        }
        folders
    }

    #[cfg(test)]
    pub(crate) fn for_tests(family: Family, major: u32) -> Self {
        Self {
            family,
            included: false,
            c: "cc".into(),
            cpp: "c++".into(),
            version: major.to_string(),
            major,
            target: "x86_64-linux-gnu".into(),
            for_windows: false,
            boxed: false,
            headers: None,
        }
    }
}

/// Every compiler that works, the best one first. It starts each of them once,
/// so call it away from the window. The safe box is the last one, because the
/// programs of the others can do more.
pub fn find_all(included: &Path, safe_box: &Path) -> Vec<Compiler> {
    let mut found: Vec<Compiler> = Vec::new();
    let own = included.join("bin");
    let folders = env::var_os("PATH")
        .map(|path| env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    let places = std::iter::once((own, true)).chain(
        folders
            .into_iter()
            .chain(usual_folders())
            .map(|folder| (folder, false)),
    );
    for (folder, included) in places {
        for (c, cpp) in [("clang", "clang++"), ("gcc", "g++")] {
            let (c, cpp) = (folder.join(file(c)), folder.join(file(cpp)));
            if !c.is_file() || !cpp.is_file() {
                continue;
            }
            // The same compiler often appears under several folders.
            let known = |known: &Compiler| same_file(&known.c, &c);
            if found.iter().any(known) {
                continue;
            }
            if let Some(compiler) = ask(c, cpp, included) {
                found.push(compiler);
            }
        }
    }
    // Within what the computer has, Clang explains mistakes the way we show them.
    found.sort_by_key(|compiler| (!compiler.included, compiler.family == Family::Gcc));
    found.extend(find_box(safe_box));
    found
}

fn find_box(folder: &Path) -> Option<Compiler> {
    let program = folder.join(file("clover-box"));
    if !program.is_file() {
        return None;
    }
    let mut command = process::command(&program);
    command.args(["cc", "-v"]);
    let text = answer(command)?;
    let found = describe(&text, program.clone(), program, true)?;
    Some(Compiler {
        boxed: true,
        ..found
    })
}

fn file(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

/// Programs opened from the desktop often get a shorter `PATH` than a terminal.
fn usual_folders() -> Vec<PathBuf> {
    let folders: &[&str] = if cfg!(windows) {
        &[
            r"C:\Program Files\LLVM\bin",
            r"C:\msys64\ucrt64\bin",
            r"C:\msys64\mingw64\bin",
        ]
    } else {
        &["/usr/bin", "/usr/local/bin", "/opt/homebrew/opt/llvm/bin"]
    };
    folders.iter().map(PathBuf::from).collect()
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn ask(c: PathBuf, cpp: PathBuf, included: bool) -> Option<Compiler> {
    let mut command = process::command(&c);
    command.arg("-v");
    // On a Mac without Apple's tools, /usr/bin/clang exists but only opens an
    // installer, which must not happen just because the app looks around.
    if cfg!(target_os = "macos") && c.starts_with("/usr/bin") && !apple_tools_installed() {
        return None;
    }
    describe(&answer(command)?, c, cpp, included)
}

fn answer(command: Command) -> Option<String> {
    let answer = process::run(command, &AtomicBool::new(false)).ok()??;
    let text = format!("{}\n{}", answer.output, answer.errors);
    answer.status.success().then_some(text)
}

pub fn apple_tools_installed() -> bool {
    let mut command = process::command(Path::new("/usr/bin/xcode-select"));
    command.arg("-p");
    process::run(command, &AtomicBool::new(false))
        .ok()
        .flatten()
        .is_some_and(|answer| answer.status.success())
}

/// Opens Apple's own installer for them and doesn't wait for it.
pub fn install_apple_tools() -> std::io::Result<()> {
    let mut command = process::command(Path::new("/usr/bin/xcode-select"));
    command.arg("--install");
    let answer = process::run(command, &AtomicBool::new(false))?;
    match answer {
        Some(answer) if !answer.status.success() => {
            Err(std::io::Error::other(answer.errors.trim().to_owned()))
        }
        _ => Ok(()),
    }
}

fn describe(text: &str, c: PathBuf, cpp: PathBuf, included: bool) -> Option<Compiler> {
    // "Ubuntu clang version 18.1.3 (1)" or "gcc version 13.3.0 (Ubuntu 13.3.0)".
    let (family, line) = text.lines().find_map(|line| {
        if line.contains("clang version ") {
            Some((Family::Clang, line))
        } else if line.starts_with("gcc version ") {
            Some((Family::Gcc, line))
        } else {
            None
        }
    })?;
    let version: String = line
        .split("version ")
        .nth(1)?
        .chars()
        .take_while(|char| char.is_ascii_digit() || *char == '.')
        .collect();
    let major = version.split('.').next()?.parse().ok()?;
    let target = text
        .lines()
        .find_map(|line| line.strip_prefix("Target: "))
        .unwrap_or_default()
        .trim()
        .to_owned();
    // Visual Studio's own headers and linker need other options.
    if target.contains("msvc") {
        return None;
    }
    Some(Compiler {
        family,
        included,
        c,
        cpp,
        version,
        major,
        for_windows: target.contains("windows") || target.contains("mingw"),
        target,
        boxed: false,
        headers: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<Compiler> {
        describe(text, "/x/bin/cc".into(), "/x/bin/c++".into(), true)
    }

    #[test]
    fn reads_what_compilers_say_about_themselves() {
        let clang =
            read("Ubuntu clang version 18.1.3 (1ubuntu1)\nTarget: x86_64-pc-linux-gnu\n").unwrap();
        assert_eq!((clang.name().as_str(), clang.major), ("Clang 18.1.3", 18));
        assert!(clang.library_folders().is_empty());
        let gcc = read("Target: x86_64-linux-gnu\ngcc version 13.3.0 (Ubuntu 13.3.0-6)\n").unwrap();
        assert_eq!(gcc.name(), "GCC 13.3.0");
        let mingw =
            read("clang version 21.1.8 (https://x)\nTarget: x86_64-w64-windows-gnu\r\n").unwrap();
        assert!(mingw.for_windows);
        assert_eq!(
            mingw.library_folders()[1],
            Path::new("/x/x86_64-w64-mingw32/bin")
        );
        assert!(read("clang version 19.1.0\nTarget: x86_64-pc-windows-msvc").is_none());
        assert!(read("something else").is_none());
    }

    #[test]
    fn finds_the_compiler_of_this_computer() {
        let found = find_all(Path::new("/nowhere"), Path::new("/nowhere"));
        assert!(!found.is_empty(), "the tests need clang or gcc");
        let mut unique = found.clone();
        unique.dedup_by(|a, b| same_file(&a.c, &b.c));
        assert_eq!(unique, found);
    }
}
