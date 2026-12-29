//! What is different from the last commit, and where the branch is.

use clover_words::t;
use std::path::PathBuf;

use crate::program::{Problem, Repository};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Added,
    Changed,
    Deleted,
    Renamed,
    /// Git doesn't know this file yet.
    New,
    Conflict,
}

impl Kind {
    pub fn letter(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Changed => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::New => "U",
            Self::Conflict => "!",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Added => t("Added"),
            Self::Changed => t("Changed"),
            Self::Deleted => t("Deleted"),
            Self::Renamed => t("Renamed"),
            Self::New => t("New, not in a commit yet"),
            Self::Conflict => t("Changed on both sides"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    /// As Git writes it, from the root.
    pub name: String,
    /// The name before, if it was renamed.
    pub before: Option<String>,
    /// What the next commit will have.
    pub chosen: Option<Kind>,
    /// What is only in the folder so far.
    pub open: Option<Kind>,
    /// It is another repository in a folder of this one.
    pub submodule: Option<Inside>,
}

/// What happened inside a submodule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inside {
    /// It is at another commit than the one that is noted.
    pub has_moved: bool,
    /// Its own files changed.
    pub has_changes: bool,
}

/// Git writes `N...` for a file, and `SCMU` or less for a submodule.
fn read_inside(word: &str) -> Option<Inside> {
    let letters = word.strip_prefix('S')?;
    Some(Inside {
        has_moved: letters.contains('C'),
        has_changes: letters.contains(['M', 'U']),
    })
}

impl Change {
    /// The one that says most about the file.
    pub fn kind(&self) -> Kind {
        match (self.chosen, self.open) {
            (Some(Kind::Added | Kind::Renamed), Some(Kind::Deleted)) => Kind::Deleted,
            (Some(kind @ (Kind::Added | Kind::Renamed)), _) => kind,
            (_, Some(kind)) | (Some(kind), None) => kind,
            (None, None) => Kind::Changed,
        }
    }

    pub fn is_conflict(&self) -> bool {
        self.open == Some(Kind::Conflict)
    }

    /// The name of the file in the last commit, if it was there.
    pub fn committed_name(&self) -> Option<&str> {
        match (self.kind(), &self.before) {
            (_, Some(before)) => Some(before),
            (Kind::New | Kind::Added, None) => None,
            _ => Some(&self.name),
        }
    }
}

/// Something with several steps that isn't finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Doing {
    pub fn words(self) -> &'static str {
        match self {
            Self::Merge => t("Merging"),
            Self::Rebase => t("Rebasing"),
            Self::CherryPick => t("Taking over a commit"),
            Self::Revert => t("Undoing a commit"),
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Nothing when a commit is checked out instead of a branch.
    pub branch: Option<String>,
    /// The last commit. Nothing in a new repository.
    pub commit: Option<String>,
    /// The branch on the server that this one belongs to.
    pub upstream: Option<String>,
    /// Commits that the server lacks, and commits of the server that are missing.
    pub ahead: usize,
    pub behind: usize,
    pub put_aside: usize,
    pub changes: Vec<Change>,
    pub doing: Option<Doing>,
}

impl Status {
    pub fn has_conflicts(&self) -> bool {
        self.changes.iter().any(Change::is_conflict)
    }

    pub fn has_chosen(&self) -> bool {
        self.changes.iter().any(|change| change.chosen.is_some())
    }

    /// Whether the server already has the last commit.
    pub fn is_sent(&self) -> bool {
        self.upstream.is_some() && self.ahead == 0 && self.commit.is_some()
    }

    /// The branch, or the start of the commit.
    pub fn place(&self) -> String {
        match (&self.branch, &self.commit) {
            (Some(branch), _) => branch.clone(),
            (None, Some(commit)) => commit.chars().take(7).collect(),
            (None, None) => String::new(),
        }
    }
}

impl Repository {
    pub fn status(&self) -> Result<Status, Problem> {
        let answer = self.run(&[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--show-stash",
            "--untracked-files=all",
            "--find-renames",
        ])?;
        let mut status = self.read_status(&String::from_utf8_lossy(&answer));
        status.doing = self.doing();
        Ok(status)
    }

    fn doing(&self) -> Option<Doing> {
        let has = |name: &str| self.data.join(name).exists();
        if has("rebase-merge") || has("rebase-apply") {
            Some(Doing::Rebase)
        } else if has("MERGE_HEAD") {
            Some(Doing::Merge)
        } else if has("CHERRY_PICK_HEAD") {
            Some(Doing::CherryPick)
        } else if has("REVERT_HEAD") {
            Some(Doing::Revert)
        } else {
            None
        }
    }

    fn read_status(&self, text: &str) -> Status {
        let mut status = Status::default();
        let mut entries = text.split('\0');
        while let Some(entry) = entries.next() {
            if let Some(head) = entry.strip_prefix("# ") {
                read_head(head, &mut status);
                continue;
            }
            let Some((form, rest)) = entry.split_once(' ') else {
                continue;
            };
            // The number of words before the name depends on the form.
            let (words, is_renamed) = match form {
                "1" => (7, false),
                "2" => (8, true),
                "u" => (9, false),
                "?" => (0, false),
                _ => continue,
            };
            let mut parts = rest.splitn(words + 1, ' ');
            let letters = if words > 0 { parts.next() } else { None };
            let inside = if words > 0 { parts.next() } else { None };
            let Some(name) = parts.last() else { continue };
            let before = if is_renamed {
                entries.next().map(str::to_owned)
            } else {
                None
            };
            let mut letters = letters.unwrap_or("??").chars();
            let (chosen, open) = (letters.next(), letters.next());
            let (chosen, open) = match form {
                "?" => (None, Some(Kind::New)),
                "u" => (None, Some(Kind::Conflict)),
                _ => (chosen.and_then(kind_of), open.and_then(kind_of)),
            };
            status.changes.push(Change {
                path: self.root.join(name),
                name: name.to_owned(),
                before,
                chosen,
                open,
                submodule: inside.and_then(read_inside),
            });
        }
        status.changes.sort_by(|a, b| a.name.cmp(&b.name));
        status
    }
}

fn read_head(head: &str, status: &mut Status) {
    let Some((name, value)) = head.split_once(' ') else {
        return;
    };
    let some = |missing: &str| (value != missing).then(|| value.to_owned());
    match name {
        "branch.oid" => status.commit = some("(initial)"),
        "branch.head" => status.branch = some("(detached)"),
        "branch.upstream" => status.upstream = Some(value.to_owned()),
        "branch.ab" => {
            let mut counts = value
                .split(' ')
                .map(|count| count[1..].parse().unwrap_or(0));
            status.ahead = counts.next().unwrap_or(0);
            status.behind = counts.next().unwrap_or(0);
        }
        "stash" => status.put_aside = value.parse().unwrap_or(0),
        _ => {}
    }
}

fn kind_of(letter: char) -> Option<Kind> {
    match letter {
        'A' => Some(Kind::Added),
        'M' | 'T' => Some(Kind::Changed),
        'D' => Some(Kind::Deleted),
        'R' | 'C' => Some(Kind::Renamed),
        _ => None,
    }
}
