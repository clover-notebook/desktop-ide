//! What pull requests need from the repository on this computer.

use std::sync::atomic::AtomicBool;

use crate::branches::Branch;
use crate::program::{Problem, Repository};

/// The message of a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub text: String,
}

impl Repository {
    /// The commits that this branch has and `base` doesn't, the newest first.
    pub fn messages_since(&self, base: &str) -> Result<Vec<Message>, Problem> {
        let range = format!("{base}..HEAD");
        let text = self.text(&["log", "--format=%s%x00%b%x01", &range, "--"])?;
        let messages = text.split('\u{1}').filter_map(|message| {
            let (title, text) = message.split_once('\0')?;
            Some(Message {
                title: title.trim().to_owned(),
                text: text.trim().to_owned(),
            })
        });
        Ok(messages.collect())
    }

    /// Goes to the branch of a pull request in this repository, which can get more
    /// commits from here.
    pub fn visit_branch_of(
        &self,
        remote: &str,
        branch: &str,
        stop: &AtomicBool,
    ) -> Result<(), Problem> {
        let known = format!("+refs/heads/{branch}:refs/remotes/{remote}/{branch}");
        self.run_until(&["fetch", "-q", "--", remote, &known], stop)?;
        self.switch(&Branch {
            name: format!("{remote}/{branch}"),
            is_remote: true,
            is_current: false,
            when: 0,
        })?;
        self.catch_up(&format!("refs/remotes/{remote}/{branch}"))
    }

    /// Goes to a pull request from someone's copy of the repository. It gets a branch
    /// of its own, `pull-12`. `address` is the server or its name here.
    pub fn visit_pull(&self, address: &str, number: u64, stop: &AtomicBool) -> Result<(), Problem> {
        let there = format!("refs/pull/{number}/head");
        self.run_until(&["fetch", "-q", "--", address, &there], stop)?;
        let commit = self.text(&["rev-parse", "FETCH_HEAD"])?;
        let name = format!("pull-{number}");
        let known = format!("refs/heads/{name}");
        if self.run(&["show-ref", "--verify", "-q", &known]).is_err() {
            return self.new_branch_at(&name, &commit);
        }
        self.run(&["switch", "-q", &name])?;
        self.catch_up(&commit)
    }

    /// Takes over new commits if this branch has none of its own. Otherwise the
    /// person decides later how to join both, as for every other branch.
    fn catch_up(&self, commit: &str) -> Result<(), Problem> {
        if self
            .run(&["merge-base", "--is-ancestor", "HEAD", commit])
            .is_err()
        {
            return Ok(());
        }
        self.run(&["merge", "-q", "--ff-only", commit]).map(|_| ())
    }
}
