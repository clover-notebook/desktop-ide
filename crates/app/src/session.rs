//! What the app remembers from one start to the next, besides the settings.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use clover_debug::breakpoints::{Breakpoint, Function};
use clover_github::repositories::Account;
use serde::{Deserialize, Serialize};

use crate::bookmarks::Bookmark;
use crate::builder::Chosen;
use crate::pages::LastShown;
use crate::updates::Version;

const RECENT: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    pub is_cpp: bool,
    pub has_example: bool,
    pub has_tests: bool,
    pub has_git: bool,
    pub uses_cmake: bool,
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            is_cpp: false,
            has_example: true,
            has_tests: true,
            has_git: true,
            uses_cmake: false,
        }
    }
}

/// What can be open at the side of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The search had a panel here until version 0.2.
    #[default]
    #[serde(alias = "search")]
    Files,
    Git,
    GitHub,
    Outline,
    Todo,
    History,
    Debug,
    Tests,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// The folder that was open last.
    pub folder: Option<PathBuf>,
    pub recent_folders: Vec<PathBuf>,
    pub recent_files: Vec<PathBuf>,
    /// The open files of each folder. Files without a folder are under "".
    pub tabs: BTreeMap<PathBuf, OpenTabs>,
    /// Folders whose code the user decided to run.
    pub trusted: Vec<PathBuf>,
    /// Folders that came from somewhere else, such as a download. Nobody trusts these
    /// only because they are inside of a trusted folder.
    pub strangers: Vec<PathBuf>,
    /// The program that Run starts in each folder, by its name in the project
    /// file. Without one it is the open file.
    pub programs: BTreeMap<PathBuf, String>,
    /// What was chosen for the CMake project of each folder.
    pub cmake: BTreeMap<PathBuf, Chosen>,
    pub breakpoints: Vec<Breakpoint>,
    /// Functions that stop the program.
    pub stop_functions: Vec<Function>,
    pub bookmarks: Vec<Bookmark>,
    /// Expressions that the debugger shows at every stop.
    pub watches: Vec<String>,
    pub stops_at_exceptions: bool,
    /// How files that have a page open.
    pub shown: LastShown,
    /// The tour was taken or declined, so it isn't offered again.
    pub tour_offered: bool,
    /// When the app last asked for a new version, in seconds since 1970.
    pub looked_for_updates: u64,
    /// The newest version that it heard of.
    pub newest: Option<Version>,
    /// The address of its installer for this system.
    pub newest_file: Option<String>,
    /// Who is signed in to GitHub. The key is in the safe of the system.
    pub github: Option<Account>,
    /// How the person is called when they write with others.
    pub called: Option<String>,
    /// Folders on this computer, by the full name of their repository on GitHub.
    pub copies: BTreeMap<String, PathBuf>,
    /// Where the last repository was downloaded to, or a new project made.
    pub copies_folder: Option<PathBuf>,
    /// What people chose for their last new project.
    pub new_project: Habits,
    pub side: Side,
    pub is_side_closed: bool,
    pub sidebar_width: Option<f32>,
    pub panel_height: Option<f32>,
    /// How much of the width the preview beside a text gets, from 0 to 1.
    pub preview_share: Option<f32>,
    /// The width and the height of the window of the terminals.
    pub terminal_window: Option<(f32, f32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenTabs {
    pub files: Vec<PathBuf>,
    pub active: Option<PathBuf>,
    /// Those in the second pane.
    pub beside: Vec<PathBuf>,
    /// Those of them that are in the first one too.
    pub twice: Vec<PathBuf>,
    /// What is in front in the pane where nobody works.
    pub other: Option<PathBuf>,
    /// Those that stay when others are closed.
    pub pinned: Vec<PathBuf>,
    /// Whether the code map is in front, if it is open.
    pub code_map: Option<bool>,
    pub is_map_beside: bool,
    /// Whether the machine code of a file was seen.
    pub shows_assembly: bool,
}

impl Session {
    /// A damaged file costs the list of recent files, never a start.
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        clover_workspace::save::write(path, &serde_json::to_vec_pretty(self)?).map(drop)
    }

    pub fn opened_folder(&mut self, folder: &Path) {
        remember(&mut self.recent_folders, folder);
        self.folder = Some(folder.to_owned());
    }

    pub fn opened_file(&mut self, file: &Path) {
        remember(&mut self.recent_files, file);
    }

    pub fn is_trusted(&self, file: &Path) -> bool {
        // With a `..`, it begins like a trusted folder but can lie anywhere.
        let goes_up = file.components().any(|part| part == Component::ParentDir);
        // The nearest folder with an answer counts.
        !goes_up && nearest(&self.trusted, file) > nearest(&self.strangers, file)
    }

    /// The folder that has to be trusted before the file may run: its project, or a
    /// folder inside of that which came from somewhere else.
    pub fn to_trust(&self, file: &Path, project: PathBuf) -> PathBuf {
        let around = self.strangers.iter().filter(|it| file.starts_with(it));
        let stranger = around.max_by_key(|it| it.components().count());
        match stranger {
            Some(stranger) if stranger.starts_with(&project) => stranger.clone(),
            _ => project,
        }
    }

    /// Someone else's code comes into this folder, whatever was there before.
    pub fn came_from_others(&mut self, folder: &Path) {
        self.trusted.retain(|known| !known.starts_with(folder));
        self.strangers.retain(|known| known != folder);
        self.strangers.push(folder.to_owned());
    }

    pub fn trust(&mut self, folder: &Path) {
        self.strangers.retain(|known| known != folder);
        if !self.is_trusted(folder) {
            self.trusted.push(folder.to_owned());
        }
    }
}

