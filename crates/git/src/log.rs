//! Earlier commits, and who wrote a line.

use clover_words::t;
use std::sync::atomic::AtomicBool;

use crate::program::{Problem, Repository};
use crate::status::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    /// In seconds since 1970.
    pub when: i64,
    /// What points here.
    pub names: Vec<Name>,
    pub subject: String,
}

impl Commit {
    pub fn short(&self) -> &str {
        self.id.get(..7).unwrap_or(&self.id)
    }
}

/// A branch or a tag that is at a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub words: String,
    pub kind: NameKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameKind {
    /// The branch where new commits go.
    Current,
    Branch,
    /// A branch of a server.
    Remote,
    Tag,
    /// A commit that is checked out without a branch.
    Here,
}

/// Which commits to list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// Of every branch and not only of the current one.
    pub every_branch: bool,
    /// Only those that changed this file.
    pub file: Option<String>,
    /// Only those with these words in the message, by this author, or with this id.
    pub words: String,
}

/// What someone wrote about a commit, and what it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Details {
    pub message: String,
    pub email: String,
    pub files: Vec<Touched>,
}

/// A file that a commit changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Touched {
    pub name: String,
    pub before: Option<String>,
    pub kind: Kind,
}

const FORM: &str = "--format=%H%x1f%P%x1f%an%x1f%ct%x1f%D%x1f%s%x1e";

impl Repository {
    /// The newest commits first. Each comes before its parents.
    pub fn commits(
        &self,
        wanted: &Wanted,
        skip: usize,
        most: usize,
    ) -> Result<Vec<Commit>, Problem> {
        let words = wanted.words.trim();
        if words.is_empty() {
            return self.list_commits(wanted, &[], skip, most);
        }
        // Git would only list commits that fit both, so it looks twice.
        let end = skip + most;
        let mut found = Vec::new();
        for place in ["--grep", "--author"] {
            let place = format!("{place}={words}");
            let how = ["--fixed-strings", "--regexp-ignore-case", &place];
            found.extend(self.list_commits(wanted, &how, 0, end)?);
        }
        let is_id = words.len() >= 4 && words.bytes().all(|byte| byte.is_ascii_hexdigit());
        if is_id && let Ok(commit) = self.one_commit(words) {
            found.push(commit);
        }
        found.sort_by(|one, other| (other.when, &other.id).cmp(&(one.when, &one.id)));
        found.dedup_by(|one, other| one.id == other.id);
        Ok(found.into_iter().skip(skip).take(most).collect())
    }

    pub fn one_commit(&self, id: &str) -> Result<Commit, Problem> {
        let id = self.find_commit(id)?;
        let found = self.list_commits(&Wanted::default(), &["--no-walk", &id], 0, 1)?;
        let missing = || Problem::Refused(t("there is no such commit").into());
        found.into_iter().next().ok_or_else(missing)
    }

    /// Where every branch and tag is. The same words mean the same commits.
    pub fn places(&self) -> Result<String, Problem> {
        let names = self.text(&["for-each-ref", "--format=%(objectname)%(refname)"])?;
        let head = self.text(&["rev-parse", "--symbolic-full-name", "HEAD"])?;
        let commit = self.text(&["rev-parse", "HEAD"])?;
        Ok(format!("{head}\n{commit}\n{names}"))
    }

    /// The commit that the files here are based on. A new repository has none.
    pub fn last_commit(&self) -> Option<String> {
        self.find_commit("HEAD").ok()
    }

    fn find_commit(&self, name: &str) -> Result<String, Problem> {
        self.text(&["rev-parse", "--verify", "-q", &format!("{name}^{{commit}}")])
    }

    fn list_commits(
        &self,
        wanted: &Wanted,
        how: &[&str],
        skip: usize,
        most: usize,
    ) -> Result<Vec<Commit>, Problem> {
        let (skip, most) = (format!("--skip={skip}"), format!("--max-count={most}"));
        let mut arguments = vec![
            "--literal-pathspecs",
            "log",
            "--topo-order",
            "--decorate=full",
            FORM,
            &skip,
            &most,
        ];
        arguments.extend(how);
        if wanted.every_branch {
            arguments.extend(["--branches", "--remotes", "--tags", "HEAD"]);
        }
        if let Some(file) = &wanted.file {
            arguments.extend(["--follow", "--", file]);
        } else {
            arguments.push("--");
        }
        let text = self.text(&arguments)?;
        Ok(text.split('\u{1e}').filter_map(read_commit).collect())
    }

    pub fn message_of(&self, commit: &str) -> Result<String, Problem> {
        self.text(&["log", "-1", "--format=%B", commit])
    }

    pub fn details(&self, commit: &str) -> Result<Details, Problem> {
        let text = self.text(&["log", "-1", "--format=%ae%x1f%B", commit])?;
        let (email, message) = text.split_once('\u{1f}').unwrap_or_default();
        Ok(Details {
            message: message.trim().to_owned(),
            email: email.to_owned(),
            files: self.touched(commit)?,
        })
    }

