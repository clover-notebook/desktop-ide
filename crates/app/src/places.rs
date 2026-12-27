//! Where the app keeps its own files. None of them is in the user's projects.

use std::path::PathBuf;

/// Settings, sessions, history and recovery.
pub fn data() -> PathBuf {
    if let Some(folder) = std::env::var_os("CLOVER_NOTEBOOK_HOME") {
        return folder.into();
    }
    if cfg!(windows) {
        folder("APPDATA", "AppData/Roaming").join("Clover Notebook")
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Clover Notebook")
    } else {
        folder("XDG_CONFIG_HOME", ".config").join("clover-notebook")
    }
}

/// Compiled files, which can be made again at any time.
pub fn cache() -> PathBuf {
    if let Some(folder) = std::env::var_os("CLOVER_NOTEBOOK_HOME") {
        return PathBuf::from(folder).join("cache");
    }
    if cfg!(windows) {
        folder("LOCALAPPDATA", "AppData/Local").join("Clover Notebook")
    } else if cfg!(target_os = "macos") {
        home().join("Library/Caches/Clover Notebook")
    } else {
        folder("XDG_CACHE_HOME", ".cache").join("clover-notebook")
    }
}

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(std::env::temp_dir)
}

fn folder(variable: &str, usual: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home().join(usual))
}

/// The compiler that is installed with the app.
pub fn toolchain() -> PathBuf {
    std::env::var_os("CLOVER_TOOLCHAIN")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.join("toolchain")))
        .unwrap_or_default()
}
