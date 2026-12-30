//! Which file a program means with a name that it writes into the terminal.

use std::cell::RefCell;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// Build tools start in these folders and name files from there.
const SIGNS: [&str; 4] = ["build.ninja", "Makefile", "makefile", "GNUmakefile"];
/// Such as `out/build/debug`.
const DEPTH: usize = 3;
/// In large projects, the rest is not worth the time.
const MOST_FOLDERS: usize = 400;
const FRESH: Duration = Duration::from_secs(5);

/// Finds files from the folder of a terminal.
#[derive(Default)]
pub struct Names {
    folder: PathBuf,
    /// The folders inside where something is built, and when they were looked for.
    builds: RefCell<Option<(Instant, Vec<PathBuf>)>>,
}

impl Names {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            builds: RefCell::default(),
        }
    }

    pub fn from_folder(&self, name: &str) -> Option<PathBuf> {
        Some(self.folder.join(name))
            .filter(|path| path.is_file())
            .map(|path| without_detours(&path))
    }

    /// A tool such as Ninja names files from the folder where it builds, as in
    /// `../src/main.c`. `None` if that could be several files.
    pub fn from_builds(&self, name: &str) -> Option<PathBuf> {
        if Path::new(name).is_absolute() || name.starts_with('/') {
            return None;
        }
        let mut builds = self.builds.borrow_mut();
        if builds.as_ref().is_none_or(|it| it.0.elapsed() > FRESH) {
            *builds = Some((Instant::now(), folders_of_builds(&self.folder)));
        }
        let (_, builds) = builds.as_ref()?;
        let mut found: Option<PathBuf> = None;
        for build in builds {
            let path = build.join(name);
            if !path.is_file() {
                continue;
            }
            let path = without_detours(&path);
            if found.as_ref().is_some_and(|other| *other != path) {
                return None;
            }
            found = Some(path);
        }
        found
    }
}

fn folders_of_builds(folder: &Path) -> Vec<PathBuf> {
    let mut builds = Vec::new();
    let mut level = vec![folder.to_owned()];
    let mut left = MOST_FOLDERS;
    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for folder in &level {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let is_hidden = entry.file_name().to_string_lossy().starts_with('.');
                if is_hidden || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    continue;
                }
                if left == 0 {
                    return builds;
                }
                left -= 1;
                let path = entry.path();
                if SIGNS.iter().any(|sign| path.join(sign).is_file()) {
                    builds.push(path.clone());
                }
                next.push(path);
            }
        }
        level = next;
    }
    builds
}

/// `/a/./b/../c` as `/a/c`, so that a file has the same name as everywhere else.
pub fn without_detours(path: &Path) -> PathBuf {
    let mut short = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(short.pop()),
            part => short.push(part),
        }
    }
    // Behind a link, the folder above can be another one.
    match short.is_file() {
        true => short,
        false => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[&str]) -> (tempfile::TempDir, Names) {
        let folder = tempfile::tempdir().unwrap();
        for file in files {
            let path = folder.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let names = Names::new(folder.path().to_owned());
        (folder, names)
    }

    #[test]
    fn finds_what_a_build_means() {
        let (folder, names) = project(&[
            "src/main.c",
            "out/build/debug/build.ninja",
            "out/build/release/build.ninja",
            "docs/notes.txt",
        ]);
        let main = Some(folder.path().join("src/main.c"));
        assert_eq!(names.from_folder("src/../src/main.c"), main);
        assert_eq!(names.from_folder("../../../src/main.c"), None);
        // From both builds, it is the same file.
        assert_eq!(names.from_builds("../../../src/main.c"), main);
        // Nothing is built there.
        assert_eq!(names.from_builds("notes.txt"), None);
    }

    #[test]
    fn never_guesses_between_two() {
        let (folder, names) = project(&[
            "one/Makefile",
            "one/main.c",
            "one/list.c",
            "two/Makefile",
            "two/main.c",
        ]);
        assert_eq!(names.from_builds("main.c"), None);
        let list = Some(folder.path().join("one/list.c"));
        assert_eq!(names.from_builds("list.c"), list);
    }
}
