//! Puts one's own commits in order before anyone else gets them: another order, two in
//! one, a better message, one less.
//!
//! The new commits are thought out beside the branch, in Git's store alone. So nobody ends
//! up in the middle of it, with marks in the files: either all of it works, or nothing
//! changes. Only commits that no server has can be chosen, so nobody else notices.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use clover_words::t;

use crate::log::{Commit, Wanted};
use crate::program::{Problem, Repository};

/// More than anyone arranges by hand.
const MOST: usize = 100;

/// One commit of the new history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The commits that become this one, the oldest first.
    pub commits: Vec<String>,
    /// Another message than that of the first commit.
    pub message: Option<String>,
}

/// A new history that is ready but not used yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tidied {
    before: String,
    after: String,
    /// The files are the same as before.
    pub keeps_files: bool,
}

/// An index of its own, so that nothing of the person's choice for the next commit changes.
struct Index(PathBuf);

impl Index {
    fn new(data: &Path) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        Self(data.join(format!("clover-index-{}-{number}", std::process::id())))
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Repository {
    /// The commits of this branch that no server has, the newest first. It ends at a merge,
    /// which has no single place in another order.
    pub fn own_commits(&self) -> Result<Vec<Commit>, Problem> {
        let own = self.text(&[
            "rev-list",
            "--first-parent",
            "--topo-order",
            &format!("--max-count={MOST}"),
            "HEAD",
            "--not",
            "--remotes",
        ])?;
        let own: HashSet<&str> = own.lines().collect();
        let commits = self.commits(&Wanted::default(), 0, MOST)?;
        // Those that belong to a merge can stand between them in the list.
        let mut next = self.text(&["rev-parse", "HEAD"])?;
        let mut found = Vec::new();
        for commit in commits {
            if commit.id != next {
                continue;
            }
            if !own.contains(commit.id.as_str()) || commit.parents.len() > 1 {
                break;
            }
            next = commit.parents.first().cloned().unwrap_or_default();
            found.push(commit);
        }
        Ok(found)
    }

    /// Works out a new history. `own` are the commits that it replaces, the newest first, and
    /// `steps` the ones in their place, the oldest first.
    pub fn plan_tidy(&self, own: &[Commit], steps: &[Step]) -> Result<Tidied, Problem> {
        let refused = |words: &str| Err(Problem::Refused(words.into()));
        let (Some(newest), Some(oldest)) = (own.first(), own.last()) else {
            return refused(t("there is nothing to put in order"));
        };
        let index = Index::new(&self.data);
        let mut parent = oldest.parents.first().cloned();
        let mut tree = match &parent {
            Some(parent) => self.tree_of(parent)?,
            None => self.empty_tree()?,
        };
        for step in steps {
            let mut chosen = Vec::new();
            for id in &step.commits {
                let Some(commit) = own.iter().find(|commit| commit.id == *id) else {
                    return refused(t("the commits have changed meanwhile"));
                };
                chosen.push(commit);
            }
            let Some(first) = chosen.first() else {
                continue;
            };
            let before = tree.clone();
            for commit in &chosen {
                tree = self.with_change(&tree, commit, &index)?;
            }
            let was_empty = chosen.iter().all(|commit| self.changes_nothing(commit));
            // Another commit can have done all of it already.
            if tree == before && !was_empty {
                continue;
            }
            let is_same = chosen.len() == 1
                && step.message.is_none()
                && first.parents.first() == parent.as_ref();
            parent = Some(match is_same {
                true => first.id.clone(),
                false => self.write(first, step, &tree, parent.as_deref())?,
            });
        }
        let Some(after) = parent else {
            return refused(t("at least one commit has to stay"));
        };
        Ok(Tidied {
            keeps_files: tree == self.tree_of(&newest.id)?,
            before: newest.id.clone(),
            after,
        })
    }

    /// Puts the branch on its new history. Changes that aren't committed stay, and if one
    /// of them is in the way, nothing happens.
    pub fn use_tidied(&self, tidied: &Tidied) -> Result<(), Problem> {
        if self.text(&["rev-parse", "HEAD"])? != tidied.before {
            let words = t("there is a newer commit");
            return Err(Problem::Refused(words.into()));
        }
        // A file that was only saved again would look like a change that is in the way.
        let _ = self.run(&["update-index", "-q", "--refresh"]);
        // With the same files, also what is chosen for the next commit can stay.
        let how = if tidied.keeps_files {
            "--soft"
        } else {
            "--keep"
        };
        self.run(&["reset", "-q", how, &tidied.after]).map(|_| ())
    }

    fn tree_of(&self, commit: &str) -> Result<String, Problem> {
        self.text(&["rev-parse", "--verify", "-q", &format!("{commit}^{{tree}}")])
    }

    fn empty_tree(&self) -> Result<String, Problem> {
        let answer = self.run_with(&["mktree"], b"")?;
        Ok(String::from_utf8_lossy(&answer).trim().to_owned())
    }

    fn changes_nothing(&self, commit: &Commit) -> bool {
        self.touched(&commit.id).is_ok_and(|files| files.is_empty())
    }

    /// The files of `tree` with the change that a commit made.
    fn with_change(&self, tree: &str, commit: &Commit, index: &Index) -> Result<String, Problem> {
        let before = match commit.parents.first() {
            Some(parent) => self.tree_of(parent)?,
            None => self.empty_tree()?,
        };
        let after = self.tree_of(&commit.id)?;
        if before == tree || before == after {
            return Ok(if before == tree {
                after
            } else {
                tree.to_owned()
            });
        }
        let change = self.run(&[
            "diff-tree",
            "-p",
            "-r",
            "--binary",
            "--full-index",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            &before,
            &after,
        ])?;
        let place = [("GIT_INDEX_FILE", index.0.as_os_str())];
        self.run_as(&["read-tree", tree], b"", &place)?;
        let arguments = ["apply", "--cached", "--3way", "--whitespace=nowarn", "-"];
        if self.run_as(&arguments, &change, &place).is_err() {
            return Err(Problem::Refused(t!(
                "“{subject}” can't stand here. It changes lines that another commit writes first.",
                subject = commit.subject
            )));
        }
        let tree = self.run_as(&["write-tree"], b"", &place)?;
        Ok(String::from_utf8_lossy(&tree).trim().to_owned())
    }

    /// Makes a commit by the author of the first one, at its time.
    fn write(
        &self,
        first: &Commit,
        step: &Step,
        tree: &str,
        parent: Option<&str>,
    ) -> Result<String, Problem> {
        let facts = self.text(&["log", "-1", "--format=%an%x1f%ae%x1f%aI%x1f%B", &first.id])?;
        let mut facts = facts.splitn(4, '\u{1f}');
        let mut fact = || facts.next().unwrap_or_default().to_owned();
        let (name, email, date, message) = (fact(), fact(), fact(), fact());
        let mut arguments = vec!["commit-tree", tree];
        if let Some(parent) = parent {
            arguments.extend(["-p", parent]);
        }
        // This command doesn't look at the setting by itself.
        let signs = self.text(&["config", "--type=bool", "commit.gpgSign"]);
        if signs.is_ok_and(|signs| signs == "true") {
            arguments.push("-S");
        }
        let author = [
            ("GIT_AUTHOR_NAME", OsStr::new(&name)),
            ("GIT_AUTHOR_EMAIL", OsStr::new(&email)),
            ("GIT_AUTHOR_DATE", OsStr::new(&date)),
        ];
        let message = step.message.as_deref().unwrap_or(&message).trim();
        let message = format!("{message}\n");
        let id = self.run_as(&arguments, message.as_bytes(), &author)?;
        Ok(String::from_utf8_lossy(&id).trim().to_owned())
    }
}

impl Tidied {
    /// The way back to how it was.
    pub fn undone(&self) -> Self {
        Self {
            before: self.after.clone(),
            after: self.before.clone(),
            keeps_files: self.keeps_files,
        }
    }

    pub fn changes_something(&self) -> bool {
        self.before != self.after
    }
}
