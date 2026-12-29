//! The files in which people list what belongs to a program, for each build tool.

use std::path::Path;

use clover_cmake::sources::Added;

/// What builds a project from lists of files that people write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildTool {
    CMake,
    Meson,
    Make,
}

impl BuildTool {
    /// The first of them that the folder of the project uses.
    pub fn of(root: &Path) -> Self {
        match () {
            () if clover_cmake::is_project(root) => Self::CMake,
            () if clover_meson::is_project(root) => Self::Meson,
            () if clover_make::is_project(root) => Self::Make,
            () => Self::CMake,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::CMake => "CMake",
            Self::Meson => "Meson",
            Self::Make => "Make",
        }
    }

    pub fn reads(self, file: &Path) -> bool {
        match self {
            Self::CMake => file
                .file_name()
                .is_some_and(|it| it == clover_cmake::FILE_NAME),
            Self::Meson => file
                .file_name()
                .is_some_and(|it| it == clover_meson::FILE_NAME),
            Self::Make => {
                clover_make::is_part(file) && file.extension().is_none_or(|it| it != "mk")
            }
        }
    }

    pub fn targets(self, source: &str) -> Vec<String> {
        match self {
            Self::CMake => clover_cmake::sources::targets(source),
            Self::Meson => clover_meson::sources::targets(source),
            Self::Make => clover_make::sources::targets(source),
        }
    }

    pub fn files(self, source: &str, target: &str) -> Vec<String> {
        match self {
            Self::CMake => clover_cmake::sources::files(source, target),
            Self::Meson => clover_meson::sources::files(source, target),
            Self::Make => clover_make::sources::files(source, target),
        }
    }

    pub fn add(self, source: &str, target: &str, files: &[String]) -> Added {
        match self {
            Self::CMake => clover_cmake::sources::add(source, target, files),
            Self::Meson => clover_meson::sources::add(source, target, files),
            Self::Make => clover_make::sources::add(source, target, files),
        }
    }
}
