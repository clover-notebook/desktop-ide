//! Reads a project with Meson and builds it with Ninja.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_cmake::messages::percent;
use clover_cmake::model::Model;
use clover_cmake::project::{Outcome, failed};
use clover_cmake::run::run;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::{self, Diagnostic};
use clover_toolchain::process;

use crate::tools::Tools;
use crate::{answer, messages};

/// Everything that decides how a project is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub tools: Tools,
    /// The folder with the first `meson.build`.
    pub source: PathBuf,
    /// Where everything goes that is made. Another setup needs another folder.
    pub place: PathBuf,
    pub compiler: Compiler,
    /// In the words of CMake, such as "Debug".
    pub kind: String,
    /// Options for the compiler and the linker, on top of those of the project.
    pub compile_flags: Vec<String>,
    pub link_flags: Vec<String>,
}

impl Setup {
    fn command(&self, program: &Path) -> Command {
        let mut command = process::command(program);
        // What another terminal had set would only confuse.
        for name in ["CFLAGS", "CXXFLAGS", "LDFLAGS"] {
            command.env_remove(name);
        }
        let (c, cpp) = self.compiler.for_build_tools();
        command.env("CC", quoted(c)).env("CXX", quoted(cpp));
        command.envs(self.compiler.environment());
        command.env("NINJA", &self.tools.ninja);
        // Python would write names of files in the old letters of Windows.
        command.env("PYTHONIOENCODING", "utf-8");
        command.env("NINJA_STATUS", "[%f/%t] ");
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

    /// With the folders of the compiler in front, where its programs look for each other.
    fn path(&self) -> Option<OsString> {
        let before = env::var_os("PATH").unwrap_or_default();
        let folders = self
            .compiler
            .library_folders()
            .into_iter()
            .chain(self.compiler.stand_ins())
            .chain(env::split_paths(&before));
        env::join_paths(folders).ok()
    }

    fn build_type(&self) -> &'static str {
        match self.kind.as_str() {
            "Release" => "release",
            "RelWithDebInfo" => "debugoptimized",
            "MinSizeRel" => "minsize",
            _ => "debug",
        }
    }

    /// Whether Meson was here before and finished.
    pub fn is_read(&self) -> bool {
        answer::is_there(&self.place)
    }

    /// Lets Meson read the project, and tells what it builds. A project can start programs
    /// while it is read, so someone has to trust it first.
    pub fn read(&self, stop: &AtomicBool) -> io::Result<Outcome<Model>> {
        fs::create_dir_all(&self.place)?;
        let mut command = self.command(&self.tools.meson);
        command.current_dir(&self.source);
        // Also right for a folder where nothing was read before.
        command.args(["setup", "--reconfigure", "--backend=ninja"]);
        command.arg(format!("--buildtype={}", self.build_type()));
        // Colors would hide the words of the compiler from us.
        command.arg("-Db_colorout=never");
        if !self.link_flags.is_empty() {
            // The checks are only linked into the program, not into its libraries.
            command.arg("-Db_lundef=false");
        }
        command.arg(&self.place).arg(&self.source);
        let Some(finished) = run(command, stop, |_| {})? else {
            return Ok(Outcome::Stopped);
        };
        let mut said = messages::read(&finished.output, &self.source);
        if !finished.is_good {
            // Meson tries the compiler first and would only say that it doesn't work.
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

    /// What Meson said the last time. A build can make it read the project again.
    pub fn model(&self) -> io::Result<Model> {
        answer::read(&self.place, &self.kind, self.compiler.linux().as_ref())
    }

    /// Builds one goal, or everything. `on_percent` gets how much of it is done.
    pub fn build(
        &self,
        goal: Option<&str>,
        stop: &AtomicBool,
        mut on_percent: impl FnMut(u8),
    ) -> io::Result<Outcome<()>> {
        let mut command = self.command(&self.tools.ninja);
        command.arg("-C").arg(&self.place).args(goal);
        let on_line = |line: &str| {
            if let Some(percent) = percent(line) {
                on_percent(percent);
            }
        };
        let Some(finished) = run(command, stop, on_line)? else {
            return Ok(Outcome::Stopped);
        };
        // Ninja lets Meson read changed files first, so both can speak.
        let mut said = messages::read(&finished.output, &self.place);
        said.extend(diagnostics::read(&finished.output, &self.place));
        let said = diagnostics::unique(said);
        if !finished.is_good {
            let sources = || {
                let model = self.model().unwrap_or_default();
                let all = model.configurations.first();
                all.map_or(Vec::new(), |it| {
                    it.sources(|it| goal.is_none_or(|goal| it.goal == goal))
                })
            };
            return Ok(failed(said, finished, &self.place, sources));
        }
        Ok(Outcome::Done {
            result: (),
            warnings: said,
        })
    }
}

/// Meson takes `CC` for a command with options, as a shell would.
fn quoted(path: &Path) -> OsString {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        format!("\"{text}\"").into()
    } else {
        format!("'{}'", text.replace('\'', "'\\''")).into()
    }
}
