//! Projects made with CMake. CMake itself reads them and says what they build, and
//! everything that it writes goes to a folder of the app, never into the project.

pub mod assist;
pub mod help;
pub mod listed;
pub mod messages;
pub mod model;
pub mod own;
pub mod presets;
pub mod project;
pub mod run;
pub mod script;
pub mod sources;
pub mod tools;
pub mod uses;

use std::path::Path;

pub const FILE_NAME: &str = "CMakeLists.txt";

/// Whether CMake knows how to build this folder.
pub fn is_project(folder: &Path) -> bool {
    folder.join(FILE_NAME).is_file()
}

/// Whether a change of this file can change what a project builds.
pub fn is_part(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default();
    is_script(file) || name == presets::FILE_NAME || name == presets::USER_FILE_NAME
}

/// Whether it is written in the language of CMake.
pub fn is_script(file: &Path) -> bool {
    file.file_name().is_some_and(|name| name == FILE_NAME)
        || file.extension().is_some_and(|ending| ending == "cmake")
}
