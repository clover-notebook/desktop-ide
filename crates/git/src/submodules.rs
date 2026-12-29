//! Repositories inside of this one. A commit only notes which commit of them it wants.

use clover_words::t;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::program::{Problem, Repository};
use crate::status::Status;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Its folder is empty so far.
    Missing,
    /// At the commit that is noted.
    AsNoted,
    /// At another commit, because someone worked in it or the branch changed.
    Elsewhere,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submodule {
    /// As Git writes it, from the root.
    pub name: String,
    pub folder: PathBuf,
    pub state: State,
    /// Files in it changed that are in no commit of its own.
    pub has_changes: bool,
}

impl Repository {
    pub fn submodules(&self, status: &Status) -> Result<Vec<Submodule>, Problem> {
        // Most repositories have none, and the list of all files can be long.
        if !self.root.join(".gitmodules").is_file() {
            return Ok(Vec::new());
        }
        let files = self.run(&["ls-files", "--stage", "-z"])?;
        let files = String::from_utf8_lossy(&files).into_owned();
        let names = files.split('\0').filter_map(|file| {
            let (about, name) = file.split_once('\t')?;
            about.starts_with("160000 ").then_some(name)
        });
        let mut found: Vec<Submodule> = Vec::new();
        for name in names {
            // A conflict has each side of it.
            if found.last().is_some_and(|last| last.name == name) {
                continue;
            }
            let folder = self.root.join(name);
            let change = status.changes.iter().find(|change| change.name == name);
            let inside = change.and_then(|change| change.submodule);
            let state = if !folder.join(".git").exists() {
                State::Missing
            } else if inside.is_some_and(|inside| inside.has_moved) {
                State::Elsewhere
            } else {
                State::AsNoted
            };
            found.push(Submodule {
                name: name.to_owned(),
                folder,
                state,
                has_changes: inside.is_some_and(|inside| inside.has_changes),
            });
        }
        Ok(found)
    }

    /// Downloads what is missing and brings each to the commit that is noted. Work that
    /// would be lost by that is a reason to refuse.
    pub fn bring_submodules(&self, names: &[&str], stop: &AtomicBool) -> Result<(), Problem> {
        for name in names {
            self.keep_commits_of(name)?;
        }
        let how = [
            "submodule",
            "update",
            "-q",
            "--init",
            "--recursive",
            "--checkout",
            "--",
        ];
        self.run_until(&[&how[..], names].concat(), stop)
            .map(|_| ())
    }

    /// Refuses if the place of a submodule is known to nobody else.
    fn keep_commits_of(&self, name: &str) -> Result<(), Problem> {
        let folder = self.root.join(name);
        if !folder.join(".git").exists() {
            return Ok(());
        }
        let known = ["--branches", "--tags", "--remotes"];
        let lost = [&["rev-list", "-n", "1", "HEAD", "--not"][..], &known].concat();
        let lost = self.at(&folder).run(&lost);
        // One without any commit has none to lose.
        if lost.is_ok_and(|commit| !commit.is_empty()) {
            return Err(Problem::Refused(t!(
                "“{name}” has commits that are on no branch. Open its folder and make a branch first, so that they aren't lost.",
                name
            )));
        }
        Ok(())
    }

    /// Refuses if deleting this folder would lose work. The submodules of a second folder
    /// are kept with it, so all of their commits have to be on a server.
    pub(crate) fn has_nothing_to_lose(&self) -> Result<(), Problem> {
        let refused = |name: &str| {
            Problem::Refused(t!(
                "“{name}” has changes or commits that are on no server",
                name
            ))
        };
        let status = self.status()?;
        if let Some(change) = status.changes.first() {
            return Err(refused(&change.name));
        }
        for submodule in self.submodules(&status)? {
            if submodule.state == State::Missing {
                continue;
            }
            let there = self.at(&submodule.folder);
            let commits = ["rev-list", "-n", "1", "HEAD", "--branches", "--tags"];
            let only_here = there.run(&[&commits[..], &["--not", "--remotes"]].concat())?;
            let is_put_aside = there
                .run(&["rev-parse", "-q", "--verify", "refs/stash"])
                .is_ok();
            if !only_here.is_empty() || is_put_aside {
                return Err(refused(&submodule.name));
            }
            there.has_nothing_to_lose()?;
        }
        Ok(())
    }

    /// What is different from the noted commit: the names of the commits, `>` for those
    /// that came and `<` for those that are missing.
    pub fn submodule_news(&self, name: &str) -> Result<Vec<String>, Problem> {
        let how = ["diff", "--submodule=log", "HEAD", "--", name];
        let text = self.text(&how)?;
        let lines = text.lines().map(str::trim_start);
        let news = lines.filter(|line| line.starts_with(['>', '<']));
        Ok(news.map(str::to_owned).collect())
    }

    /// Puts another repository into a folder of this one. The next commit notes it.
    pub fn add_submodule(
        &self,
        address: &str,
        name: &str,
        stop: &AtomicBool,
    ) -> Result<(), Problem> {
        self.run_until(&["submodule", "add", "-q", "--", address, name], stop)
            .map(|_| ())
    }

    /// The same Git in another folder.
    pub(crate) fn at(&self, folder: &Path) -> Self {
        let mut there = self.clone();
        folder.clone_into(&mut there.root);
        there
    }
}
