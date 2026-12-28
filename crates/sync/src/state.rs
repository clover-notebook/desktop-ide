//! What this computer remembers between two syncs. Without it, nobody could tell a new
//! file here from one that was deleted elsewhere.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A file as it was after the last sync, by its names in Git.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub here: String,
    /// The same, except for a notebook that another app wrote in its own way.
    pub there: String,
}

/// A folder of this computer that others have too.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Synced {
    pub folder: PathBuf,
    /// Nothing before the first sync.
    pub id: String,
    pub name: String,
    /// GitHub's number of the repository that `files` is about.
    pub repository: u64,
    pub files: BTreeMap<String, Known>,
    /// Folders without files.
    pub folders: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub folders: Vec<Synced>,
    /// Settings and snippets go along too.
    pub has_settings: bool,
    /// These files as they were after the last sync, by their names.
    pub settings: BTreeMap<String, Value>,
}

impl State {
    pub fn is_on(&self) -> bool {
        self.has_settings || !self.folders.is_empty()
    }

    pub fn of(&self, folder: &Path) -> Option<&Synced> {
        self.folders.iter().find(|it| it.folder == folder)
    }

    /// Nothing is the answer for a file that isn't there. One that can't be read is a
    /// problem: starting again without it would bring deleted files back.
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = serde_json::to_string(self).map_err(io::Error::other)?;
        clover_workspace::save::write(path, text.as_bytes()).map(drop)
    }
}
