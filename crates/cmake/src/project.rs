//! Reads a project with CMake and builds it.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::thread;

use clover_toolchain::compiler::{Compiler, Family};
use clover_toolchain::diagnostics::{self, Diagnostic, Severity};
use clover_toolchain::missing;
use clover_toolchain::process;
use clover_toolchain::wsl;
use clover_words::t;

use crate::messages;
use crate::model::{self, Model};
use crate::run::{Finished, run};
use crate::tools::Tools;

/// Everything that decides how a project is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub tools: Tools,
    /// The folder with the first `CMakeLists.txt`.
    pub source: PathBuf,
    /// Where everything goes that is made. Another setup needs another folder.
    pub place: PathBuf,
    pub compiler: Compiler,
    pub choice: Choice,
    /// Options for the compiler and the linker, on top of those of the project.
    pub compile_flags: Vec<String>,
    pub link_flags: Vec<String>,
    /// Where `find_package` also looks: the libraries that the app built.
    pub packages: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    /// Such as "Debug".
    Kind(String),
    /// A preset of the project, by its name.
    Preset(String),
}

#[derive(Debug)]
pub enum Outcome<T> {
    Done {
        result: T,
        warnings: Vec<Diagnostic>,
    },
    Failed {
        problems: Vec<Diagnostic>,
        details: String,
    },
    Stopped,
}

impl Setup {
    /// The compiler and the build tool are given as variables and not as options, so
    /// that a preset or the project can choose others.
    fn command(&self) -> Command {
        let mut command = process::command(&self.tools.cmake);
        command.current_dir(&self.source);
        // What another terminal had set would only confuse.
        for name in ["CFLAGS", "CXXFLAGS", "LDFLAGS"] {
            command.env_remove(name);
        }
        let (c, cpp) = self.compiler.for_build_tools();
        command.env("CC", c).env("CXX", cpp);
        command.envs(self.compiler.environment());
        command.env("CMAKE_COLOR_DIAGNOSTICS", "OFF");
        command.env("CLICOLOR_FORCE", "0");
        command.env("NINJA_STATUS", "[%f/%t] ");
        if cfg!(target_os = "macos")
            && self.compiler.included
            && let Some(root) = self.compiler.c.parent().and_then(|bin| bin.parent())
        {
            // `cmake.rs` in `crates/libraries` asks for it.
            command.env("CLOVER_READY_LIBRARIES", root.join("libraries"));
        }
        // CMake 4 refuses old projects that name a version before this one, although
        // nearly all of them still work.
        if env::var_os("CMAKE_POLICY_VERSION_MINIMUM").is_none() {
            command.env("CMAKE_POLICY_VERSION_MINIMUM", "3.5");
        }
        if let Some(packages) = &self.packages {
            // What the person has set themselves goes first.
            let before = env::var_os("CMAKE_PREFIX_PATH").unwrap_or_default();
            let folders = env::split_paths(&before).chain([packages.clone()]);
            if let Ok(folders) = env::join_paths(folders) {
                command.env("CMAKE_PREFIX_PATH", folders);
            }
        }
        if let Some(generator) = self.generator() {
            command.env("CMAKE_GENERATOR", generator);
        }
        if let Some(path) = self.path() {
            command.env("PATH", path);
        }
        if !self.compile_flags.is_empty() {
            let flags = self.compile_flags.join(" ");
            command.env("CFLAGS", &flags).env("CXXFLAGS", &flags);
        }
        if !self.link_flags.is_empty() {
            command.env("LDFLAGS", self.link_flags.join(" "));
        }
        command
    }

    fn generator(&self) -> Option<OsString> {
        if self.compiler.wsl.is_some() {
            // Without a word, it takes the Make of Linux.
            return self.tools.ninja.as_ref().map(|_| "Ninja".into());
        }
        if let Some(chosen) = env::var_os("CMAKE_GENERATOR") {
            return Some(chosen);
        }
        match &self.tools.ninja {
            Some(_) => Some("Ninja".into()),
            None if cfg!(windows) => Some("MinGW Makefiles".into()),
            None => None,
        }
    }

    /// With the folders of the tools in front, where programs of the compiler look for
    /// each other.
    fn path(&self) -> Option<OsString> {
        let before = env::var_os("PATH").unwrap_or_default();
        let ninja = self.tools.ninja.as_ref().and_then(|ninja| ninja.parent());
        let folders = self
            .compiler
            .library_folders()
            .into_iter()
            .chain(self.compiler.stand_ins())
            .chain(ninja.map(Path::to_owned))
            .chain(env::split_paths(&before));
        env::join_paths(folders).ok()
    }

    /// From C++20 on, CMake has the compiler look for modules in every file. GCC stops
    /// there at each header whose path has a letter like é, also without any modules.
    /// Clang has a tool of its own for it, which the packages of Linux often leave out.
    fn cannot_scan(&self) -> bool {
        let is_plain = |path: &Path| path.to_string_lossy().is_ascii();
        match self.compiler.family {
            Family::Gcc => !(is_plain(&self.source) && is_plain(&self.place)),
            _ => self.compiler.wsl.is_some() && !self.has_scanner(),
        }
    }

