//! The files of a folder on this computer, and changing them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clover_words::t;
use clover_workspace::files::{self, is_generated};
use clover_workspace::history::History;
use clover_workspace::save::{self, Stamp};
use clover_workspace::{names, trash};

use crate::content::{Hash, received, shared};
use crate::workspaces::DESCRIPTION;

/// The web IDE can't open larger ones.
pub const MOST_BYTES: usize = 4 * 1024 * 1024;
/// A notebook can have large results, which don't go along.
const MOST_READ: u64 = 64 * 1024 * 1024;
const MOST_FILES: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub sha: String,
    pub can_start: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Contents {
    pub files: BTreeMap<String, Found>,
    /// Folders without files.
    pub empty: BTreeSet<String>,
    /// What isn't shared, such as large files and links. Nothing may change there.
    pub left_out: BTreeSet<String>,
}

/// The names of files that didn't change since they were read.
#[derive(Debug, Default)]
pub struct Memory(HashMap<PathBuf, (Stamp, Hash, Option<String>)>);

/// Whether this part of a path is for files that tools make or that belong to a system.
/// They are different on each computer.
pub fn is_private(name: &str) -> bool {
    let lower = name.to_lowercase();
    [".git", ".hg", ".ds_store", "thumbs.db", "desktop.ini"].contains(&lower.as_str())
        || name.starts_with(".clover-")
        || is_generated(name) && (!name.starts_with('.') || name == ".cache")
}

/// A name that every system allows.
pub fn is_allowed(name: &str) -> bool {
    // A dash only matters for files that a compiler gets.
    !name.contains('\u{fffd}') && names::problem(name.trim_start_matches('-')).is_none()
}

pub fn parents(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(at, _)| &path[..at])
}

fn place(root: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(root.to_owned(), |all, part| all.join(part))
}

fn about(path: &Path) -> impl Fn(io::Error) -> io::Error {
    let name = path.display().to_string();
    move |error| io::Error::new(error.kind(), format!("{name}: {error}"))
}

/// Reads everything, or nothing if one file can't be read: it would look deleted.
pub fn read(root: &Path, hash: Hash, memory: &mut Memory) -> io::Result<Contents> {
    let mut contents = Contents::default();
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            t!("{root} isn't there.", root = root.display()),
        ));
    }
    walk(root, "", hash, memory, &mut contents)?;
    Ok(contents)
}

fn walk(
    folder: &Path,
    inside: &str,
    hash: Hash,
    memory: &mut Memory,
    contents: &mut Contents,
) -> io::Result<()> {
    let before = contents.files.len();
    for entry in files::list(folder).map_err(about(folder))? {
        let path = match inside {
            "" => entry.name.clone(),
            _ => format!("{inside}/{}", entry.name),
        };
        if path == DESCRIPTION {
            continue;
        }
        if is_private(&entry.name) {
            contents.left_out.insert(path);
            continue;
        }
        // What a link leads to isn't in this folder.
        if !is_allowed(&entry.name) || entry.path.is_symlink() {
            contents.left_out.insert(path);
        } else if entry.is_folder {
            walk(&entry.path, &path, hash, memory, contents)?;
        } else {
            match name_of(&entry.path, hash, memory).map_err(about(&entry.path))? {
                Some(sha) => {
                    let can_start = can_start(&entry.path);
                    contents.files.insert(path, Found { sha, can_start });
                }
                None => {
                    contents.left_out.insert(path);
                }
            }
            if contents.files.len() > MOST_FILES {
                return Err(io::Error::other(t!(
                    "This folder has more than {MOST_FILES} files. That is too much to sync.",
                    MOST_FILES
                )));
            }
        }
    }
    if before == contents.files.len() && !inside.is_empty() {
        contents.empty.insert(inside.to_owned());
    }
    Ok(())
}

fn name_of(path: &Path, hash: Hash, memory: &mut Memory) -> io::Result<Option<String>> {
    let stamp = save::stamp(path)?;
    if let Some((known, by, sha)) = memory.0.get(path)
        && *known == stamp
        && *by == hash
    {
        return Ok(sha.clone());
    }
    let sha = contents(path)?.map(|bytes| hash.name(&bytes));
    memory.0.insert(path.to_owned(), (stamp, hash, sha.clone()));
    Ok(sha)
}

