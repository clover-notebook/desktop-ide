//! Brings folders to another place, which can be on another disk. The old ones stay
//! until the caller removes them, so nothing is lost when something goes wrong.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Copies folders, named by their path inside of `from`, to the same path inside of `to`.
/// Those that are there already stay as they are. If one fails, `to` is as before.
pub fn copy_folders(
    from: &Path,
    to: &Path,
    folders: &[PathBuf],
    on_percent: impl Fn(u8),
) -> io::Result<()> {
    let missing: Vec<_> = folders.iter().filter(|it| !to.join(it).exists()).collect();
    let mut all = 0;
    for folder in &missing {
        all += size(&from.join(folder))?;
    }
    fs::create_dir_all(to)?;
    // Says at once whether anything can be written there, also when there is nothing yet.
    let unfinished = tempfile::Builder::new().prefix(".moving-").tempdir_in(to)?;
    let mut copied = 0;
    let mut done: Vec<&PathBuf> = Vec::new();
    for (number, folder) in missing.into_iter().enumerate() {
        // It gets its name only once it is complete, so nobody finds half of it.
        let part = unfinished.path().join(number.to_string());
        let mut on_bytes = |bytes: u64| {
            copied += bytes;
            on_percent((copied * 100 / all.max(1)).min(100) as u8);
        };
        let result = copy(&from.join(folder), &part, &mut on_bytes).and_then(|()| {
            let place = to.join(folder);
            fs::create_dir_all(place.parent().unwrap_or(to))?;
            fs::rename(&part, place)
        });
        if let Err(error) = result {
            let _ = remove_folders(to, done);
            return Err(error);
        }
        done.push(folder);
    }
    Ok(())
}

/// Removes folders, and those around them that are empty then, up to `from` itself. It
/// goes on after one that can't be removed, and says so at the end.
pub fn remove_folders<'a>(
    from: &Path,
    folders: impl IntoIterator<Item = &'a PathBuf>,
) -> io::Result<()> {
    let mut result = Ok(());
    for folder in folders {
        let place = from.join(folder);
        if let Err(error) = fs::remove_dir_all(&place)
            && error.kind() != io::ErrorKind::NotFound
        {
            result = Err(error);
        }
        let around = place.ancestors().skip(1);
        for parent in around.take_while(|parent| parent.starts_with(from)) {
            // Fails for a folder that isn't empty, which is what we want.
            if fs::remove_dir(parent).is_err() {
                break;
            }
        }
    }
    result
}

fn size(folder: &Path) -> io::Result<u64> {
    let mut sum = 0;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        // Of a link itself, not of what it leads to.
        let facts = entry.metadata()?;
        sum += if facts.is_dir() {
            size(&entry.path())?
        } else {
            facts.len()
        };
    }
    Ok(sum)
}

fn copy(from: &Path, to: &Path, on_bytes: &mut dyn FnMut(u64)) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (old, new) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy(&old, &new, on_bytes)?;
        } else if kind.is_symlink() {
            copy_link(&old, &new)?;
        } else {
            on_bytes(fs::copy(&old, &new)?);
            keep_time(&old, &new)?;
        }
    }
    Ok(())
}

/// Tools compare times to see what has to be made again.
fn keep_time(old: &Path, new: &Path) -> io::Result<()> {
    let time = fs::metadata(old)?.modified()?;
    let result = fs::OpenOptions::new()
        .write(true)
        .open(new)
        .and_then(|file| file.set_modified(time));
    match result {
        // Some files can only be read, and then an exact time isn't worth a failure.
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(()),
        result => result,
    }
}

#[cfg(unix)]
fn copy_link(old: &Path, new: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(old)?, new)
}

/// Making links needs special rights on Windows, so this copies what they lead to.
#[cfg(not(unix))]
fn copy_link(old: &Path, new: &Path) -> io::Result<()> {
    if fs::metadata(old)?.is_dir() {
        copy(old, new, &mut |_| {})
    } else {
        fs::copy(old, new).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn write(folder: &Path, name: &str, text: &str) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn names(folder: &Path) -> Vec<String> {
        let all = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = all
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn brings_folders_to_another_place() {
        let root = tempfile::tempdir().unwrap();
        let (from, to) = (root.path().join("alt"), root.path().join("Été 2027/Clover"));
        write(&from, "libraries/fish/1.0/files/fish.h", "fish");
        write(&from, "libraries/fish/1.0/empty/.keep", "");
        write(&from, "tools/ninja/bin/ninja", "run");
        write(&from, "notes.txt", "mine");
        let folders = ["libraries/fish/1.0", "tools/ninja"].map(PathBuf::from);
        let last = Cell::new(0);
        copy_folders(&from, &to, &folders, |percent| last.set(percent)).unwrap();
        assert_eq!(last.get(), 100);
        assert_eq!(names(&to), ["libraries", "tools"]);
        let header = "libraries/fish/1.0/files/fish.h";
        assert_eq!(fs::read_to_string(to.join(header)).unwrap(), "fish");
        let time = |folder: &Path| {
            fs::metadata(folder.join(header))
                .unwrap()
                .modified()
                .unwrap()
        };
        assert_eq!(time(&from), time(&to));

        remove_folders(&from, &folders).unwrap();
        assert_eq!(names(&from), ["notes.txt"], "the others stay");
        remove_folders(&to, &folders).unwrap();
        assert!(!to.exists());
    }

    #[test]
    fn keeps_what_is_there_already() {
        let root = tempfile::tempdir().unwrap();
        let (from, to) = (root.path().join("from"), root.path().join("to"));
        write(&from, "fish/a", "new");
        write(&to, "fish/a", "old");
        copy_folders(&from, &to, &["fish".into()], |_| {}).unwrap();
        assert_eq!(fs::read_to_string(to.join("fish/a")).unwrap(), "old");
    }

    #[test]
    fn leaves_everything_as_it_was_after_a_failure() {
        let root = tempfile::tempdir().unwrap();
        let (from, to) = (root.path().join("from"), root.path().join("to"));
        write(&from, "fish/a", "a");
        write(&from, "crab/deep/b", "b");
        // A file is where a folder has to go.
        write(&to, "crab", "in the way");
        let folders = ["fish", "crab/deep"].map(PathBuf::from);
        copy_folders(&from, &to, &folders, |_| {}).unwrap_err();
        assert_eq!(names(&to), ["crab"]);
        assert!(from.join("fish/a").exists());

        write(root.path(), "file", "");
        copy_folders(&from, &root.path().join("file/inside"), &[], |_| {}).unwrap_err();
    }

    #[cfg(unix)]
    #[test]
    fn keeps_programs_runnable_and_links() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let (from, to) = (root.path().join("from"), root.path().join("to"));
        write(&from, "tool/run", "");
        fs::set_permissions(from.join("tool/run"), fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("run", from.join("tool/go")).unwrap();
        copy_folders(&from, &to, &["tool".into()], |_| {}).unwrap();
        let mode = fs::metadata(to.join("tool/run"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(fs::read_link(to.join("tool/go")).unwrap(), Path::new("run"));
    }
}
