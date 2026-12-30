//! Listing, creating, renaming and copying files and folders.

use clover_words::t;
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_folder: bool,
}

/// Files of the system and of Git, which nobody opens from a list.
const HIDDEN: [&str; 5] = [".git", ".DS_Store", "Thumbs.db", "desktop.ini", ".hg"];
/// Folders full of files that tools made. They can be opened, but searching in
/// them would bury the results.
const GENERATED: [&str; 8] = [
    "build",
    "out",
    "bin",
    "obj",
    "target",
    "node_modules",
    ".cache",
    "dist",
];

/// Folders with a dot whose files people write themselves.
const WRITTEN: [&str; 5] = [
    ".github",
    ".gitlab",
    ".vscode",
    ".circleci",
    ".devcontainer",
];

pub fn is_generated(name: &str) -> bool {
    GENERATED.contains(&name)
        || name.starts_with("cmake-build-")
        || (name.starts_with('.') && !WRITTEN.contains(&name))
}

/// What a folder holds: folders first, then files, in the order people expect
/// ("part2" before "part10").
pub fn list(folder: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)? {
        // A file that disappears while we read is not a reason to show nothing.
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if HIDDEN.contains(&name.as_str()) || name.starts_with(".clover-") {
            continue;
        }
        let path = entry.path();
        // Asking for each path once more takes long in a folder with many files.
        let is_folder = match entry.file_type() {
            Ok(kind) if !kind.is_symlink() => kind.is_dir(),
            _ => path.is_dir(),
        };
        entries.push(Entry {
            is_folder,
            path,
            name,
        });
    }
    entries.sort_by(|a, b| {
        b.is_folder
            .cmp(&a.is_folder)
            .then_with(|| natural_order(&a.name, &b.name))
    });
    Ok(entries)
}

/// Compares names without regard to upper case, and their numbers by value.
pub fn natural_order(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a, b);
    loop {
        let (Some(l), Some(r)) = (left.chars().next(), right.chars().next()) else {
            return left.len().cmp(&right.len()).then_with(|| a.cmp(b));
        };
        if l.is_ascii_digit() && r.is_ascii_digit() {
            let (l, r) = (take_number(&mut left), take_number(&mut right));
            let order = l.len().cmp(&r.len()).then_with(|| l.cmp(r));
            if order != Ordering::Equal {
                return order;
            }
            continue;
        }
        let order = l.to_lowercase().cmp(r.to_lowercase());
        if order != Ordering::Equal {
            return order;
        }
        left = &left[l.len_utf8()..];
        right = &right[r.len_utf8()..];
    }
}

fn take_number<'a>(text: &mut &'a str) -> &'a str {
    let end = text
        .find(|char: char| !char.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, rest) = text.split_at(end);
    *text = rest;
    number.trim_start_matches('0')
}

/// Every file below a folder, without generated and hidden ones. It stops at
/// `limit`, so that opening a whole disk by mistake stays harmless. Those near the
/// top come first then, since a project has its own there.
pub fn all(root: &Path, limit: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = VecDeque::from([root.to_owned()]);
    'folders: while let Some(folder) = folders.pop_front() {
        for entry in list(&folder).unwrap_or_default() {
            if found.len() >= limit {
                break 'folders;
            }
            if !entry.is_folder {
                found.push(entry.path);
            // Following a link to a folder could go around in circles.
            } else if !is_generated(&entry.name) && !entry.path.is_symlink() {
                folders.push_back(entry.path);
            }
        }
    }
    found.sort();
    found
}

pub fn create_file(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // Fails if the file exists, also when it appeared a moment ago.
    let mut file = fs::File::create_new(path)?;
    io::Write::write_all(&mut file, contents.as_bytes())
}

/// Renames or moves, and never replaces something that is there already.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    // On most Windows and macOS disks, "Main.c" and "main.c" are the same file,
    // and changing only the case is a normal wish.
    let same = matches!((fs::canonicalize(from), fs::canonicalize(to)), (Ok(a), Ok(b)) if a == b);
    if to.symlink_metadata().is_ok() && !same {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            t("something with this name exists already"),
        ));
    }
    if to.starts_with(from) && !same {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t("a folder can't be moved into itself"),
        ));
    }
    fs::rename(from, to)
}

