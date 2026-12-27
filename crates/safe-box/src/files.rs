//! The files of the box, which are beside this program, and paths of the computer
//! as WebAssembly programs know them.

use std::path::{Component, Path, PathBuf, Prefix};

use wasmtime::{Result, format_err};
use wasmtime_wasi::FsPerms;

use crate::engine::Folder;

/// The name of the box for the compiler.
pub const BOX: &str = "/safe-box";

/// `scripts/safe-box.sh` fills it.
pub struct Files(PathBuf);

impl Files {
    pub fn find() -> Result<Self> {
        let program = std::env::current_exe()?;
        let folder = std::env::var_os("CLOVER_SAFE_BOX")
            .map(PathBuf::from)
            .or_else(|| Some(program.parent()?.to_owned()));
        folder
            .map(Self)
            .ok_or_else(|| format_err!("The folder of the safe box can't be found"))
    }

    pub fn tool(&self, name: &str) -> PathBuf {
        self.0.join(name).with_added_extension("tool")
    }

    pub fn folder(&self) -> Folder {
        Folder::new(&self.0, BOX, FsPerms::ReadOnly)
    }

    /// The functions of C23 that the C library lacks, each file on its own.
    pub fn additions(&self) -> Result<Vec<String>> {
        let folder = "lib/additions";
        let mut names = Vec::new();
        for entry in std::fs::read_dir(self.0.join(folder))? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            names.push(format!("{BOX}/{folder}/{name}"));
        }
        names.sort();
        Ok(names)
    }
}

/// Programs in the box only know "/" between folders, which Windows understands
/// too.
pub fn name_of(path: &str) -> String {
    if cfg!(windows) {
        // The long form of a path, as Windows itself gives it to programs.
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        path.replace('\\', "/")
    } else {
        path.to_owned()
    }
}

/// The whole computer for the compiler, which has to read the headers and write
/// the program wherever they are: "/", or each drive that `paths` are on. The
/// names are the starts of the paths, so messages have the paths as people know
/// them.
pub fn everything<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<Folder> {
    if !cfg!(windows) {
        return vec![Folder::new("/", "/", FsPerms::ReadWrite)];
    }
    let mut folders: Vec<Folder> = Vec::new();
    for path in paths {
        let Some((host, name)) = drive(Path::new(path)) else {
            continue;
        };
        if folders.iter().all(|known| known.name != name) {
            folders.push(Folder::new(host, name, FsPerms::ReadWrite));
        }
    }
    folders
}

/// "C:\" and "C:", or "\\server\share\" and "server/share".
fn drive(path: &Path) -> Option<(PathBuf, String)> {
    let Component::Prefix(prefix) = path.components().next()? else {
        return None;
    };
    let mut host = PathBuf::from(prefix.as_os_str());
    host.push(r"\");
    let name = match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => format!("{}:", char::from(letter)),
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            format!("{}/{}", server.to_string_lossy(), share.to_string_lossy())
        }
        _ => return None,
    };
    Some((host, name))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn knows_the_drives_of_paths() {
        let paths = [r"C:\a\b.c", "C:/x", "relative.c", r"\\pc\share\c.c", "D:/"];
        let names: Vec<_> = everything(paths)
            .into_iter()
            .map(|folder| folder.name)
            .collect();
        assert_eq!(names, ["C:", "pc/share", "D:"]);
        assert_eq!(name_of(r"\\?\C:\a b\c.c"), "C:/a b/c.c");
    }
}
