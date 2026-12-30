//! Local history: earlier versions of every file saved in the app, without Git.
//! Each version is a plain file, so there is no index that could break.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const KEPT_PER_FILE: usize = 60;
const KEPT_FOR: Duration = Duration::from_secs(90 * 24 * 60 * 60);
/// While someone types, automatic saving would fill the history with versions
/// a few letters apart. One for each minute is enough.
const APART: Duration = Duration::from_secs(60);

pub struct History {
    folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub when: SystemTime,
    path: PathBuf,
    /// Never dropped because of a version soon after it.
    kept: bool,
}

impl Version {
    pub fn read(&self) -> io::Result<Vec<u8>> {
        fs::read(&self.path)
    }
}

/// A file that isn't on the disk anymore, but has versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gone {
    pub file: PathBuf,
    /// The newest one.
    pub version: Version,
}

/// Larger files aren't kept when someone deletes them: the trash has them too.
const KEPT_SIZE: u64 = 4 * 1024 * 1024;
const KEPT_AT_ONCE: usize = 500;

impl History {
    /// `folder` belongs to the app and is not the user's project.
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn folder_of(&self, file: &Path) -> PathBuf {
        self.folder.join(stable_name(file))
    }

    /// Newest first.
    pub fn versions(&self, file: &Path) -> Vec<Version> {
        let Ok(entries) = fs::read_dir(self.folder_of(file)) else {
            return Vec::new();
        };
        let mut versions: Vec<_> = entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let name = path.file_name()?.to_str()?.strip_suffix(".version")?;
                let (milliseconds, kept) = match name.strip_suffix(".kept") {
                    Some(milliseconds) => (milliseconds, true),
                    None => (name, false),
                };
                let when = UNIX_EPOCH + Duration::from_millis(milliseconds.parse().ok()?);
                Some(Version { when, path, kept })
            })
            .collect();
        versions.sort_by_key(|version| std::cmp::Reverse(version.when));
        versions
    }

    pub fn record(&self, file: &Path, contents: &[u8]) -> io::Result<()> {
        self.record_at(file, contents, false, SystemTime::now())
    }

    /// Records a version that something else is about to replace. It stays, also
    /// when the next one comes within the same minute.
    pub fn keep(&self, file: &Path, contents: &[u8]) -> io::Result<()> {
        self.record_at(file, contents, true, SystemTime::now())
    }

    fn record_at(
        &self,
        file: &Path,
        contents: &[u8],
        keep: bool,
        now: SystemTime,
    ) -> io::Result<()> {
        let mut versions = self.versions(file);
        if let Some(last) = versions.first()
            && last.read().is_ok_and(|earlier| earlier == contents)
        {
            return if keep && !last.kept {
                fs::rename(&last.path, last.path.with_extension("kept.version"))
            } else {
                Ok(())
            };
        }
        let since = |version: &Version| now.duration_since(version.when).unwrap_or_default();
        if versions.len() >= 2 && !versions[0].kept && since(&versions[1]) < APART {
            fs::remove_file(versions.remove(0).path)?;
        }
        let folder = self.folder_of(file);
        fs::create_dir_all(&folder)?;
        // Says which file this folder is about, for people who look inside.
        fs::write(folder.join("file.txt"), file.to_string_lossy().as_bytes())?;
        let milliseconds = now
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let kept = if keep { ".kept" } else { "" };
        crate::save::write(
            &folder.join(format!("{milliseconds}{kept}.version")),
            contents,
        )?;
        for (index, version) in versions.iter().enumerate() {
            if index + 1 >= KEPT_PER_FILE || since(version) > KEPT_FOR {
                let _ = fs::remove_file(&version.path);
            }
        }
        Ok(())
    }

    /// Keeps a file, or those in a folder, as they are before someone deletes them.
    pub fn keep_before_deleting(&self, path: &Path) -> io::Result<()> {
        let files = match path.is_dir() {
            true => crate::files::all(path, KEPT_AT_ONCE),
            false => vec![path.to_owned()],
        };
        for file in files {
            if fs::metadata(&file)?.len() <= KEPT_SIZE {
                self.keep(&file, &fs::read(&file)?)?;
            }
        }
        Ok(())
    }

    /// The files of a project that were deleted, by the app or by anything else. The
    /// newest first.
    pub fn gone(&self, project: &Path) -> Vec<Gone> {
        let Ok(folders) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let mut gone: Vec<_> = folders
            .filter_map(|folder| {
                let name = fs::read_to_string(folder.ok()?.path().join("file.txt")).ok()?;
                let file = PathBuf::from(name);
                let is_gone = file.starts_with(project)
                    && file != project
                    && file.symlink_metadata().is_err();
                let version = is_gone.then(|| self.versions(&file))?.into_iter().next()?;
                Some(Gone { file, version })
            })
            .collect();
        gone.sort_by_key(|gone| std::cmp::Reverse(gone.version.when));
        gone
    }

    /// Writes a deleted file again. It never replaces one that is there.
    pub fn bring_back(gone: &Gone) -> io::Result<()> {
        let contents = gone.version.read()?;
        if let Some(folder) = gone.file.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut file = fs::File::create_new(&gone.file)?;
        file.write_all(&contents)
    }

    /// Keeps the history of a file that got a new name.
    pub fn renamed(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (old, new) = (self.folder_of(from), self.folder_of(to));
        if !old.exists() || old == new {
            return Ok(());
        }
        fs::create_dir_all(&new)?;
        for version in self.versions(from) {
            if let Some(name) = version.path.file_name() {
                fs::rename(&version.path, new.join(name))?;
            }
        }
        fs::write(new.join("file.txt"), to.to_string_lossy().as_bytes())?;
        fs::remove_dir_all(old)
    }
}

