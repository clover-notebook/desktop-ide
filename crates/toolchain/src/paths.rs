//! Names of files as compilers and build tools write them.

use std::path::{Component, Path, PathBuf};

/// Without `.` and `..`, so that the same file always has the same name, and with the
/// separators of this system.
pub fn joined(folder: &Path, path: &str) -> PathBuf {
    let mut whole = PathBuf::new();
    for part in folder.join(path).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                whole.pop();
            }
            part => whole.push(part),
        }
    }
    whole
}
