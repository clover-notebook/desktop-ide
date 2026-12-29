//! Projects made with Make. Make itself says which commands it would run, without
//! running them, and those tell what the project builds. The answer has the form of
//! the one of CMake. `list` is for folders that only have a list of commands.

mod goals;
pub mod list;
mod options;
mod project;
pub mod shell;
pub mod sources;
mod steps;

use std::path::{Path, PathBuf};

pub use options::add_options;
pub use project::{Setup, find_make};

/// In the order in which Make looks for them.
const FILE_NAMES: [&str; 3] = ["GNUmakefile", "makefile", "Makefile"];

/// The file that Make reads in this folder.
pub fn file_of(folder: &Path) -> Option<PathBuf> {
    let files = FILE_NAMES.iter().map(|name| folder.join(name));
    files.into_iter().find(|file| file.is_file())
}

pub fn is_project(folder: &Path) -> bool {
    file_of(folder).is_some()
}

/// Whether a change of this file can change what a project builds.
pub fn is_part(file: &Path) -> bool {
    let is_named = |name| FILE_NAMES.iter().any(|known| name == *known);
    file.file_name().is_some_and(is_named) || file.extension().is_some_and(|it| it == "mk")
}