/// A file name for a path that stays the same in every version of the app
/// (64-bit FNV-1a; the hash of the standard library can change).
pub(crate) fn stable_name(path: &Path) -> String {
    // On Windows, paths can have both kinds of slashes, and Git gives us such ones.
    let path: PathBuf = path.components().collect();
    fingerprint(path.as_os_str().as_encoded_bytes())
}

/// Tells contents apart, but isn't safe against someone who wants two to look the same.
pub(crate) fn fingerprint(contents: &[u8]) -> String {
    let start = 0xcbf2_9ce4_8422_2325_u64;
    let hash = contents.iter().fold(start, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_has_one_name() {
        let name = |path: &str| stable_name(Path::new(path));
        assert_eq!(name("/engine/src//main.c"), name("/engine/src/main.c"));
        assert_ne!(name("/engine/src/main.c"), name("/engine/main.c"));
        // A name from before this was so. Histories must not get lost.
        let before = if cfg!(windows) {
            "32199f231484a547"
        } else {
            "a9f5b5acc0b9b878"
        };
        assert_eq!(name("/engine/src/main.c"), before);
        #[cfg(windows)]
        assert_eq!(name(r"C:\engine\src\main.c"), name("C:/engine/src/main.c"));
    }

    fn seconds(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
    }

    fn texts(history: &History, file: &Path) -> Vec<String> {
        let read = |version: Version| String::from_utf8(version.read().unwrap()).unwrap();
        history.versions(file).into_iter().map(read).collect()
    }

    #[test]
    fn keeps_versions_a_minute_apart() {
        let folder = tempfile::tempdir().unwrap();
        let history = History::new(folder.path().to_owned());
        let file = Path::new("/project/main.c");
        // Someone types for three minutes, saved every ten seconds.
        for step in 0..18 {
            let text = format!("{step}");
            history
                .record_at(file, text.as_bytes(), false, seconds(step * 10))
                .unwrap();
        }
        assert_eq!(
            texts(&history, file),
            ["17", "15", "10", "5", "0"].map(String::from)
        );
        history
            .record_at(file, b"17", false, seconds(9999))
            .unwrap();
        assert_eq!(history.versions(file).len(), 5);
    }

    #[test]
    fn forgets_the_oldest() {
        let folder = tempfile::tempdir().unwrap();
        let history = History::new(folder.path().to_owned());
        let file = Path::new("/project/main.c");
        for step in 0..70 {
            history
                .record_at(
                    file,
                    format!("{step}").as_bytes(),
                    false,
                    seconds(step * 100),
                )
                .unwrap();
        }
        let kept = texts(&history, file);
        assert_eq!((kept.len(), kept[0].as_str()), (KEPT_PER_FILE, "69"));
        history
            .record_at(file, b"new", false, seconds(200 * 24 * 60 * 60))
            .unwrap();
        assert_eq!(texts(&history, file), ["new"]);
    }

    #[test]
    fn follows_a_renamed_file() {
        let folder = tempfile::tempdir().unwrap();
        let history = History::new(folder.path().to_owned());
        let (old, new) = (Path::new("/p/a.c"), Path::new("/p/b.c"));
        history.record_at(old, b"1", false, seconds(0)).unwrap();
        history.renamed(old, new).unwrap();
        assert!(history.versions(old).is_empty());
        assert_eq!(texts(&history, new), ["1"]);
    }

    #[test]
    fn keeps_what_is_about_to_be_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let history = History::new(folder.path().to_owned());
        let file = Path::new("/project/main.c");
        let record = |text: &str, keep, at| {
            history
                .record_at(file, text.as_bytes(), keep, seconds(at))
                .unwrap();
        };
        record("old", false, 0);
        record("mine", false, 10);
        // Someone goes back to "old", and types on right after.
        record("mine", true, 20);
        record("old", false, 21);
        record("old+", false, 25);
        assert_eq!(
            texts(&history, file),
            ["old+", "mine", "old"].map(String::from)
        );
    }

    #[test]
    fn brings_deleted_files_back() {
        let folder = tempfile::tempdir().unwrap();
        let history = History::new(folder.path().join("history"));
        let project = folder.path().join("projet été");
        let file = project.join("src/engine.c");
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(&file, "int speed = 7;\n").unwrap();
        fs::write(project.join("main.c"), "").unwrap();
        history.keep(&project.join("main.c"), b"").unwrap();
        assert_eq!(history.gone(&project), []);

        history.keep_before_deleting(&project.join("src")).unwrap();
        fs::remove_dir_all(project.join("src")).unwrap();
        let gone = history.gone(&project);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].file, file);
        assert_eq!(history.gone(&folder.path().join("another")), []);

        History::bring_back(&gone[0]).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "int speed = 7;\n");
        assert_eq!(history.gone(&project), []);
        // Whatever took its place stays as it is.
        fs::write(&file, "new").unwrap();
        History::bring_back(&gone[0]).unwrap_err();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
    }
}
