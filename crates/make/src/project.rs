//! Asks Make what a project builds, and lets it build.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::iter;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;

use clover_cmake::model::Model;
use clover_cmake::project::{Outcome, failed};
use clover_cmake::run::{Finished, run};
use clover_toolchain::compiler::{Compiler, is_only_an_installer};
use clover_toolchain::diagnostics::{self, Diagnostic};
use clover_toolchain::process;
use clover_words::t;

use crate::goals::Goals;
use crate::steps::{self, Folders};
use crate::{file_of, goals};

/// More goals than any person writes would only make the command too long.
const MOST_GOALS: usize = 300;
/// How often to ask again for a project whose Makefiles need each other.
const MOST_ROUNDS: usize = 8;
/// A goal that no Makefile has, for questions that shouldn't make anything.
const NOTHING: &str = "clover-notebook-asks-what-there-is";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub make: PathBuf,
    /// The folder with the Makefile. Make also writes there.
    pub folder: PathBuf,
    /// For Makefiles that leave the choice open.
    pub compiler: Compiler,
}

/// GNU Make on this computer, by any of its names.
pub fn find_make() -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    let names =
        ["gmake", "make", "mingw32-make"].map(|name| format!("{name}{}", env::consts::EXE_SUFFIX));
    let folders: Vec<PathBuf> = env::split_paths(&path).collect();
    let mut places = names
        .iter()
        .flat_map(|name| folders.iter().map(move |folder| folder.join(name)));
    places.find(|place| place.is_file() && !is_only_an_installer(place))
}

/// As a word of a command, which a shell reads. It would drop the separators of Windows.
fn quoted(program: &Path) -> String {
    let mut text = program.to_string_lossy().into_owned();
    if cfg!(windows) {
        text = text.replace('\\', "/");
    }
    match text.contains(' ') {
        true => format!("\"{text}\""),
        false => text,
    }
}

/// Where capitals don't matter, Make finds `Makefile` as `makefile` and calls it so.
fn as_on_disk(path: PathBuf) -> PathBuf {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return path;
    };
    let names = fs::read_dir(folder).into_iter().flatten().flatten();
    let names: Vec<_> = names.map(|entry| entry.file_name()).collect();
    if names.iter().any(|it| it == name) {
        return path;
    }
    let alike = names.iter().find(|it| it.eq_ignore_ascii_case(name));
    alike.map_or_else(|| path.clone(), |name| folder.join(name))
}

impl Setup {
    /// The compiler is a variable of the environment, so a Makefile can name another.
    fn command(&self) -> Command {
        let mut command = process::command(&self.make);
        command.current_dir(&self.folder);
        for name in ["MAKEFLAGS", "MFLAGS", "MAKELEVEL"] {
            command.env_remove(name);
        }
        // Makefiles are written for options as Clang and GCC have them.
        let with_flags = |program: &Path| {
            let flags = self.compiler.base_flags().into_iter();
            let words: Vec<_> = iter::once(quoted(program)).chain(flags).collect();
            words.join(" ")
        };
        command.env("CC", with_flags(&self.compiler.c));
        command.env("CXX", with_flags(&self.compiler.cpp));
        command.envs(self.compiler.environment());
        // At the end, for a Makefile that asks for a compiler which isn't there.
        let before = env::var_os("PATH").unwrap_or_default();
        let own = self.compiler.c.parent().map(Path::to_owned);
        let first = self.compiler.stand_ins().into_iter();
        if let Ok(path) = env::join_paths(first.chain(env::split_paths(&before)).chain(own)) {
            command.env("PATH", path);
        }
        command
    }

    /// Asks Make what it would do. That doesn't build, but it runs what the Makefile
    /// asks for while it is read, so someone has to trust the project first.
    pub fn read(&self, stop: &AtomicBool) -> io::Result<Outcome<Model>> {
        let mut command = self.command();
        command.args(["-p", "-q", NOTHING]);
        let Some(finished) = run(command, stop, |_| {})? else {
            return Ok(Outcome::Stopped);
        };
        if let Some(mistake) = self.mistake(&finished.output) {
            // The list that `-p` asks for is long and doesn't help anyone.
            let lines = finished.output.lines();
            let details: Vec<&str> = lines.filter(|line| line.contains(": *** ")).collect();
            return Ok(Outcome::Failed {
                problems: vec![mistake],
                details: details.join("\n"),
            });
        }
        let mut goals = goals::read(&finished.output);
        goals.for_linux = self.compiler.linux().is_some();
        let mut missing = Vec::new();
        let mut rounds = 0;
        let finished = loop {
            let Some(finished) = self.plan(&goals, &missing, stop)? else {
                return Ok(Outcome::Stopped);
            };
            let before = missing.len();
            for name in steps::missing(&finished.output) {
                if !missing.contains(&name) {
                    missing.push(name);
                }
            }
            rounds += 1;
            if missing.len() == before || rounds == MOST_ROUNDS {
                break finished;
            }
        };
        let mut model = steps::read(&finished.output, &self.folder, &goals);
        model.files.extend(file_of(&self.folder));
        if let Some(wsl) = self.compiler.linux() {
            let commands: &mut Vec<_> = Arc::make_mut(&mut model.commands);
            wsl.commands_outside(commands);
        }
        let warnings = self.mistake(&finished.output).into_iter().collect();
        Ok(Outcome::Done {
            result: model,
            warnings,
        })
    }

