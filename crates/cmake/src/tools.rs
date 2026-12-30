//! Finds CMake and the program that starts the compilers for it.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use clover_toolchain::compiler::is_only_an_installer;
use clover_toolchain::process;
use clover_toolchain::wsl::Wsl;

use crate::FILE_NAME;
use crate::script::Script;

/// Older ones can't say what a project builds, or don't listen to `CMAKE_GENERATOR`.
const OLDEST: (u32, u32) = (3, 15);
/// The first one with presets.
const PRESETS: (u32, u32) = (3, 19);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tools {
    pub cmake: PathBuf,
    /// Such as "3.28.3".
    pub version: String,
    pub number: (u32, u32),
    pub ninja: Option<PathBuf>,
    /// It does the same work, more slowly.
    pub has_make: bool,
}

impl Tools {
    pub fn knows_presets(&self) -> bool {
        self.number >= PRESETS
    }

    /// Whether CMake is as new as a project needs it.
    pub fn is_enough_for(&self, needed: Option<(u32, u32)>) -> bool {
        needed.is_none_or(|needed| self.number >= needed)
    }

    /// It comes with CMake.
    pub fn ctest(&self) -> PathBuf {
        match self.cmake.extension() {
            Some(ending) => self.cmake.with_file_name("ctest").with_extension(ending),
            None => self.cmake.with_file_name("ctest"),
        }
    }

    /// CMake only says what to do. Another program starts the compilers.
    pub fn can_build(&self) -> bool {
        self.ninja.is_some() || self.has_make
    }
}

/// The version that a project asks for in its first lines, without running it.
pub fn needed(folder: &Path) -> Option<(u32, u32)> {
    let text = fs::read(folder.join(FILE_NAME)).ok()?;
    let text = String::from_utf8_lossy(&text);
    let script = Script::read(&text);
    let mut calls = script.calls.iter();
    let call = calls.find(|call| script.name(call) == "cmake_minimum_required")?;
    if !script.argument(call, 0)?.eq_ignore_ascii_case("VERSION") {
        return None;
    }
    // It can name a second one, up to which the project was tried: `3.10...4.2`.
    number(script.argument(call, 1)?.split("...").next()?)
}

/// The first CMake that is new enough for the project, or for the app if none is. It starts each once, so call it away from the
/// window. `own` are folders of the app, which come after those of the computer: the
/// person knows those from the terminal.
pub fn find(own: &[PathBuf], needed: Option<(u32, u32)>) -> Option<Tools> {
    let path = env::var_os("PATH").unwrap_or_default();
    let folders: Vec<PathBuf> = env::split_paths(&path)
        .chain(usual_folders())
        .chain(own.iter().cloned())
        .collect();
    find_in(&folders, needed)
}

/// Those of a Linux in WSL. The app has none for it, but one command installs them there.
pub fn find_in_linux(wsl: &Wsl) -> Option<Tools> {
    let cmake = wsl.program("cmake")?;
    let (version, number) = ask(&cmake)?;
    (number >= OLDEST).then(|| Tools {
        cmake,
        version,
        number,
        ninja: wsl.program("ninja"),
        has_make: wsl.program("make").is_some(),
    })
}

pub(crate) fn find_in(folders: &[PathBuf], needed: Option<(u32, u32)>) -> Option<Tools> {
    let named = |name: &str| {
        let name = format!("{name}{}", env::consts::EXE_SUFFIX);
        let places = folders.iter().map(move |folder| folder.join(&name));
        places.filter(|path| path.is_file())
    };
    let ninja = named("ninja").next();
    let make = if cfg!(windows) {
        "mingw32-make"
    } else {
        "make"
    };
    let has_make = named(make).any(|make| !is_only_an_installer(&make));
    let mut found = named("cmake").filter_map(|cmake| {
        let (version, number) = ask(&cmake)?;
        (number >= OLDEST).then(|| Tools {
            cmake,
            version,
            number,
            ninja: ninja.clone(),
            has_make,
        })
    });
    let first = found.next()?;
    if first.is_enough_for(needed) {
        return Some(first);
    }
    Some(found.find(|it| it.is_enough_for(needed)).unwrap_or(first))
}

/// Programs opened from the desktop often get a shorter `PATH` than a terminal.
fn usual_folders() -> Vec<PathBuf> {
    let folders: &[&str] = if cfg!(windows) {
        &[
            r"C:\Program Files\CMake\bin",
            r"C:\msys64\ucrt64\bin",
            r"C:\msys64\mingw64\bin",
        ]
    } else {
        &[
            "/usr/local/bin",
            "/opt/homebrew/bin",
            "/Applications/CMake.app/Contents/bin",
            "/snap/bin",
        ]
    };
    folders.iter().map(PathBuf::from).collect()
}

fn ask(cmake: &Path) -> Option<(String, (u32, u32))> {
    let mut command = process::command(cmake);
    command.arg("--version");
    let answer = process::run(command, &AtomicBool::new(false)).ok()??;
    answer.status.success().then(|| read(&answer.output))?
}

fn read(text: &str) -> Option<(String, (u32, u32))> {
    let version = text.lines().next()?.strip_prefix("cmake version ")?.trim();
    Some((version.to_owned(), number(version)?))
}

pub(crate) fn number(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split(['.', '-']);
    let mut number = || parts.next()?.parse().ok();
    Some((number()?, number()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_versions() {
        let text = "cmake version 3.28.3\r\n\r\nCMake suite maintained";
        assert_eq!(read(text), Some(("3.28.3".into(), (3, 28))));
        assert_eq!(read("cmake version 4.2.0-rc1").unwrap().1, (4, 2));
        assert_eq!(read("something else"), None);
    }

    #[test]
    fn reads_what_a_project_needs() {
        let folder = tempfile::tempdir().unwrap();
        let needs = |text: &str| {
            fs::write(folder.path().join(FILE_NAME), text).unwrap();
            needed(folder.path())
        };
        let plain = "# cmake_minimum_required(VERSION 9.9)\ncmake_minimum_required(VERSION 4.0)";
        assert_eq!(needs(plain), Some((4, 0)));
        let range = "CMAKE_MINIMUM_REQUIRED(version 3.10.2...4.3 FATAL_ERROR)";
        assert_eq!(needs(range), Some((3, 10)));
        assert_eq!(needs("cmake_minimum_required(VERSION ${OURS})"), None);
        assert_eq!(needs("project(a)"), None);
    }

    #[cfg(unix)]
    #[test]
    fn takes_a_newer_one_for_a_project_that_needs_it() {
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        for (name, version) in [("old", "3.28.3"), ("new", "4.5.1")] {
            fs::create_dir(place(name)).unwrap();
            let script = format!("#!/bin/sh\necho cmake version {version}\n");
            // Written by another program, or a test that starts one now keeps it busy.
            let done = std::process::Command::new("/bin/sh")
                .args(["-c", "printf '%s' \"$1\" > \"$0\" && chmod +x \"$0\""])
                .arg(place(name).join("cmake"))
                .arg(script)
                .status();
            assert!(done.unwrap().success());
        }
        let folders = [place("old"), place("new")];
        let version = |needed| find_in(&folders, needed).unwrap().version;
        assert_eq!(version(None), "3.28.3");
        assert_eq!(version(Some((3, 20))), "3.28.3");
        assert_eq!(version(Some((4, 0))), "4.5.1");
        assert_eq!(version(Some((5, 0))), "3.28.3");
    }
}
