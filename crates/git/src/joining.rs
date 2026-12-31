//! Gets the newest commits of the server into a folder with changes that aren't in a
//! commit yet, where Git itself refuses as soon as both are about the same file.

use std::collections::HashSet;
use std::fs;
use std::sync::atomic::AtomicBool;

use clover_words::t;

use crate::branches::Join;
use crate::program::{Problem, Repository};
use crate::status::{Change, Status};

/// What `pull` did with the changes that aren't in a commit.
#[derive(Debug, PartialEq, Eq)]
pub enum Pulled {
    Done,
    /// Nothing happened yet, because these changed here and there in the same place.
    Clashes(Vec<Change>),
}

/// How the commits that came last on this branch are called.
const THERE: &str = "@{upstream}";

impl Repository {
    /// Joins the commits that `fetch` brought with this branch. Changes that aren't in a
    /// commit stay, also in files that the new commits changed in other places.
    pub fn join_if_clear(
        &self,
        status: &Status,
        join: Join,
        stop: &AtomicBool,
    ) -> Result<Pulled, Problem> {
        let shared = self.changed_there_too(status)?;
        if shared.is_empty() {
            self.join(join, stop)?;
            return Ok(Pulled::Done);
        }
        let clashes: Vec<_> = shared
            .into_iter()
            .filter(|change| !self.fits(change))
            .collect();
        if clashes.is_empty() {
            self.join_with_changes(status, join, stop)?;
            return Ok(Pulled::Done);
        }
        Ok(Pulled::Clashes(clashes))
    }

    /// Does it in any case. Where both sides changed the same place, the file has a
    /// conflict afterwards, and the changes also stay put aside.
    pub fn join_with_changes(
        &self,
        status: &Status,
        join: Join,
        stop: &AtomicBool,
    ) -> Result<(), Problem> {
        // Git can't put a new file beside one that came with the commits, but it can join
        // two that it knows.
        let shared = self.changed_there_too(status)?;
        let new: Vec<_> = shared.iter().filter(|it| it.is_only_here()).collect();
        self.choose(&new)?;
        let count = self.aside()?.len();
        self.put_aside(t("Changes from before the pull"))?;
        if self.aside()?.len() == count {
            // There was nothing, and what waits there is from earlier.
            return self.join(join, stop);
        }
        if let Err(problem) = self.join(join, stop) {
            // With a conflict between commits, the changes wait until that is solved.
            if !problem.is_conflict() {
                self.bring_back(0)?;
            }
            return Err(problem);
        }
        self.bring_back(0)
    }

    /// Only with commits that are here already, so that nothing can fail halfway.
    pub fn join(&self, join: Join, stop: &AtomicBool) -> Result<(), Problem> {
        let how: &[&str] = match join {
            Join::Forward => &["merge", "-q", "--ff-only", THERE],
            Join::Merge => &["merge", "-q", "--no-edit", THERE],
            // Open changes are set aside meanwhile and come back after.
            Join::Rebase => &["rebase", "-q", "--autostash", THERE],
        };
        self.run_until(how, stop).map(|_| ())
    }

    /// The open changes of files that the new commits changed too.
    fn changed_there_too(&self, status: &Status) -> Result<Vec<Change>, Problem> {
        let range = format!("HEAD...{THERE}");
        let there = self.run(&["diff", "--name-only", "--no-renames", "-z", &range])?;
        let there = String::from_utf8_lossy(&there);
        let there: HashSet<_> = there.split('\0').filter(|name| !name.is_empty()).collect();
        let changes = status.changes.iter().filter(|it| it.submodule.is_none());
        let shared = changes.filter(|change| {
            let before = change.before.as_deref();
            there.contains(&change.name[..]) || before.is_some_and(|name| there.contains(name))
        });
        Ok(shared.cloned().collect())
    }

    /// Whether the change of a file and those of the new commits are in different places.
    fn fits(&self, change: &Change) -> bool {
        let there = self.file_at(THERE, &change.name);
        let Ok(here) = fs::read(&change.path) else {
            // Both deleted it.
            return !change.path.exists() && there.is_err();
        };
        let Ok(there) = there else {
            return false;
        };
        if here == there {
            return true;
        }
        let base = change.committed_name().filter(|name| *name == change.name);
        let Some(Ok(base)) = base.map(|name| self.file_at("HEAD", name)) else {
            return false;
        };
        let try_it = || {
            let folder = tempfile::tempdir()?;
            let files = [("here", &here), ("base", &base), ("there", &there)];
            let mut arguments = vec!["merge-file".into(), "-p".into(), "-q".into()];
            for (name, bytes) in files {
                let path = folder.path().join(name);
                fs::write(&path, bytes)?;
                arguments.push(path.into_os_string());
            }
            // Git answers with the number of conflicts.
            self.run(&arguments)
        };
        try_it().is_ok()
    }
}
