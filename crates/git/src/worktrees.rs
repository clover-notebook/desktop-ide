//! Several folders of one repository, each with a branch of its own.

use clover_words::t;
use std::path::{Path, PathBuf};

use crate::branches::Branch;
use crate::program::{Problem, Repository};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub folder: PathBuf,
    /// Nothing when a commit is checked out instead of a branch.
    pub branch: Option<String>,
    /// The first one, which has the repository itself.
    pub is_main: bool,
    /// The one that is open.
    pub is_here: bool,
    /// Someone deleted the folder without telling Git.
    pub is_gone: bool,
}

/// The branch that a new folder gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// Made for it, from the commit of the open folder.
    New(String),
    Known(Branch),
}

impl Wanted {
    /// The name of the branch on this computer.
    pub fn name(&self) -> &str {
        match self {
            Self::New(name) => name,
            Self::Known(branch) => branch.local_name(),
        }
    }
}

/// `engine-new-menu` for the branch `new/menu` of `engine`.
fn name_for(project: &str, branch: &str) -> String {
    let is_plain = |letter: char| letter.is_alphanumeric() || "-_.".contains(letter);
    let plain: String = branch
        .chars()
        .map(|letter| if is_plain(letter) { letter } else { '-' })
        .collect();
    format!("{project}-{}", plain.trim_matches(['-', '.']))
}

fn read(text: &str, here: &Path) -> Vec<Worktree> {
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    let read_one = |(index, part): (usize, &str)| {
        let mut lines = part.lines();
        let folder = Path::new(lines.next()?.strip_prefix("worktree ")?);
        // Git writes / on Windows too.
        let folder: PathBuf = folder.components().collect();
        let mut found = Worktree {
            is_main: index == 0,
            is_here: same(&folder, here),
            is_gone: !folder.exists(),
            folder,
            branch: None,
        };
        for line in lines {
            if line == "bare" {
                // It has no files.
                return None;
            }
            if let Some(branch) = line.strip_prefix("branch ") {
                let name = branch.strip_prefix("refs/heads/").unwrap_or(branch);
                found.branch = Some(name.to_owned());
            }
        }
        Some(found)
    };
    let parts = text.split("\n\n").enumerate();
    parts.filter_map(read_one).collect()
}

impl Repository {
    /// All folders of this repository, the main one first.
    pub fn worktrees(&self) -> Result<Vec<Worktree>, Problem> {
        let text = self.text(&["worktree", "list", "--porcelain"])?;
        Ok(read(&text.replace("\r\n", "\n"), &self.root))
    }

    /// Whether there can be more than one folder. This starts no program.
    pub fn may_have_worktrees(&self) -> bool {
        let data = self.root.join(".git");
        data.is_file() || data.join("worktrees").is_dir()
    }

    /// A new folder beside the main one, whose name nothing has yet.
    fn place_for(&self, branch: &str) -> Result<PathBuf, Problem> {
        let known = self.worktrees()?;
        let main = known.iter().find(|folder| folder.is_main);
        let main = main.map_or(&*self.root, |folder| &*folder.folder);
        let project = main.file_name().unwrap_or_default().to_string_lossy();
        let name = name_for(&project, branch);
        let beside = main.parent().unwrap_or(main);
        let mut places = (1..).map(|number| match number {
            1 => beside.join(&name),
            _ => beside.join(format!("{name}-{number}")),
        });
        // One that was deleted by hand is still known to Git.
        let is_free = |place: &PathBuf| {
            !place.exists() && !known.iter().any(|folder| folder.folder == *place)
        };
        places
            .find(is_free)
            .ok_or_else(|| Problem::Refused(t("There is no free name for the folder.").into()))
    }

    /// Makes a folder with this branch, beside the main one. The open folder stays as
    /// it is.
    pub fn add_worktree(&self, wanted: &Wanted) -> Result<PathBuf, Problem> {
        let name = wanted.name();
        let place = self.place_for(name)?;
        let folder = place.to_str().ok_or_else(|| {
            Problem::Refused(t("The name of the folder has letters that Git can't read.").into())
        })?;
        let add = ["worktree", "add", "-q"];
        let more: Vec<&str> = match wanted {
            Wanted::New(name) => {
                self.check_name(name)?;
                vec!["--no-track", "-b", name, folder]
            }
            Wanted::Known(branch) if branch.is_remote && !self.has_branch(name) => {
                vec!["--track", "-b", name, folder, &branch.name]
            }
            Wanted::Known(_) => vec![folder, name],
        };
        self.run(&[&add[..], &more].concat())?;
        Ok(place)
    }

    /// Deletes a folder. Its branch stays. Refused while it has changes that are in no
    /// commit.
    pub fn remove_worktree(&self, folder: &Path) -> Result<(), Problem> {
        let name = folder.to_string_lossy();
        match self.run(&["worktree", "remove", &*name]) {
            Err(problem) if problem.is_about_submodules() => {
                self.at(folder).has_nothing_to_lose()?;
                self.run(&["worktree", "remove", "--force", &*name])
                    .map(|_| ())
            }
            other => other.map(|_| ()),
        }
    }

    /// Forgets folders that aren't there anymore.
    pub fn forget_lost_worktrees(&self) -> Result<(), Problem> {
        self.run(&["worktree", "prune"]).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_folder_after_the_branch() {
        assert_eq!(name_for("engine", "new/menu"), "engine-new-menu");
        assert_eq!(name_for("engine", "été #2"), "engine-été--2");
    }

    #[test]
    fn reads_what_git_lists() {
        let text = "worktree /a/engine\nHEAD 12\nbranch refs/heads/main\n\nworktree /a/old one\nHEAD 34\ndetached\nprunable gone\n";
        let found = read(text, Path::new("/a/engine"));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].branch.as_deref(), Some("main"));
        assert!(found[0].is_main && !found[1].is_main);
        assert_eq!(found[1].folder, Path::new("/a/old one"));
        assert_eq!(found[1].branch, None);
        assert_eq!(read("worktree /a/x.git\nbare\n", Path::new("/a")), []);
    }
}