/// How deep the last of the folders is that the file is in.
fn nearest(folders: &[PathBuf], file: &Path) -> Option<usize> {
    let around = folders.iter().filter(|folder| file.starts_with(folder));
    around.map(|folder| folder.components().count()).max()
}

fn remember(list: &mut Vec<PathBuf>, path: &Path) {
    list.retain(|known| known != path);
    list.insert(0, path.to_owned());
    list.truncate(RECENT);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn survives_a_restart_and_damage() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("session.json");
        assert_eq!(Session::load(&path), Session::default());
        let mut session = Session::default();
        for i in 0..20 {
            session.opened_file(Path::new(&format!("/été/{i}.c")));
        }
        session.opened_file(Path::new("/été/15.c"));
        session.opened_folder(Path::new("/été"));
        session.save(&path).unwrap();
        let session = Session::load(&path);
        assert_eq!(session.recent_files.len(), RECENT);
        assert_eq!(session.recent_files[0], Path::new("/été/15.c"));
        assert_eq!(session.folder.as_deref(), Some(Path::new("/été")));
        // A file of an older version doesn't know everything.
        fs::write(&path, r#"{"folder": "/été"}"#).unwrap();
        let session = Session::load(&path);
        assert!(session.folder.is_some() && session.side == Side::Files && !session.is_side_closed);
        fs::write(&path, "{").unwrap();
        assert_eq!(Session::load(&path), Session::default());
    }

    #[test]
    fn trusts_what_is_inside_a_folder() {
        let mut session = Session::default();
        session.trust(Path::new("/a/project"));
        assert!(session.is_trusted(Path::new("/a/project/src/main.c")));
        assert!(!session.is_trusted(Path::new("/a/project-2/main.c")));
        assert!(!session.is_trusted(Path::new("/a")));
        assert!(!session.is_trusted(Path::new("/a/project/../other/main.c")));
    }

    #[test]
    fn asks_about_code_from_others_inside_of_a_trusted_folder() {
        let [all, new, inner, file] =
            ["/a", "/a/new", "/a/new/part", "/a/new/part/main.c"].map(Path::new);
        let mut session = Session::default();
        session.trust(all);
        assert!(session.is_trusted(file));
        session.came_from_others(new);
        assert!(!session.is_trusted(new) && !session.is_trusted(file));
        assert!(session.is_trusted(Path::new("/a/own.c")));
        // The question is about the new folder, also while the outer one is open.
        assert_eq!(session.to_trust(file, all.into()), new);
        assert_eq!(session.to_trust(file, inner.into()), inner);
        assert_eq!(session.to_trust(Path::new("/a/own.c"), all.into()), all);
        // Trusting the outer one again says nothing about the new one.
        session.trust(all);
        assert!(!session.is_trusted(file));
        session.trust(inner);
        assert!(session.is_trusted(file) && !session.is_trusted(new));
        session.trust(new);
        assert!(session.is_trusted(new));
        // Another download at the same place is new code.
        session.came_from_others(new);
        assert!(!session.is_trusted(new) && !session.is_trusted(file));
    }
}
