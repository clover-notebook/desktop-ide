//! Where the app keeps its own files. None of them is in the user's projects.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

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

/// Makes the folders of the app and keeps other people of the computer out of them:
/// they have unsaved code and older versions of files. Linux lets everyone read a new
/// folder, while Windows and macOS keep these places to one person by themselves.
pub fn prepare() {
    for folder in [data(), cache()] {
        keep_private(&folder);
    }
}

/// Without success the app still works, and whatever needs the folder says what is wrong.
fn keep_private(folder: &Path) {
    let _ = std::fs::create_dir_all(folder);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700));
    }
}

/// The folder that the person chose for downloads.
static CHOSEN: RwLock<Option<PathBuf>> = RwLock::new(None);

pub const LIBRARIES: &str = "libraries";
pub const TOOLS: &str = "tools";
/// The folders in the one for downloads.
const SHELVES: [&str; 2] = [LIBRARIES, TOOLS];

/// The folder of the app in one that the person chose, so that ours and theirs never mix.
pub fn downloads_in(chosen: &Path) -> PathBuf {
    let name = "Clover Notebook";
    if chosen.file_name().is_some_and(|last| last == name) {
        chosen.to_owned()
    } else {
        chosen.join(name)
    }
}

/// Libraries and tools that all projects share. They can be large, so people can keep
/// them on another disk.
pub fn downloads() -> PathBuf {
    let chosen = CHOSEN.read().expect("no thread fails").clone();
    chosen.unwrap_or_else(cache)
}

/// Uses another folder from now on, or the usual one. It moves nothing.
pub fn set_downloads(folder: &str) {
    // Another path would mean something else in each folder that the app starts in.
    let folder = Some(PathBuf::from(folder)).filter(|folder| folder.is_absolute());
    *CHOSEN.write().expect("no thread fails") = folder;
}

/// Whether a file belongs to the app or to a library, and not to a project.
pub fn is_ours(path: &Path) -> bool {
    let ours = SHELVES.map(|name| downloads().join(name));
    path.starts_with(cache()) || ours.iter().any(|folder| path.starts_with(folder))
}

/// Whether a file belongs to a compiler, to the system or to a library, such as `stdio.h`.
/// A letter typed there by accident breaks every program.
pub fn is_of_tools(path: &Path) -> bool {
    const SYSTEM: [&str; 6] = [
        "/usr",
        "/nix",
        "/opt/homebrew",
        "/Library/Developer",
        "/System",
        "/Applications",
    ];
    let ours = [toolchain(), safe_box(), build_tools()];
    let mut ours = ours.iter().filter(|folder| folder.is_absolute());
    is_ours(path)
        || ours.any(|folder| path.starts_with(folder))
        || (cfg!(unix) && SYSTEM.iter().any(|folder| path.starts_with(folder)))
        || path.ancestors().any(is_beside_a_compiler)
}

/// Compilers have their headers in `include` or `lib` beside the folder `bin`.
fn is_beside_a_compiler(folder: &Path) -> bool {
    let name = folder.file_name().and_then(|name| name.to_str());
    let Some(root) = folder
        .parent()
        .filter(|_| matches!(name, Some("include" | "lib")))
    else {
        return false;
    };
    let ending = std::env::consts::EXE_SUFFIX;
    let mut names = ["gcc", "clang"].iter();
    names.any(|name| root.join("bin").join(format!("{name}{ending}")).is_file())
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
        .or_else(|| {
            // The app for the Mac is for two kinds of processors, and has a compiler for
            // each. macOS wants only programs of the app itself in the folder `MacOS`.
            let own = installed()?;
            match (cfg!(target_os = "macos"), std::env::consts::ARCH) {
                (false, _) => Some(own.join("toolchain")),
                (true, "aarch64") => Some(own.parent()?.join("Resources/toolchain/arm64")),
                (true, other) => Some(own.parent()?.join("Resources/toolchain").join(other)),
            }
        })
        .unwrap_or_default()
}

/// CMake and Ninja, on systems whose installer brings them.
pub fn build_tools() -> PathBuf {
    let own = installed().unwrap_or_default();
    match own.parent() {
        Some(contents) if cfg!(target_os = "macos") => contents.join("Resources/build-tools"),
        _ => own.join("build-tools"),
    }
}

/// Where programs run that Windows blocks. It is a folder of its own, so that it
/// could also be downloaded later instead of coming with the app.
pub fn safe_box() -> PathBuf {
    std::env::var_os("CLOVER_SAFE_BOX")
        .map(PathBuf::from)
        .or_else(|| Some(installed()?.join("safe-box")))
        .unwrap_or_default()
}

/// A page with the licenses of everything inside the app. `packaging/` makes it.
pub fn licenses() -> Option<PathBuf> {
    let folder = installed()?;
    let page = if cfg!(target_os = "macos") {
        // Beside `MacOS` in the app, where macOS wants everything but programs.
        folder.parent()?.join("Resources/licenses.html")
    } else {
        folder.join("licenses.html")
    };
    page.is_file().then_some(page)
}

/// The folder of the program, where the installer puts what belongs to it.
fn installed() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    // The one in `PATH` can be a link to it, except on Windows.
    let real = (!cfg!(windows))
        .then(|| program.canonicalize().ok())
        .flatten();
    Some(real.unwrap_or(program).parent()?.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn keeps_others_out() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let data = folder.path().join("new/clover é");
        keep_private(&data);
        let mode = std::fs::metadata(&data).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn knows_the_files_of_tools() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("compiler é");
        let header = root.join("include/c++/vector");
        let project = folder.path().join("project/include/list.h");
        assert!(!is_of_tools(&header) && !is_of_tools(&project));
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let name = format!("clang{}", std::env::consts::EXE_SUFFIX);
        std::fs::write(root.join("bin").join(name), "").unwrap();
        assert!(is_of_tools(&header));
        assert!(!is_of_tools(&project));
        assert!(!is_of_tools(&root.join("readme.txt")));
        assert!(is_of_tools(&cache().join("libraries/raylib.h")));
        assert_eq!(is_of_tools(Path::new("/usr/include/stdio.h")), cfg!(unix));
    }
}
