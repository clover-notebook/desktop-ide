//! A whole project as one ZIP file, and a project from one.

use clover_words::t;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::files;
use crate::names;
use crate::zip::{self, Entry, Writer};

const MOST_FILES: usize = 20_000;
const MOST_BYTES: usize = 1 << 30;

/// What someone should know about a new archive.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Packed {
    pub files: usize,
    /// Folders full of files that tools made, from the project.
    pub left_out: Vec<String>,
}

fn is_made_by_tools(name: &str) -> bool {
    // Others that start with a dot have settings that belong to the project.
    files::is_generated(name) && (!name.starts_with('.') || name == ".cache")
}

fn collect(
    root: &Path,
    folder: &Path,
    target: &Path,
    found: &mut Vec<(PathBuf, String)>,
    left_out: &mut Vec<String>,
) -> io::Result<()> {
    let all = files::list(folder)?;
    let name_of = |path: &Path| {
        let inside = path.strip_prefix(root).unwrap_or(path).components();
        let parts = inside.map(|part| part.as_os_str().to_string_lossy().into_owned());
        parts.collect::<Vec<_>>().join("/")
    };
    if all.is_empty() && folder != root {
        found.push((folder.to_owned(), name_of(folder) + "/"));
    }
    for entry in all {
        let name = name_of(&entry.path);
        if !entry.is_folder {
            if entry.path != target {
                found.push((entry.path, name));
            }
        } else if is_made_by_tools(&entry.name) {
            left_out.push(name);
        // Following a link to a folder could go around in circles.
        } else if !entry.path.is_symlink() {
            collect(root, &entry.path, target, found, left_out)?;
        }
    }
    Ok(())
}

/// Writes everything that people made in a folder into a new ZIP file. An older file
/// with this name stays until the new one is complete.
pub fn pack(root: &Path, target: &Path) -> io::Result<Packed> {
    let (mut found, mut left_out) = (Vec::new(), Vec::new());
    collect(root, root, target, &mut found, &mut left_out)?;
    let place = target.parent().unwrap_or(root);
    let new = tempfile::NamedTempFile::with_prefix_in(".clover-", place)?;
    let mut writer = Writer::new(BufWriter::new(new));
    for (path, name) in &found {
        if name.ends_with('/') {
            writer.add(name, &[], SystemTime::now(), false)?;
            continue;
        }
        let about = |error: io::Error| io::Error::new(error.kind(), format!("{name}: {error}"));
        let facts = fs::metadata(path).map_err(about)?;
        let bytes = fs::read(path).map_err(about)?;
        let changed = facts.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        writer
            .add(name, &bytes, changed, can_start(&facts))
            .map_err(about)?;
    }
    let mut file = writer.finish()?;
    file.flush()?;
    let file = file.into_inner().map_err(io::IntoInnerError::into_error)?;
    share_normally(file.as_file())?;
    file.persist(target)?;
    Ok(Packed {
        files: found
            .iter()
            .filter(|(_, name)| !name.ends_with('/'))
            .count(),
        left_out,
    })
}

