//! Projects made with Meson. It writes down what a project builds, and the answer gets
//! the form of the one of CMake. Ninja starts the compilers.

mod answer;
mod listed;
mod messages;
mod project;
pub mod sources;
mod tools;

use std::path::Path;

pub use project::Setup;
pub use tools::{Tools, find, find_in_linux};

pub const FILE_NAME: &str = "meson.build";
/// The options that a project offers.
const OPTIONS: [&str; 2] = ["meson.options", "meson_options.txt"];

pub fn is_project(folder: &Path) -> bool {
    folder.join(FILE_NAME).is_file()
}

/// Whether a change of this file can change what a project builds.
pub fn is_part(file: &Path) -> bool {
    file.file_name()
        .is_some_and(|name| name == FILE_NAME || OPTIONS.iter().any(|known| name == *known))
}
