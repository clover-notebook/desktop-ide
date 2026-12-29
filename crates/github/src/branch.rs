//! One branch of a repository without a copy of it: which files its last commit has,
//! what is in them, and a new commit on top.

use std::collections::{BTreeMap, HashMap};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::web::{Key, Problem, Server};

/// Text goes to GitHub in lists of about this many bytes.
const BATCH: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Entry {
    pub path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    pub sha: String,
    #[serde(default)]
    pub size: u64,
}

impl Entry {
    /// An ordinary file, and not a link, a folder or another repository.
    pub fn is_file(&self) -> bool {
        self.kind == "blob" && matches!(self.mode.as_str(), "100644" | "100755")
    }

    pub fn is_folder(&self) -> bool {
        self.kind == "tree"
    }

    pub fn can_start(&self) -> bool {
        self.mode == "100755"
    }
}

/// The last commit of the main branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// GitHub's number for the repository, which stays when it gets another name.
    pub repository: u64,
    /// Such as `octocat/hello`.
    pub name: String,
    branch: String,
    pub commit: String,
    tree: String,
    pub entries: Vec<Entry>,
}

/// Without contents, the file is deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub contents: Option<Vec<u8>>,
    pub can_start: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Everybody could read it.
    Public(String),
    /// Another computer was faster. Nothing was saved.
    Moved,
    /// GitHub doesn't list all of its files.
    TooLarge,
    /// A file of this computer can't be read or written.
    Here(String),
    Other(Problem),
}

impl From<Problem> for Trouble {
    fn from(problem: Problem) -> Self {
        Self::Other(problem)
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Public(name) => write!(
                formatter,
                "{name} is public, so everybody could read your files. Make it private on GitHub and try again."
            ),
            Self::Moved => formatter.write_str("Another computer saved at the same moment."),
            Self::TooLarge => formatter.write_str("The repository has too many files."),
            Self::Here(why) => formatter.write_str(why),
            Self::Other(problem) => problem.fmt(formatter),
        }
    }
}

#[derive(Deserialize)]
struct Facts {
    id: u64,
    full_name: String,
    default_branch: String,
    private: bool,
}

#[derive(Deserialize)]
struct Object {
    sha: String,
}

impl Server {
    fn private_facts(&self, name: &str, key: &Key) -> Result<Facts, Trouble> {
        let facts: Facts = self.get(&format!("/repos/{name}"), Some(key))?;
        if facts.private {
            Ok(facts)
        } else {
            Err(Trouble::Public(facts.full_name))
        }
    }

    /// Reads the last commit of a private repository. An empty one gets a first commit
    /// with this README. If nothing changed since `known`, that is the answer.
    pub fn private_head(
        &self,
        name: &str,
        key: &Key,
        known: Option<&Head>,
        readme: &str,
    ) -> Result<Head, Trouble> {
        #[derive(Deserialize)]
        struct Reference {
            object: Object,
        }
        #[derive(Deserialize)]
        struct Commit {
            tree: Object,
        }
        #[derive(Deserialize)]
        struct Tree {
            tree: Vec<Entry>,
            #[serde(default)]
            truncated: bool,
        }
        #[derive(Deserialize)]
        struct Created {
            commit: Object,
        }
        let facts = self.private_facts(name, key)?;
        let at = format!("/repos/{}", facts.full_name);
        let reference = format!("{at}/git/ref/heads/{}", facts.default_branch);
        let commit = match self.get::<Reference>(&reference, Some(key)) {
            Ok(reference) => reference.object.sha,
            Err(problem) => {
                let branches: Vec<Value> =
                    self.get(&format!("{at}/branches?per_page=1"), Some(key))?;
                if !branches.is_empty() {
                    return Err(problem.into());
                }
                // GitHub's calls for Git refuse to work without a first commit.
                let body = json!({
                    "message": "Set up Clover Notebook sync",
                    "content": BASE64_STANDARD.encode(readme),
                });
                let path = format!("{at}/contents/README.md");
                self.put::<Created>(&path, key, &body)?.commit.sha
            }
        };
        if let Some(known) = known
            && known.repository == facts.id
            && known.commit == commit
        {
            return Ok(known.clone());
        }
        let tree = self.get::<Commit>(&format!("{at}/git/commits/{commit}"), Some(key))?;
        let tree = tree.tree.sha;
        let all: Tree = self.get(&format!("{at}/git/trees/{tree}?recursive=1"), Some(key))?;
        // The files that are missing in the list would look deleted.
        if all.truncated {
            return Err(Trouble::TooLarge);
        }
        Ok(Head {
            repository: facts.id,
            name: facts.full_name,
            branch: facts.default_branch,
            commit,
            tree,
            entries: all.tree,
        })
    }

    /// The contents with this hash. The caller has to check them.
    pub fn contents(&self, head: &Head, sha: &str, key: &Key) -> Result<Vec<u8>, Problem> {
        self.download(&format!("/repos/{}/git/blobs/{sha}", head.name), key)
    }