    fn has_scanner(&self) -> bool {
        let name = "clang-scan-deps";
        let names = [name.to_owned(), format!("{name}-{}", self.compiler.major)];
        let mut places = names
            .iter()
            .map(|name| self.compiler.c.with_file_name(name));
        places.any(|place| wsl::is_there(&place))
    }

    /// Whether CMake was here before and finished.
    pub fn is_read(&self) -> bool {
        model::has_answer(&self.place)
    }

    /// Lets CMake read the project, and tells what it builds. That runs code of the
    /// project, so someone has to trust it first.
    pub fn read(&self, stop: &AtomicBool) -> io::Result<Outcome<Model>> {
        model::ask(&self.place)?;
        let mut command = self.command();
        // Without it, CMake follows links and names the files in another way than we do.
        command.arg("-S").arg(&self.source);
        match &self.choice {
            Choice::Kind(kind) => {
                command.arg(format!("-DCMAKE_BUILD_TYPE={kind}"));
            }
            Choice::Preset(name) => {
                command.arg("--preset").arg(name);
            }
        }
        // After the preset, whose own folder would be in the project.
        command.arg("-B").arg(&self.place);
        command.arg("-DCMAKE_EXPORT_COMPILE_COMMANDS=ON");
        if self.cannot_scan() {
            command.arg("-DCMAKE_CXX_SCAN_FOR_MODULES=OFF");
            // A project in C doesn't ask for it.
            command.arg("--no-warn-unused-cli");
        }
        let Some(finished) = run(command, stop, |_| {})? else {
            return Ok(Outcome::Stopped);
        };
        let mut said = messages::read(&finished.output, &self.source);
        if !finished.is_good {
            // CMake tries the compiler first and would only call it broken.
            let has_checks = !self.link_flags.is_empty();
            let missing = diagnostics::missing_checks(&finished.output);
            if let Some(words) = missing.filter(|_| has_checks) {
                said = vec![Diagnostic::about_program(words)];
            }
            return Ok(failed(said, finished, &self.place, Vec::new));
        }
        Ok(Outcome::Done {
            result: self.model()?,
            warnings: said,
        })
    }

    /// What CMake said the last time. A build can make it read the project again.
    pub fn model(&self) -> io::Result<Model> {
        model::read(&self.source, &self.place, self.compiler.linux().as_ref())
    }

    /// Builds one target, or all. `on_percent` gets how much of it is done.
    pub fn build(
        &self,
        configuration: &str,
        target: Option<&str>,
        stop: &AtomicBool,
        mut on_percent: impl FnMut(u8),
    ) -> io::Result<Outcome<()>> {
        let mut command = self.command();
        command.arg("--build").arg(&self.place);
        if !configuration.is_empty() {
            command.args(["--config", configuration]);
        }
        if let Some(target) = target {
            command.args(["--target", target]);
        }
        // Without a number, Make would start everything at once.
        let count = thread::available_parallelism().map_or(2, usize::from);
        command.args(["--parallel", &count.to_string()]);
        let on_line = |line: &str| {
            if let Some(percent) = messages::percent(line) {
                on_percent(percent);
            }
        };
        let Some(finished) = run(command, stop, on_line)? else {
            return Ok(Outcome::Stopped);
        };
        // Changed files of CMake are read again first, so both can speak.
        let mut said = messages::read(&finished.output, &self.source);
        said.extend(diagnostics::read(&finished.output, &self.place));
        let said = diagnostics::unique(said);
        if !finished.is_good {
            let sources = || {
                let model = self.model().unwrap_or_default();
                let configuration = model.configuration(configuration);
                configuration.map_or(Vec::new(), |it| {
                    it.sources(|it| target.is_none_or(|name| it.name == name))
                })
            };
            return Ok(failed(said, finished, &self.place, sources));
        }
        Ok(Outcome::Done {
            result: (),
            warnings: said,
        })
    }

    /// Forgets everything that was made.
    pub fn clean(&self) -> io::Result<()> {
        match fs::remove_dir_all(&self.place) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// The answer for a build that ended badly in this folder. `sources` finds the
/// files that belong to it. It always has a reason.
pub fn failed<T>(
    mut problems: Vec<Diagnostic>,
    finished: Finished,
    folder: &Path,
    sources: impl FnOnce() -> Vec<PathBuf>,
) -> Outcome<T> {
    let has_error = problems
        .iter()
        .any(|problem| problem.severity == Severity::Error);
    if !has_error {
        let sources = sources();
        let sources: Vec<_> = sources.iter().map(PathBuf::as_path).collect();
        let mut reasons = missing::explain(&finished.output, folder, &sources);
        if reasons.is_empty() {
            let reason = diagnostics::link_problem(&finished.output);
            let reason = reason.unwrap_or(t("The build stopped. Its messages say why.").to_owned());
            reasons.push(Diagnostic::about_program(reason));
        }
        problems.splice(0..0, reasons);
    }
    Outcome::Failed {
        problems,
        details: finished.output,
    }
}