    /// The commands of a whole build. In a project with several Makefiles, one can need
    /// what another makes. Nothing is there yet, so Make would give up without those in
    /// `missing`, which get a rule that does nothing.
    fn plan(
        &self,
        goals: &Goals,
        missing: &[String],
        stop: &AtomicBool,
    ) -> io::Result<Option<Finished>> {
        let mut command = self.command();
        let mut rules = tempfile::Builder::new().suffix(".mk").tempfile()?;
        for name in missing {
            writeln!(rules, "{name}: ;")?;
        }
        let place = rules.path().to_string_lossy().replace('\\', "/");
        // Make splits this list at spaces.
        if !missing.is_empty() && !place.contains(' ') {
            command.env("MAKEFILES", place);
        }
        // Everything counts as old, and what fails doesn't hide the rest.
        command.args(["-n", "-B", "-k", "-w"]);
        command.args(&goals.usual);
        command.args(goals.files.iter().take(MOST_GOALS));
        run(command, stop, |_| {})
    }

    /// A mistake in the Makefile itself, such as
    /// `Makefile:3: *** missing separator.  Stop.`
    fn mistake(&self, text: &str) -> Option<Diagnostic> {
        let mut folders = Folders::new(&self.folder);
        for line in text.lines() {
            if folders.follow(line) {
                continue;
            }
            let Some((place, words)) = line.split_once(": *** ") else {
                continue;
            };
            let Some((file, number)) = place.rsplit_once(':') else {
                // About a goal and not about a line.
                continue;
            };
            let Ok(number) = number.parse() else { continue };
            let words = words.trim_end_matches("Stop.").trim_end();
            let words = if words.starts_with("missing separator") {
                t("Missing separator. The commands below a goal have to start with a tab, not with spaces.")
                    .to_owned()
            } else {
                first_upper(words)
            };
            let mut mistake = Diagnostic::about_program(words);
            mistake.file = as_on_disk(folders.now().join(file));
            (mistake.line, mistake.column) = (number, 1);
            return Some(mistake);
        }
        None
    }

    /// Builds one goal, or what the Makefile makes by itself.
    pub fn build(&self, goal: &str, stop: &AtomicBool) -> io::Result<Outcome<()>> {
        let mut command = self.command();
        let count = thread::available_parallelism().map_or(2, usize::from);
        command.args(["-w", &format!("-j{count}")]);
        if self.can_sort() {
            // Words of compilers that run at the same time don't mix then.
            command.arg("-O");
        }
        if !goal.is_empty() {
            command.arg(goal);
        }
        let Some(finished) = run(command, stop, |_| {})? else {
            return Ok(Outcome::Stopped);
        };
        let mut said: Vec<Diagnostic> = self.mistake(&finished.output).into_iter().collect();
        said.extend(self.said(&finished.output));
        let said = diagnostics::unique(said);
        if !finished.is_good {
            return Ok(failed(said, finished, &self.folder, Vec::new));
        }
        Ok(Outcome::Done {
            result: (),
            warnings: said,
        })
    }

    /// What compilers said, each in the folder where it ran.
    fn said(&self, text: &str) -> Vec<Diagnostic> {
        let mut folders = Folders::new(&self.folder);
        let mut parts: Vec<(PathBuf, String)> = Vec::new();
        for line in text.lines() {
            if folders.follow(line) {
                continue;
            }
            match parts.last_mut() {
                Some((folder, part)) if folder == folders.now() => {
                    part.push_str(line);
                    part.push('\n');
                }
                _ => parts.push((folders.now().to_owned(), format!("{line}\n"))),
            }
        }
        let parts = parts.iter();
        parts
            .flat_map(|(folder, part)| diagnostics::read(part, folder))
            .collect()
    }

    /// The Make of macOS is from 2006.
    fn can_sort(&self) -> bool {
        let mut command = process::command(&self.make);
        command.arg("--version");
        let answer = process::run(command, &AtomicBool::new(false));
        let words = answer.ok().flatten().map(|answer| answer.output);
        let words = words.unwrap_or_default();
        let version = words
            .lines()
            .next()
            .and_then(|line| line.rsplit(' ').next());
        let number = version.and_then(|version| version.split('.').next()?.parse::<u32>().ok());
        number.is_some_and(|number| number >= 4)
    }
}

fn first_upper(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(letters).collect()
}
