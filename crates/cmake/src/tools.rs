//! Finds CMake and the program that starts the compilers for it.

use std::env;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use clover_toolchain::compiler::is_only_an_installer;
use clover_toolchain::process;
use clover_toolchain::wsl::Wsl;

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

/// The first CMake that is new enough. It starts each once, so call it away from the
/// window. `own` are folders of the app, which come after those of the computer: the
/// person knows those from the terminal.
pub fn find(own: &[PathBuf]) -> Option<Tools> {
    let path = env::var_os("PATH").unwrap_or_default();
    let folders: Vec<PathBuf> = env::split_paths(&path)
        .chain(usual_folders())
        .chain(own.iter().cloned())
        .collect();
    find_in(&folders)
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

pub(crate) fn find_in(folders: &[PathBuf]) -> Option<Tools> {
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
    named("cmake").find_map(|cmake| {
        let (version, number) = ask(&cmake)?;
        (number >= OLDEST).then(|| Tools {
            cmake,
            version,
            number,
            ninja: ninja.clone(),
            has_make,
        })
    })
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
    let mut parts = version.split(['.', '-']);
    let mut number = || parts.next()?.parse().ok();
    Some((version.to_owned(), (number()?, number()?)))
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
}
