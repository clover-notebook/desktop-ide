//! Earlier commits, and who wrote a line.

use crate::program::{Problem, Repository};
use crate::status::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    /// In seconds since 1970.
    pub when: i64,
    /// Branches and tags that are here.
    pub names: Vec<String>,
    pub subject: String,
}

impl Commit {
    pub fn short(&self) -> &str {
        self.id.get(..7).unwrap_or(&self.id)
    }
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
    /// The newest commits first, optionally only those that changed one file.
    pub fn commits(
        &self,
        skip: usize,
        most: usize,
        file: Option<&str>,
    ) -> Result<Vec<Commit>, Problem> {
        let (skip, most) = (format!("--skip={skip}"), format!("--max-count={most}"));
        let mut arguments = vec![
            "--literal-pathspecs",
            "log",
            "--topo-order",
            "--decorate=short",
            FORM,
            &skip,
            &most,
        ];
        if let Some(file) = file {
            arguments.extend(["--follow", "--", file]);
        }
        let text = self.text(&arguments)?;
        Ok(text.split('\u{1e}').filter_map(read_commit).collect())
    }

    /// Everything that someone wrote about a commit.
    pub fn message(&self, commit: &str) -> Result<String, Problem> {
        self.text(&["log", "-1", "--format=%B", commit])
    }

    /// The files that a commit changed, compared with the one before.
    pub fn touched(&self, commit: &str) -> Result<Vec<Touched>, Problem> {
        let answer = self.run(&[
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-z",
            "--root",
            "-M",
            "-m",
            "--first-parent",
            commit,
        ])?;
        Ok(read_touched(&String::from_utf8_lossy(&answer)))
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
        names: parts
            .next()?
            .split(", ")
            .filter(|name| !name.is_empty() && !name.ends_with("/HEAD"))
            .map(|name| name.trim_start_matches("HEAD -> ").to_owned())
            .collect(),
        subject: parts.next()?.to_owned(),
    })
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
