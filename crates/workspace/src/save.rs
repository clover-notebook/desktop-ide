//! Saving a file so that a crash, a full disk or a power cut never leaves it
//! half written: the new contents go into a file beside it, which then takes its
//! place in one step.

use clover_words::t;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What a file looked like when we last read or wrote it, to notice changes
/// that another program made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    length: u64,
}

pub fn stamp(path: &Path) -> io::Result<Stamp> {
    let facts = fs::metadata(path)?;
    Ok(Stamp {
        modified: facts.modified().ok(),
        length: facts.len(),
    })
}

pub fn write(path: &Path, contents: &[u8]) -> io::Result<Stamp> {
    // A link stays a link: what it leads to is replaced.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let existing = fs::metadata(&target).ok();
    if existing
        .as_ref()
        .is_some_and(|facts| facts.permissions().readonly())
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            t("the file is read-only"),
        ));
    }
    let folder = parent(&target);
    fs::create_dir_all(&folder)?;
    match tempfile::Builder::new()
        .prefix(".clover-")
        .tempfile_in(&folder)
    {
        Ok(mut new) => {
            new.write_all(contents)?;
            new.as_file().sync_all()?;
            match &existing {
                Some(facts) => fs::set_permissions(new.path(), facts.permissions())?,
                None => set_new_file_permissions(new.path(), &folder)?,
            }
            new.persist(&target).map_err(|error| error.error)?;
            sync_folder(&folder);
        }
        // Some folders let us change a file but not create one.
        Err(error) if existing.is_some() && error.kind() == io::ErrorKind::PermissionDenied => {
            let mut file = File::create(&target)?;
            file.write_all(contents)?;
            file.sync_all()?;
        }
        Err(error) => return Err(error),
    }
    stamp(&target)
}

fn parent(path: &Path) -> PathBuf {
    match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder.to_owned(),
        _ => PathBuf::from("."),
    }
}

/// Temporary files are private to the user. A new source file should get the
/// usual permissions instead, which only creating one shows.
#[cfg(unix)]
fn set_new_file_permissions(path: &Path, folder: &Path) -> io::Result<()> {
    let probe = folder.join(format!(".clover-probe-{}", std::process::id()));
    let usual = File::create(&probe).and_then(|file| file.metadata());
    let _ = fs::remove_file(&probe);
    fs::set_permissions(path, usual?.permissions())
}

#[cfg(not(unix))]
fn set_new_file_permissions(_: &Path, _: &Path) -> io::Result<()> {
    Ok(())
}

/// Makes the replacement itself survive a power cut. Not every file system can,
/// and the contents are safe without it.
fn sync_folder(folder: &Path) {
    if cfg!(unix)
        && let Ok(folder) = File::open(folder)
    {
        let _ = folder.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_a_file_and_leaves_nothing_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("src/main.c");
        write(&path, b"one").unwrap();
        let first = stamp(&path).unwrap();
        assert_ne!(write(&path, b"three").unwrap(), first);
        assert_eq!(fs::read(&path).unwrap(), b"three");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions_and_links() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let folder = tempfile::tempdir().unwrap();
        let (real, link) = (folder.path().join("run.sh"), folder.path().join("link.sh"));
        fs::write(&real, "a").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).unwrap();
        symlink(&real, &link).unwrap();
        write(&link, b"b").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"b");
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o755
        );

        let (ours, usual) = (folder.path().join("new.c"), folder.path().join("usual.c"));
        write(&ours, b"").unwrap();
        fs::write(&usual, "").unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode(&ours), mode(&usual));
    }

    #[test]
    fn refuses_a_read_only_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.c");
        fs::write(&path, "kept").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone()).unwrap();
        assert!(write(&path, b"lost").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"kept");
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).unwrap();
    }
}
