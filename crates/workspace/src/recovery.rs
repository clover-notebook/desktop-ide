//! Text that was not saved yet, kept beside the project so that a crash of the
//! app or the computer can't lose it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::history::{fingerprint, stable_name};

pub struct Recovery {
    folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsaved {
    /// Where the file is, or would be, on the disk.
    pub path: PathBuf,
    pub text: String,
    pub when: SystemTime,
    /// What the file was when someone began to change it. Records of older versions of
    /// the app don't say.
    #[serde(default)]
    base: Option<String>,
}

/// Stands for a text of a file, to see later whether the file still has it.
pub fn base_of(text: &str) -> String {
    fingerprint(text.as_bytes())
}

impl Unsaved {
    /// The version that this text began with, if the file has another one now, which
    /// nobody has seen beside this text.
    pub fn other_base(&self, now: &str) -> Option<String> {
        self.base.clone().filter(|base| *base != base_of(now))
    }
}

impl Recovery {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn record_of(&self, file: &Path) -> PathBuf {
        self.folder.join(format!("{}.json", stable_name(file)))
    }

    /// `base` stands for the text of the file that the changes began with.
    pub fn keep(&self, file: &Path, text: &str, base: String) -> io::Result<()> {
        let record = Unsaved {
            path: file.to_owned(),
            text: text.to_owned(),
            when: SystemTime::now(),
            base: Some(base),
        };
        crate::save::write(&self.record_of(file), &serde_json::to_vec(&record)?).map(drop)
    }

    /// The text is saved, or the user threw it away.
    pub fn forget(&self, file: &Path) -> io::Result<()> {
        match fs::remove_file(self.record_of(file)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// The unsaved text of one file, unless the disk has the same by now.
    pub fn find(&self, file: &Path) -> Option<Unsaved> {
        read(&self.record_of(file)).filter(|unsaved| unsaved.path == file)
    }

    /// Everything that was not saved when the app stopped. A damaged record is
    /// left on the disk and doesn't hide the others.
    pub fn all(&self) -> Vec<Unsaved> {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let mut found: Vec<_> = entries
            .filter_map(|entry| read(&entry.ok()?.path()))
            .collect();
        found.sort_by(|a, b| a.path.cmp(&b.path));
        found
    }
}

fn read(record: &Path) -> Option<Unsaved> {
    let unsaved: Unsaved = serde_json::from_slice(&fs::read(record).ok()?).ok()?;
    let on_disk = fs::read(&unsaved.path)
        .ok()
        .and_then(|bytes| crate::text::decode(&bytes));
    let differs = on_disk.is_none_or(|text| text.source != unsaved.text);
    differs.then_some(unsaved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_was_not_saved() {
        let folder = tempfile::tempdir().unwrap();
        let recovery = Recovery::new(folder.path().join("recovery"));
        let (a, b) = (folder.path().join("a.c"), folder.path().join("b.c"));
        fs::write(&a, "old\r\n").unwrap();
        recovery.keep(&a, "new\n", base_of("old\n")).unwrap();
        recovery.keep(&b, "never saved", base_of("")).unwrap();
        fs::write(folder.path().join("recovery/broken.json"), "{").unwrap();
        let texts: Vec<_> = recovery
            .all()
            .into_iter()
            .map(|unsaved| unsaved.text)
            .collect();
        assert_eq!(texts, ["new\n", "never saved"]);

        fs::write(&a, "new\r\n").unwrap();
        assert_eq!(
            recovery.find(&a),
            None,
            "the same text with other line endings"
        );
        recovery.forget(&b).unwrap();
        recovery.forget(&b).unwrap();
        assert!(recovery.all().is_empty());
    }

    #[test]
    fn knows_whether_the_file_changed_meanwhile() {
        let folder = tempfile::tempdir().unwrap();
        let recovery = Recovery::new(folder.path().join("recovery"));
        let file = folder.path().join("a.c");
        fs::write(&file, "old\n").unwrap();
        recovery.keep(&file, "mine\n", base_of("old\n")).unwrap();
        let unsaved = recovery.find(&file).unwrap();
        assert_eq!(unsaved.other_base("old\n"), None);
        assert_eq!(unsaved.other_base("theirs\n"), Some(base_of("old\n")));

        // Records from before this was noted still open, without a question.
        let record = recovery.record_of(&file);
        let mut before: serde_json::Value =
            serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
        before.as_object_mut().unwrap().remove("base").unwrap();
        fs::write(&record, before.to_string()).unwrap();
        let unsaved = recovery.find(&file).unwrap();
        assert_eq!(unsaved.text, "mine\n");
        assert_eq!(unsaved.other_base("theirs\n"), None);
    }
}