    /// The files that a commit changed, compared with the one before. For a merge,
    /// these are the changes that it brought into the first branch.
    pub fn touched(&self, commit: &str) -> Result<Vec<Touched>, Problem> {
        let mut arguments = vec![
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-z",
            "-M",
        ];
        let parent = self.find_commit(&format!("{commit}^1"));
        match &parent {
            Ok(parent) => arguments.push(parent),
            Err(_) => arguments.push("--root"),
        }
        arguments.push(commit);
        let answer = self.run(&arguments)?;
        Ok(read_touched(&String::from_utf8_lossy(&answer)))
    }

    /// Makes the change of a commit once more on this branch.
    pub fn take_over(&self, commit: &Commit) -> Result<(), Problem> {
        self.repeat("cherry-pick", commit)
    }

    /// Makes a commit that undoes another one, which stays in the history.
    pub fn undo_commit(&self, commit: &Commit) -> Result<(), Problem> {
        self.repeat("revert", commit)
    }

    fn repeat(&self, command: &str, commit: &Commit) -> Result<(), Problem> {
        let mut arguments = vec![command];
        if command == "revert" {
            arguments.push("--no-edit");
        }
        // For a merge, the change is what it brought into the first branch.
        if commit.parents.len() > 1 {
            arguments.extend(["-m", "1"]);
        }
        arguments.push(&commit.id);
        let is_free = self.status()?.doing.is_none();
        let result = self.run(&arguments).map(|_| ());
        match result {
            // Git stops in the middle when nothing is left to do.
            Err(problem) if is_free && problem.changes_nothing() => {
                self.run(&[command, "--abort"])?;
                let words = t("the files are like that already");
                Err(Problem::Refused(words.into()))
            }
            result => result,
        }
    }

    /// Takes the last commit away. Its changes stay, chosen for the next one.
    /// `commit` has to be the last one still.
    pub fn take_back(&self, commit: &str) -> Result<(), Problem> {
        if self.find_commit("HEAD")? != commit {
            let words = t("there is a newer commit");
            return Err(Problem::Refused(words.into()));
        }
        self.run(&["reset", "-q", "--soft", "HEAD~1"]).map(|_| ())
    }

    pub fn new_tag(&self, name: &str, commit: &str) -> Result<(), Problem> {
        self.check_name(name)?;
        self.run(&["tag", "--no-sign", "--", name, commit])
            .map(|_| ())
    }

    pub fn delete_tag(&self, name: &str) -> Result<(), Problem> {
        self.run(&["tag", "-d", "--", name]).map(|_| ())
    }

    /// Sends a tag to the server.
    pub fn push_tag(&self, name: &str, stop: &AtomicBool) -> Result<(), Problem> {
        let remote = self.main_remote()?;
        let tag = format!("refs/tags/{name}");
        self.run_until(&["push", "-q", &remote, &tag], stop)
            .map(|_| ())
    }
}

fn read_commit(text: &str) -> Option<Commit> {
    let mut parts = text.trim_start_matches('\n').split('\u{1f}');
    let id = parts.next().filter(|id| !id.is_empty())?.to_owned();
    let parents = parts.next()?.split_whitespace().map(str::to_owned);
    Some(Commit {
        id,
        parents: parents.collect(),
        author: parts.next()?.to_owned(),
        when: parts.next()?.parse().unwrap_or(0),
        names: parts.next()?.split(", ").filter_map(read_name).collect(),
        subject: parts.next()?.to_owned(),
    })
}

fn read_name(text: &str) -> Option<Name> {
    let name = |words: &str, kind| {
        Some(Name {
            words: words.to_owned(),
            kind,
        })
    };
    if text == "HEAD" {
        return name("here", NameKind::Here);
    }
    if let Some(branch) = text.strip_prefix("HEAD -> refs/heads/") {
        return name(branch, NameKind::Current);
    }
    if let Some(tag) = text.strip_prefix("tag: refs/tags/") {
        return name(tag, NameKind::Tag);
    }
    if let Some(branch) = text.strip_prefix("refs/heads/") {
        return name(branch, NameKind::Branch);
    }
    // `origin/HEAD` is only another name for a branch.
    let branch = text.strip_prefix("refs/remotes/")?;
    (!branch.ends_with("/HEAD")).then(|| name(branch, NameKind::Remote))?
}

fn read_touched(text: &str) -> Vec<Touched> {
    let mut words = text.split('\0');
    let mut touched = Vec::new();
    while let Some(letter) = words.next().filter(|letter| !letter.is_empty()) {
        let kind = match letter.as_bytes()[0] {
            b'A' => Kind::Added,
            b'D' => Kind::Deleted,
            b'R' | b'C' => Kind::Renamed,
            _ => Kind::Changed,
        };
        let before = if kind == Kind::Renamed {
            words.next().map(str::to_owned)
        } else {
            None
        };
        let Some(name) = words.next() else { break };
        touched.push(Touched {
            name: name.to_owned(),
            before,
            kind,
        });
    }
    touched
}
