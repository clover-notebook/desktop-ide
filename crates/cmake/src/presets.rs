//! The presets of a project: choices that it offers for a build.

use std::io;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use clover_toolchain::process;

use crate::tools::Tools;

pub const FILE_NAME: &str = "CMakePresets.json";
pub const USER_FILE_NAME: &str = "CMakeUserPresets.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    /// How CMake knows it.
    pub name: String,
    /// How people know it.
    pub label: String,
}

/// CMake lists them itself, because files can include others and some presets are only
/// for one system. The error is what CMake says about a file that it can't read.
pub fn list(tools: &Tools, folder: &Path) -> io::Result<Result<Vec<Preset>, String>> {
    let has_some = [FILE_NAME, USER_FILE_NAME]
        .iter()
        .any(|name| folder.join(name).is_file());
    if !has_some || !tools.knows_presets() {
        return Ok(Ok(Vec::new()));
    }
    let mut command = process::command(&tools.cmake);
    command.arg("--list-presets=configure").current_dir(folder);
    let Some(answer) = process::run(command, &AtomicBool::new(false))? else {
        return Ok(Ok(Vec::new()));
    };
    Ok(match answer.status.success() {
        true => Ok(read(&answer.output)),
        false => Err(answer.errors.trim().to_owned()),
    })
}

/// Lines such as `  "debug" - For finding mistakes`.
fn read(text: &str) -> Vec<Preset> {
    let read_line = |line: &str| {
        let (name, rest) = line.trim_start().strip_prefix('"')?.split_once('"')?;
        let label = rest.trim_start().strip_prefix("- ").unwrap_or(name).trim();
        Some(Preset {
            name: name.to_owned(),
            label: label.to_owned(),
        })
    };
    text.lines().filter_map(read_line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list() {
        let text = "Available configure presets:\n\n  \"debug\"       - For finding mistakes\n  \"plain one\"\n";
        let found = read(text);
        assert_eq!(found[0].name, "debug");
        assert_eq!(found[0].label, "For finding mistakes");
        assert_eq!(
            (&*found[1].name, &*found[1].label),
            ("plain one", "plain one")
        );
        assert_eq!(found.len(), 2);
    }
}