    /// Saves all changes as one commit after `head`, or nothing at all. `hash` names new
    /// contents as Git does.
    pub fn commit(
        &self,
        head: &Head,
        changes: Vec<Change>,
        message: &str,
        hash: impl Fn(&[u8]) -> String,
        key: &Key,
    ) -> Result<Head, Trouble> {
        // Its owner can publish or replace it at any time.
        let facts = self.private_facts(&head.name, key)?;
        if facts.id != head.repository {
            return Err(Problem::Missing.into());
        }
        let at = format!("/repos/{}/git", facts.full_name);
        let modes: HashMap<&str, &str> = head
            .entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.mode.as_str()))
            .collect();
        let mode_of = |change: &Change| {
            let was = modes.get(change.path.as_str()).copied();
            // Windows doesn't know which files can start, so a known answer stays.
            if change.can_start || was == Some("100755") {
                "100755"
            } else {
                "100644"
            }
        };
        let mut tree = head.tree.clone();
        for batch in batches(&changes) {
            let mut list = Vec::new();
            for change in batch {
                let mut item = json!({
                    "path": change.path,
                    "mode": mode_of(change),
                    "type": "blob",
                });
                match &change.contents {
                    None => item["sha"] = Value::Null,
                    // Text can travel in the list, which saves a question for each file.
                    Some(bytes) => match std::str::from_utf8(bytes) {
                        Ok(text) if !text.contains('\0') => item["content"] = text.into(),
                        _ => {
                            let body = json!({
                                "content": BASE64_STANDARD.encode(bytes),
                                "encoding": "base64",
                            });
                            let blob: Object = self.upload(&format!("{at}/blobs"), key, &body)?;
                            item["sha"] = blob.sha.into();
                        }
                    },
                }
                list.push(item);
            }
            let body = json!({ "base_tree": tree, "tree": list });
            tree = self
                .upload::<Object>(&format!("{at}/trees"), key, &body)?
                .sha;
        }
        let body = json!({ "message": message, "tree": tree, "parents": [head.commit] });
        let commit: Object = self.post(&format!("{at}/commits"), key, &body)?;
        // Without force: what another computer saved in the meantime comes first.
        let body = json!({ "sha": commit.sha, "force": false });
        let path = format!("{at}/refs/heads/{}", head.branch);
        self.patch::<Value>(&path, key, &body)
            .map_err(|problem| match problem {
                Problem::Refused(_) => Trouble::Moved,
                other => other.into(),
            })?;
        let mut entries: BTreeMap<String, Entry> = head
            .entries
            .iter()
            .filter(|entry| !entry.is_folder())
            .map(|entry| (entry.path.clone(), entry.clone()))
            .collect();
        for change in &changes {
            entries.remove(&change.path);
            if let Some(bytes) = &change.contents {
                let entry = Entry {
                    path: change.path.clone(),
                    mode: mode_of(change).to_owned(),
                    kind: "blob".into(),
                    sha: hash(bytes),
                    size: bytes.len() as u64,
                };
                entries.insert(change.path.clone(), entry);
            }
        }
        Ok(Head {
            commit: commit.sha,
            tree,
            entries: entries.into_values().collect(),
            repository: head.repository,
            name: facts.full_name,
            branch: head.branch.clone(),
        })
    }
}

/// Deletions go first and alone: a file can get the name of a folder that goes in the
/// same commit, and GitHub doesn't say in which order it reads a list.
fn batches(changes: &[Change]) -> Vec<Vec<&Change>> {
    let (deleted, written): (Vec<_>, Vec<_>) =
        changes.iter().partition(|change| change.contents.is_none());
    let mut all = Vec::new();
    if !deleted.is_empty() {
        all.push(deleted);
    }
    // Nothing joins the deletions, not even an empty file.
    let mut size = BATCH + 1;
    for change in written {
        let more = change.contents.as_ref().map_or(0, Vec::len);
        match all.last_mut() {
            Some(batch) if size + more <= BATCH => batch.push(change),
            _ => {
                all.push(vec![change]);
                size = 0;
            }
        }
        size += more;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_deletions_first_and_large_files_apart() {
        let change = |path: &str, size: Option<usize>| Change {
            path: path.into(),
            contents: size.map(|size| vec![b'a'; size]),
            can_start: false,
        };
        let all = [
            change("a", Some(0)),
            change("b", None),
            change("c", Some(BATCH)),
            change("d", Some(5)),
            change("e", Some(5)),
            change("f", None),
        ];
        let names: Vec<Vec<_>> = batches(&all)
            .iter()
            .map(|batch| batch.iter().map(|it| it.path.as_str()).collect())
            .collect();
        assert_eq!(names, [vec!["b", "f"], vec!["a", "c"], vec!["d", "e"]]);
        assert!(batches(&[]).is_empty());
    }
}
