//! Starts what was built, in the terminal that is already there.

use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clover_run::blocked::StartError;
use clover_run::terminal;
use clover_words::t;

use crate::build::Built;

/// Answers with the code of the program, so that scripts can ask for it.
pub fn run(built: Built) -> Result<ExitCode, String> {
    let (program, first) = built.compiler.launch(&built.program, &built.environment);
    let mut command = Command::new(&program);
    command
        .args(first)
        .args(built.arguments)
        .current_dir(&built.folder)
        .envs(built.environment);
    if let Some(path) = path_with(&built.search) {
        command.env("PATH", path);
    }
    if let Some(input) = built.input {
        let file = File::open(&input).map_err(|error| format!("{}: {error}", input.display()))?;
        command.stdin(file);
    }
    let error = match replace(command) {
        Ok(code) => return Ok(code),
        Err(error) => error,
    };
    Err(explain(&error, &built.program))
}

pub fn explain(error: &std::io::Error, program: &Path) -> String {
    let problem = StartError::of(error, program);
    match problem.blocked {
        Some(reason) => format!("{}\n{}", reason.title(), reason.explanation()),
        None => format!("{}\n{}", t("The program can't start"), problem.message),
    }
}

/// The program takes our place, so it gets every signal of the terminal itself.
#[cfg(unix)]
fn replace(mut command: Command) -> std::io::Result<ExitCode> {
    use std::os::unix::process::CommandExt;
    Err(command.exec())
}

#[cfg(not(unix))]
fn replace(mut command: Command) -> std::io::Result<ExitCode> {
    let status = command.status()?;
    // More than a byte says a crash on Windows, which `ExitCode` can't hold.
    std::process::exit(status.code().unwrap_or(1))
}

fn path_with(folders: &[PathBuf]) -> Option<OsString> {
    if folders.is_empty() {
        return None;
    }
    let old = std::env::var_os("PATH").unwrap_or_default();
    let all = folders.iter().cloned().chain(std::env::split_paths(&old));
    std::env::join_paths(all).ok()
}

/// Lets the shell run a line, and says whether that went well.
pub fn line(line: &str, folder: PathBuf) -> Result<bool, String> {
    let line = terminal::Command::line(line, folder);
    let mut command = Command::new(&line.program);
    command
        .args(&line.arguments)
        .current_dir(&line.folder)
        .envs(line.environment);
    let status = command.status();
    let status = status.map_err(|error| format!("{}: {error}", line.program.display()))?;
    Ok(status.success())
}