#[cfg(unix)]
fn can_start(facts: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    facts.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn can_start(_: &fs::Metadata) -> bool {
    false
}

/// Temporary files are only for their owner.
#[cfg(unix)]
pub fn share_normally(file: &File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(fs::Permissions::from_mode(0o644))
}

#[cfg(not(unix))]
pub fn share_normally(_: &File) -> io::Result<()> {
    Ok(())
}

/// A ZIP file that someone wants to open as a project.
pub struct Package {
    archive: Vec<u8>,
    /// What belongs to the project, with where it goes.
    entries: Vec<(Entry, String)>,
    /// A name for the folder.
    pub name: String,
    /// What the project comes without.
    pub left_out: Vec<String>,
}

/// Data of tools and systems that archives often have by mistake.
fn is_foreign(part: &str) -> bool {
    [".git", "__macosx", ".ds_store"].contains(&part.to_lowercase().as_str())
}

/// The first part of a path that can't be on every computer, or that isn't wanted.
fn problem_in(name: &str) -> Option<String> {
    let path = name.strip_suffix('/').unwrap_or(name);
    let mut whole = String::new();
    for part in path.split('/') {
        whole += part;
        // Such a name is fine for a file that is only opened.
        let is_refused = names::problem(part).is_some() && !part.starts_with('-');
        if is_refused || is_foreign(part) {
            return Some(whole);
        }
        whole.push('/');
    }
    None
}

/// The one folder that everything is in, if there is one.
fn wrapper(entries: &[(Entry, String)]) -> Option<String> {
    let (first, _) = entries.first()?.1.split_once('/')?;
    let start = format!("{first}/");
    let is_around = entries.iter().all(|(_, name)| name.starts_with(&start));
    is_around.then_some(start)
}

impl Package {
    pub fn open(path: &Path) -> Result<Self, String> {
        let damaged = |_| t("This ZIP file can't be read. It may be damaged.").to_owned();
        let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
        if size > MOST_BYTES as u64 {
            return Err(t("This ZIP file is too large. Up to 1 GB can be opened.").into());
        }
        let archive = fs::read(path).map_err(|error| error.to_string())?;
        let all = zip::entries(&archive).map_err(damaged)?;
        if all.iter().any(|entry| entry.has_password) {
            return Err(t("This ZIP file has a password. Unpack it with another program.").into());
        }
        let mut left_out = Vec::new();
        let mut entries: Vec<(Entry, String)> = Vec::new();
        for entry in all {
            // Some programs for Windows write these.
            let name = entry.name.replace('\\', "/");
            let problem = match entry.is_link {
                true => Some(name.clone()),
                false => problem_in(&name),
            };
            match problem {
                Some(problem) if left_out.contains(&problem) => {}
                Some(problem) => left_out.push(problem),
                None => entries.push((entry, name)),
            }
        }
        // On Windows and macOS, the second one would replace the first.
        let mut taken = BTreeSet::new();
        let files = entries.iter().filter(|(_, name)| !name.ends_with('/'));
        for (_, name) in files.clone() {
            if !taken.insert(name.to_lowercase()) {
                return Err(t!("This ZIP file has two files called {name}.", name));
            }
        }
        let bytes: usize = files.map(|(entry, _)| entry.size).sum();
        if taken.len() > MOST_FILES || bytes > MOST_BYTES {
            return Err(t(
                "This ZIP file is too large. Projects can have up to 20,000 files and 1 GB.",
            )
            .into());
        }
        if taken.is_empty() {
            return Err(t("There are no files in this ZIP file.").into());
        }
        if let Some(start) = wrapper(&entries) {
            for (_, name) in &mut entries {
                name.drain(..start.len());
            }
            entries.retain(|(_, name)| !name.is_empty());
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        Ok(Self {
            archive,
            entries,
            name: match names::problem(&name) {
                Some(_) => "project".to_owned(),
                None => name.into_owned(),
            },
            left_out,
        })
    }

    pub fn files(&self) -> usize {
        let files = self.entries.iter();
        files.filter(|(_, name)| !name.ends_with('/')).count()
    }

    /// Fills a folder that is new or empty. If something goes wrong, there is nothing
    /// in it.
    pub fn unpack(&self, place: &Path) -> io::Result<()> {
        let parent = place.parent().unwrap_or(place);
        fs::create_dir_all(parent)?;
        let work = tempfile::Builder::new()
            .prefix(".clover-")
            .tempdir_in(parent)?;
        let new = work.path().join("new");
        fs::create_dir(&new)?;
        for (entry, name) in &self.entries {
            let path = new.join(name);
            if name.ends_with('/') {
                fs::create_dir_all(path)?;
                continue;
            }
            fs::create_dir_all(path.parent().unwrap_or(&new))?;
            fs::write(&path, zip::contents(&self.archive, entry)?)?;
            if entry.runs {
                let_start(&path)?;
            }
        }
        if place.is_dir() {
            // Only works if it is empty.
            fs::remove_dir(place)?;
        }
        fs::rename(&new, place)
    }
}

#[cfg(unix)]
fn let_start(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)?.permissions();
    // For those who may read it.
    let mode = permissions.mode();
    permissions.set_mode(mode | (mode & 0o444) >> 2);
    fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
fn let_start(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(files: &[(&str, &str)]) -> Result<Package, String> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("mon projet.zip");
        fs::write(&path, zip::zip(files)).unwrap();
        Package::open(&path)
    }

    fn names(package: &Package) -> Vec<&str> {
        package
            .entries
            .iter()
            .map(|(_, name)| name.as_str())
            .collect()
    }

    #[test]
    fn a_project_survives_the_way_there_and_back() {
        let folder = tempfile::Builder::new()
            .prefix("dossier é ")
            .tempdir()
            .unwrap();
        let root = folder.path().join("projet");
        for (name, text) in [
            ("src/main.c", "int main(void) {}\r\n"),
            (".vscode/tasks.json", "{}"),
            (".git/config", ""),
            ("build/main.o", "x"),
            ("notes é.md", "é"),
        ] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::create_dir(root.join("empty")).unwrap();
        // It is inside of what it packs.
        let target = root.join("projet.zip");
        fs::write(&target, "older").unwrap();
        let packed = pack(&root, &target).unwrap();
        assert_eq!(packed.files, 3);
        assert_eq!(packed.left_out, ["build"]);

        let package = Package::open(&target).unwrap();
        assert_eq!((package.name.as_str(), package.files()), ("projet", 3));
        let place = folder.path().join("again/projet");
        package.unpack(&place).unwrap();
        let source = fs::read_to_string(place.join("src/main.c")).unwrap();
        assert_eq!(source, "int main(void) {}\r\n");
        assert_eq!(fs::read_to_string(place.join("notes é.md")).unwrap(), "é");
        assert!(place.join("empty").is_dir() && place.join(".vscode/tasks.json").is_file());
        // Something is there now.
        assert!(package.unpack(&place).is_err());
        assert!(place.join("src/main.c").is_file());
        let left = fs::read_dir(place.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1);
    }

    #[test]
    fn never_leaves_its_folder() {
        let package = open(&[
            ("a.c", ""),
            ("../b.c", ""),
            ("/c.c", ""),
            ("x\\..\\..\\d.c", ""),
            ("C:/e.c", ""),
            ("con.c", ""),
            ("app/.git/hooks/pre-commit", ""),
            ("app/.git/config", ""),
        ])
        .unwrap();
        assert_eq!(names(&package), ["a.c"]);
        let left_out = ["..", "", "x/..", "C:", "con.c", "app/.git"];
        assert_eq!(package.left_out, left_out);
    }

    #[test]
    fn takes_away_a_folder_around_everything() {
        let package = open(&[
            ("app-main/", ""),
            ("app-main/src/a.c", ""),
            ("app-main/b.h", ""),
        ]);
        assert_eq!(names(&package.unwrap()), ["src/a.c", "b.h"]);
        let package = open(&[("app/a.c", ""), ("b.c", "")]);
        assert_eq!(names(&package.unwrap()), ["app/a.c", "b.c"]);
        assert!(open(&[("A.c", ""), ("a.c", "")]).is_err());
        assert!(open(&[("__MACOSX/a.c", "")]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn scripts_can_still_start() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("a");
        fs::create_dir(&root).unwrap();
        for (name, mode) in [("run.sh", 0o755), ("a.c", 0o644)] {
            fs::write(root.join(name), "").unwrap();
            fs::set_permissions(root.join(name), fs::Permissions::from_mode(mode)).unwrap();
        }
        let target = folder.path().join("a.zip");
        pack(&root, &target).unwrap();
        let place = folder.path().join("b");
        Package::open(&target).unwrap().unpack(&place).unwrap();
        let runs = |name: &str| can_start(&fs::metadata(place.join(name)).unwrap());
        assert!(runs("run.sh") && !runs("a.c"));
    }
}
