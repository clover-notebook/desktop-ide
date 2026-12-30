//! Whether the server has something that this computer lacks, without getting it.

use std::sync::atomic::AtomicBool;

use crate::program::{Problem, Repository};
use crate::status::Status;

impl Repository {
    /// The newest commit of this branch on its server, if it isn't here yet. Nobody asked
    /// for this, so it changes nothing and never asks for a password.
    pub fn newer_on_server(
        &self,
        status: &Status,
        stop: &AtomicBool,
    ) -> Result<Option<String>, Problem> {
        let Some(branch) = status.branch.as_ref().filter(|_| status.upstream.is_some()) else {
            return Ok(None);
        };
        let setting = |name: &str| self.text(&["config", &format!("branch.{branch}.{name}")]);
        let (server, there) = (setting("remote")?, setting("merge")?);
        // A branch can also follow another one here.
        if server == "." || !is_silent(&self.address(&server).unwrap_or_default()) {
            return Ok(None);
        }
        let answer = self.run_silently(&["ls-remote", "--", &server, &there], stop)?;
        let answer = String::from_utf8_lossy(&answer);
        let mut lines = answer.lines().filter_map(|line| line.split_once('\t'));
        let newest = lines.find(|(_, name)| *name == there);
        Ok(newest
            .map(|(commit, _)| commit.to_owned())
            .filter(|commit| !self.has_commit(commit)))
    }

    pub fn has_commit(&self, commit: &str) -> bool {
        let what = format!("{commit}^{{commit}}");
        // Git would download it into a repository that only has a part of everything.
        let variables = [("GIT_NO_LAZY_FETCH", "1".as_ref())];
        self.run_as(&["cat-file", "-e", &what], &[], &variables)
            .is_ok()
    }
}

/// SSH can ask for the password of a key in a window, or for a touch of one. Such a
/// server is only asked when a person wants something from it.
fn is_silent(address: &str) -> bool {
    match address.split_once("://") {
        Some((kind, _)) => matches!(kind, "https" | "http" | "file"),
        // `git@example.com:name` is SSH too, and everything else a folder.
        None => {
            let start = address.split(['/', '\\']).next().unwrap_or_default();
            let is_drive = start.len() == 2 && start.ends_with(':');
            !address.is_empty() && (is_drive || !start.contains(':'))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_servers_alone_that_could_ask_something() {
        for address in ["https://github.com/a/b", "/srv/a:b", r"C:\code\a", "../b"] {
            assert!(is_silent(address), "{address}");
        }
        for address in [
            "git@github.com:a/b.git",
            "ssh://git@example.com/a",
            "host:b",
            "",
        ] {
            assert!(!is_silent(address), "{address}");
        }
    }
}
