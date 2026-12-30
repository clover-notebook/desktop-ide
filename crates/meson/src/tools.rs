//! Finds Meson and Ninja.

use std::env;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use clover_toolchain::process;
use clover_toolchain::wsl::Wsl;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tools {
    pub meson: PathBuf,
    /// Such as "1.13.1". What one version made, another may not understand.
    pub version: String,
    pub ninja: PathBuf,
}

/// Those of this computer. `own` are folders of the app where Ninja can be. It starts
/// Meson once.
pub fn find(own: &[PathBuf]) -> Option<Tools> {
    let path = env::var_os("PATH").unwrap_or_default();
    let folders: Vec<PathBuf> = env::split_paths(&path)
        .chain(usual_folders())
        .chain(own.iter().cloned())
        .collect();
    let named = |name: &str| {
        let name = format!("{name}{}", env::consts::EXE_SUFFIX);
        let places = folders.iter().map(move |folder| folder.join(&name));
        places.filter(|path| path.is_file())
    };
    let ninja = named("ninja").next()?;
    let (meson, version) = named("meson")
        .find_map(|meson| Some((ask(&meson)?, meson)))
        .map(|(version, meson)| (meson, version))?;
    Some(Tools {
        meson,
        version,
        ninja,
    })
}

/// Those of a Linux in WSL.
pub fn find_in_linux(wsl: &Wsl) -> Option<Tools> {
    let meson = wsl.program("meson")?;
    Some(Tools {
        version: ask(&meson)?,
        meson,
        ninja: wsl.program("ninja")?,
    })
}

/// Programs opened from the desktop often get a shorter `PATH` than a terminal.
fn usual_folders() -> Vec<PathBuf> {
    if cfg!(windows) {
        return [
            r"C:\Program Files\Meson",
            r"C:\msys64\ucrt64\bin",
            r"C:\msys64\mingw64\bin",
        ]
        .map(PathBuf::from)
        .to_vec();
    }
    let mut folders = ["/usr/local/bin", "/opt/homebrew/bin"]
        .map(PathBuf::from)
        .to_vec();
    // Where Python puts programs of one person.
    folders.extend(env::home_dir().map(|home| home.join(".local/bin")));
    folders
}

fn ask(meson: &Path) -> Option<String> {
    let mut command = process::command(meson);
    command.arg("--version");
    let answer = process::run(command, &AtomicBool::new(false)).ok()??;
    let version = answer.output.trim().to_owned();
    let is_version = version.starts_with(|it: char| it.is_ascii_digit());
    (answer.status.success() && is_version).then_some(version)
}