/// Where a file is after it or a folder around it moved.
pub fn new_path(file: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = file.strip_prefix(from).ok()?;
    // Joining nothing would add a slash at the end.
    Some(if rest.as_os_str().is_empty() {
        to.to_owned()
    } else {
        to.join(rest)
    })
}

/// A free name in the same folder, such as `main copy.c`.
pub fn free_name(path: &Path) -> PathBuf {
    if path.symlink_metadata().is_err() {
        return path.to_owned();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    (1..)
        .map(|number| {
            let number = if number == 1 {
                String::new()
            } else {
                format!(" {number}")
            };
            path.with_file_name(format!("{stem} copy{number}{extension}"))
        })
        .find(|candidate| candidate.symlink_metadata().is_err())
        .expect("numbers don't end")
}

/// Copies a file or a whole folder. The new place must be free.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if to.starts_with(from) && from.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t("a folder can't be copied into itself"),
        ));
    }
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            t("something with this name exists already"),
        ));
    }
    if !from.is_dir() {
        return fs::copy(from, to).map(drop);
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_folders_first_in_natural_order() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        for name in ["part10.c", "part2.c", "Main.c", ".DS_Store"] {
            fs::write(at(name), "").unwrap();
        }
        fs::create_dir_all(at("src")).unwrap();
        fs::create_dir_all(at(".git")).unwrap();
        let names: Vec<_> = list(folder.path())
            .unwrap()
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["src", "Main.c", "part2.c", "part10.c"]);
    }

    #[test]
    fn natural_order_is_a_real_order() {
        assert_eq!(
            natural_order("a01", "a1"),
            natural_order("a1", "a01").reverse()
        );
        assert_ne!(natural_order("a01", "a1"), Ordering::Equal);
        assert_eq!(natural_order("été", "Été2"), Ordering::Less);
    }

    #[test]
    fn leaves_out_what_tools_made() {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "src/a.c",
            "build/a.o",
            ".vs/x.json",
            ".github/workflows/test.yml",
            "cmake-build-debug/b.c",
        ] {
            create_file(&folder.path().join(name), "").unwrap();
        }
        // People write what GitHub does with their project themselves.
        let theirs = [".github/workflows/test.yml", "src/a.c"];
        assert_eq!(
            all(folder.path(), 100),
            theirs.map(|name| folder.path().join(name))
        );
        assert_eq!(all(folder.path(), 0), Vec::<PathBuf>::new());
    }

    #[test]
    fn starts_near_the_top_of_a_large_folder() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a/deep/1.c", "a/2.c", "z/3.c", "z/deep/4.c", "5.c"] {
            create_file(&folder.path().join(name), "").unwrap();
        }
        let near = ["5.c", "a/2.c", "z/3.c"].map(|name| folder.path().join(name));
        assert_eq!(all(folder.path(), 3), near);
    }

    #[test]
    fn never_replaces_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (folder.path().join("a.c"), folder.path().join("b.c"));
        create_file(&a, "a").unwrap();
        create_file(&b, "b").unwrap();
        assert!(create_file(&a, "").is_err());
        assert!(rename(&a, &b).is_err());
        assert!(copy(&a, &b).is_err());
        assert_eq!(fs::read_to_string(&b).unwrap(), "b");
        assert_eq!(free_name(&a), folder.path().join("a copy.c"));
        copy(&a, &free_name(&a)).unwrap();
        assert_eq!(free_name(&a), folder.path().join("a copy 2.c"));
    }

    #[test]
    fn a_folder_stays_out_of_itself() {
        let folder = tempfile::tempdir().unwrap();
        let src = folder.path().join("src");
        create_file(&src.join("a.c"), "").unwrap();
        assert!(rename(&src, &src.join("inner")).is_err());
        assert!(copy(&src, &src.join("inner")).is_err());
        copy(&src, &folder.path().join("other")).unwrap();
        assert!(folder.path().join("other/a.c").exists());
    }

    #[test]
    fn follows_moved_files() {
        let new = |file: &str, from: &str, to: &str| {
            new_path(Path::new(file), Path::new(from), Path::new(to))
        };
        assert_eq!(new("/a/b.c", "/a/b.c", "/a/c.c"), Some("/a/c.c".into()));
        assert_eq!(new("/a/b/c.c", "/a/b", "/d"), Some("/d/c.c".into()));
        assert_eq!(new("/a/bc.c", "/a/b", "/d"), None);
    }
}