fn contents(path: &Path) -> io::Result<Option<Vec<u8>>> {
    if fs::metadata(path)?.len() > MOST_READ {
        return Ok(None);
    }
    let bytes = shared(path, fs::read(path)?);
    Ok((bytes.len() <= MOST_BYTES).then_some(bytes))
}

/// What of a file is shared.
pub fn contents_of(root: &Path, path: &str) -> io::Result<Vec<u8>> {
    let path = place(root, path);
    let bytes = contents(&path).map_err(about(&path))?;
    bytes.ok_or_else(|| about(&path)(io::Error::other(t("it became too large"))))
}

#[cfg(unix)]
fn can_start(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|facts| facts.permissions().mode() & 0o100 != 0)
}

#[cfg(not(unix))]
fn can_start(_: &Path) -> bool {
    false
}

#[cfg(unix)]
fn let_start(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)?.permissions();
    // Whoever may read it may start it.
    let readable = permissions.mode() & 0o444;
    permissions.set_mode(permissions.mode() | readable >> 2);
    fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
fn let_start(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Changes the files of a folder. The history of each keeps what was there.
pub struct Editor<'a> {
    pub root: &'a Path,
    pub hash: Hash,
    pub history: &'a History,
}

impl Editor<'_> {
    /// Whether the file is still what the decision was about. Someone may have saved it
    /// since, and then the next sync decides again.
    fn is_still(&self, path: &Path, expected: Option<&str>) -> io::Result<bool> {
        if !path.exists() {
            return Ok(expected.is_none());
        }
        let now = contents(path)?.map(|bytes| self.hash.name(&bytes));
        Ok(expected.is_some() && now.as_deref() == expected)
    }

    /// Writes a file that came in. The answer is its name here, or nothing if it changed
    /// in the meantime.
    pub fn put(
        &self,
        path: &str,
        theirs: &[u8],
        expected: Option<&str>,
        starts: bool,
    ) -> io::Result<Option<String>> {
        let target = place(self.root, path);
        let with = about(&target);
        if !self.is_still(&target, expected).map_err(&with)? {
            return Ok(None);
        }
        let mine = match expected {
            Some(_) => Some(fs::read(&target).map_err(&with)?),
            None => None,
        };
        if let Some(mine) = &mine {
            self.history.keep(&target, mine).map_err(&with)?;
        }
        let new = received(&target, theirs, mine.as_deref());
        save::write(&target, &new).map_err(&with)?;
        if starts {
            let_start(&target).map_err(&with)?;
        }
        Ok(Some(self.hash.name(&shared(&target, new))))
    }

    /// Moves a file to the trash. The answer is whether it is gone.
    pub fn remove(&self, path: &str, expected: &str) -> io::Result<bool> {
        let target = place(self.root, path);
        let with = about(&target);
        if !target.exists() {
            return Ok(true);
        }
        if !self.is_still(&target, Some(expected)).map_err(&with)? {
            return Ok(false);
        }
        let mine = fs::read(&target).map_err(&with)?;
        self.history.keep(&target, &mine).map_err(&with)?;
        trash::move_to_trash(&target).map_err(&with)?;
        Ok(true)
    }

    /// Removes folders that have nothing anymore.
    pub fn tidy(&self, folders: impl Iterator<Item = String>) {
        let mut all: Vec<_> = folders.collect();
        // The inner ones first.
        all.sort_by_key(|path| std::cmp::Reverse(path.len()));
        for path in all {
            // This only works for an empty one.
            let _ = fs::remove_dir(place(self.root, &path));
        }
    }

    pub fn add_folder(&self, path: &str) -> io::Result<()> {
        fs::create_dir_all(place(self.root, path))
    }

    /// A name beside this one that is free, such as `list-github.c`.
    pub fn free_copy(&self, path: &str) -> String {
        let (folder, name) = match path.rsplit_once('/') {
            Some((folder, name)) => (format!("{folder}/"), name),
            None => (String::new(), path),
        };
        let (stem, end) = match name.rfind('.') {
            Some(at) if at > 0 => name.split_at(at),
            _ => (name, ""),
        };
        let numbers = std::iter::once(String::new()).chain((2..).map(|at| format!("-{at}")));
        let mut names = numbers.map(|number| format!("{folder}{stem}-github{number}{end}"));
        names
            .find(|name| !place(self.root, name).exists())
            .expect("there is always another number")
    }
}
