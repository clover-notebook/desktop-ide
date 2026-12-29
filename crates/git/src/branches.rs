//! Branches, and what goes to and comes from a server.

use clover_words::t;
use std::sync::atomic::AtomicBool;

use crate::program::{Problem, Repository};
use crate::status::Status;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// `main`, or `origin/main` for one of a server.
    pub name: String,
    pub is_remote: bool,
    pub is_current: bool,
    /// When its last commit was made, in seconds since 1970.
    pub when: i64,
}

impl Branch {
    /// Its name on this computer, also for one of a server.
    pub fn local_name(&self) -> &str {
        match self.name.split_once('/') {
            Some((_, name)) if self.is_remote => name,
            _ => &self.name,
        }
    }
}

/// How to bring two lines of commits together that both went on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    /// Only if nothing has to be joined.
    Forward,
    Merge,
    Rebase,
}

impl Repository {
    /// The current one first, then those with the newest commits.
    pub fn branches(&self) -> Result<Vec<Branch>, Problem> {
        let text = self.text(&[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(HEAD)%00%(refname)%00%(committerdate:unix)%00%(symref)",
            "refs/heads",
            "refs/remotes",
        ])?;
        let mut branches: Vec<_> = text.lines().filter_map(read_branch).collect();
        branches.sort_by_key(|branch| (!branch.is_current, branch.is_remote));
        Ok(branches)
    }

    /// Goes to a branch. One of a server gets a branch of the same name here.
    pub fn switch(&self, branch: &Branch) -> Result<(), Problem> {
        if !branch.is_remote {
            return self.run(&["switch", "-q", &branch.name]).map(|_| ());
        }
        let local = branch.local_name();
        if self.has_branch(local) {
            return self.run(&["switch", "-q", local]).map(|_| ());
        }
        self.run(&["switch", "-q", "--track", "-c", local, &branch.name])
            .map(|_| ())
    }

    pub(crate) fn has_branch(&self, name: &str) -> bool {
        let known = format!("refs/heads/{name}");
        self.run(&["show-ref", "--verify", "-q", &known]).is_ok()
    }

    /// Makes a branch at this place and goes to it, with all open changes.
    pub fn new_branch(&self, name: &str) -> Result<(), Problem> {
        self.check_name(name)?;
        self.run(&["switch", "-q", "-c", name]).map(|_| ())
    }

    /// The same at another commit. Refused if open changes are in the way.
    pub fn new_branch_at(&self, name: &str, commit: &str) -> Result<(), Problem> {
        self.check_name(name)?;
        self.run(&["switch", "-q", "--no-track", "-c", name, commit])
            .map(|_| ())
    }

    /// Goes to an earlier commit without a branch, to look around.
    pub fn visit(&self, commit: &str) -> Result<(), Problem> {
        self.run(&["switch", "-q", "--detach", commit]).map(|_| ())
    }

    pub fn rename_branch(&self, from: &str, to: &str) -> Result<(), Problem> {
        self.check_name(to)?;
        self.run(&["branch", "-m", from, to]).map(|_| ())
    }

    /// Refused if the branch has commits that no other one has, unless `anyway`.
    pub fn delete_branch(&self, name: &str, anyway: bool) -> Result<(), Problem> {
        let how = if anyway { "-D" } else { "-d" };
        self.run(&["branch", "-q", how, "--", name]).map(|_| ())
    }

    pub fn merge(&self, branch: &str) -> Result<(), Problem> {
        self.run(&["merge", "-q", "--no-edit", branch]).map(|_| ())
    }

    pub(crate) fn check_name(&self, name: &str) -> Result<(), Problem> {
        let checked = self.run(&["check-ref-format", "--branch", name]);
        checked.map(|_| ()).map_err(|_| {
            Problem::Refused(t!(
                "“{name}” can't be a name. Leave out spaces and signs such as ~ ^ : ? * [ \\",
                name
            ))
        })
    }

    pub fn remotes(&self) -> Result<Vec<String>, Problem> {
        Ok(self.text(&["remote"])?.lines().map(str::to_owned).collect())
    }

    /// The address of a server, such as `https://github.com/ada/engine.git`.
    pub fn address(&self, remote: &str) -> Option<String> {
        self.text(&["remote", "get-url", remote]).ok()
    }

    pub fn add_remote(&self, address: &str) -> Result<(), Problem> {
        self.run(&["remote", "add", "--", "origin", address])
            .map(|_| ())
    }

    /// Looks at what is new on the servers, without changing any file here.
    pub fn fetch(&self, stop: &AtomicBool) -> Result<(), Problem> {
        self.run_until(&["fetch", "-q", "--all", "--prune"], stop)
            .map(|_| ())
    }

    /// Brings the commits of the server into this branch.
    pub fn pull(&self, join: Join, stop: &AtomicBool) -> Result<(), Problem> {
        let how: &[&str] = match join {
            Join::Forward => &["--ff-only"],
            Join::Merge => &["--no-rebase", "--no-edit"],
            // Open changes are set aside meanwhile and come back after.
            Join::Rebase => &["--rebase", "--autostash"],
        };
        self.run_until(&[&["pull", "-q"], how].concat(), stop)
            .map(|_| ())
    }

    /// Sends the commits of this branch. The first time, the branch is made there.
    pub fn push(&self, status: &Status, stop: &AtomicBool) -> Result<(), Problem> {
        if status.upstream.is_some() {
            return self.run_until(&["push", "-q"], stop).map(|_| ());
        }
        let Some(branch) = &status.branch else {
            return Err(Problem::Refused(
                t("This is a commit and not a branch. Make a branch first.").into(),
            ));
        };
        let remote = self.main_remote()?;
        self.run_until(&["push", "-q", "-u", &remote, branch], stop)
            .map(|_| ())
    }

    pub(crate) fn main_remote(&self) -> Result<String, Problem> {
        let remotes = self.remotes()?;
        let origin = remotes.iter().find(|remote| *remote == "origin");
        let remote = origin.or(remotes.first()).cloned();
        remote.ok_or_else(|| {
            Problem::Refused(t("This repository has no server to send to yet.").into())
        })
    }
}

fn read_branch(line: &str) -> Option<Branch> {
    let mut parts = line.split('\0');
    let (head, reference, when) = (parts.next()?, parts.next()?, parts.next()?);
    // `origin/HEAD` is only another name for a branch.
    if parts.next().is_some_and(|other| !other.is_empty()) {
        return None;
    }
    let local = reference.strip_prefix("refs/heads/");
    Some(Branch {
        name: local
            .or_else(|| reference.strip_prefix("refs/remotes/"))?
            .to_owned(),
        is_remote: local.is_none(),
        is_current: head == "*",
        when: when.parse().unwrap_or(0),
    })
}
