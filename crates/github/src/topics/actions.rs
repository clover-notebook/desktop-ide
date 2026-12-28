//! What people do with topics.

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use super::read::branch_path;
use super::{Id, Kind, Side};
use crate::web::{Key, Problem, Server};

/// How the commits of a pull request get into the other branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Merge,
    /// All in one new commit.
    Squash,
    /// One after the other, without a commit for the merge.
    Rebase,
}

impl Way {
    fn word(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Squash => "squash",
            Self::Rebase => "rebase",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Approve,
    AskForChanges,
    /// Only remarks.
    Comment,
}

/// Something to say about lines of a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remark {
    pub path: String,
    pub side: Side,
    /// The last line that it is about.
    pub line: u64,
    /// The first one and its side, if there are several.
    pub from: Option<(u64, Side)>,
    pub text: String,
}

impl Remark {
    fn fields(&self) -> Value {
        let word = |side| match side {
            Side::Before => "LEFT",
            Side::After => "RIGHT",
        };
        let mut fields = json!({
            "path": self.path,
            "line": self.line,
            "side": word(self.side),
            "body": self.text,
        });
        if let Some((line, side)) = self.from {
            fields["start_line"] = json!(line);
            fields["start_side"] = json!(word(side));
        }
        fields
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPull {
    pub title: String,
    pub text: String,
    /// `branch`, or `owner:branch` for one of a copy.
    pub from: String,
    pub into: String,
    pub is_draft: bool,
}

#[derive(Deserialize)]
struct Made {
    number: u64,
}

impl Server {
    pub fn new_issue(
        &self,
        repository: &str,
        title: &str,
        text: &str,
        key: &Key,
    ) -> Result<u64, Problem> {
        let path = format!("/repos/{repository}/issues");
        let made: Made = self.post(&path, key, &json!({ "title": title, "body": text }))?;
        Ok(made.number)
    }

    pub fn new_pull(&self, repository: &str, new: &NewPull, key: &Key) -> Result<u64, Problem> {
        let body = json!({
            "title": new.title,
            "body": new.text,
            "head": new.from,
            "base": new.into,
            "draft": new.is_draft,
        });
        let made: Made = self.post(&format!("/repos/{repository}/pulls"), key, &body)?;
        Ok(made.number)
    }

    pub fn comment(&self, id: &Id, text: &str, key: &Key) -> Result<(), Problem> {
        let path = format!("/repos/{}/issues/{}/comments", id.repository, id.number);
        self.post::<IgnoredAny>(&path, key, &json!({ "body": text }))
            .map(drop)
    }

    /// Answers in a thread. `first` is its first comment.
    pub fn answer(&self, id: &Id, first: u64, text: &str, key: &Key) -> Result<(), Problem> {
        let path = format!(
            "/repos/{}/pulls/{}/comments/{first}/replies",
            id.repository, id.number
        );
        self.post::<IgnoredAny>(&path, key, &json!({ "body": text }))
            .map(drop)
    }

    /// `commit` is the one that the person looked at.
    pub fn review(
        &self,
        id: &Id,
        commit: &str,
        verdict: Verdict,
        text: &str,
        remarks: &[Remark],
        key: &Key,
    ) -> Result<(), Problem> {
        let event = match verdict {
            Verdict::Approve => "APPROVE",
            Verdict::AskForChanges => "REQUEST_CHANGES",
            Verdict::Comment => "COMMENT",
        };
        let remarks: Vec<_> = remarks.iter().map(Remark::fields).collect();
        let body = json!({
            "commit_id": commit,
            "event": event,
            "body": text,
            "comments": remarks,
        });
        let path = format!("/repos/{}/pulls/{}/reviews", id.repository, id.number);
        self.post::<IgnoredAny>(&path, key, &body).map(drop)
    }

    /// Closes a topic or opens it again. `is_done` tells for an issue whether it is
    /// solved.
    pub fn set_open(
        &self,
        id: &Id,
        kind: Kind,
        is_open: bool,
        is_done: bool,
        key: &Key,
    ) -> Result<(), Problem> {
        let mut body = json!({ "state": if is_open { "open" } else { "closed" } });
        if kind == Kind::Issue && !is_open {
            body["state_reason"] = json!(if is_done { "completed" } else { "not_planned" });
        }
        let path = format!("/repos/{}/issues/{}", id.repository, id.number);
        self.patch::<IgnoredAny>(&path, key, &body).map(drop)
    }

    /// Only merges if `commit` is still the last one.
    pub fn merge(&self, id: &Id, commit: &str, way: Way, key: &Key) -> Result<(), Problem> {
        let path = format!("/repos/{}/pulls/{}/merge", id.repository, id.number);
        let body = json!({ "merge_method": way.word(), "sha": commit });
        self.put::<IgnoredAny>(&path, key, &body).map(drop)
    }

    pub fn delete_branch(&self, repository: &str, branch: &str, key: &Key) -> Result<(), Problem> {
        let branch = branch_path(branch);
        self.delete(&format!("/repos/{repository}/git/refs/heads/{branch}"), key)
    }

    pub fn set_solved(&self, thread: &str, is_solved: bool, key: &Key) -> Result<(), Problem> {
        let question = if is_solved {
            "mutation($id: ID!) { resolveReviewThread(input: {threadId: $id}) { clientMutationId } }"
        } else {
            "mutation($id: ID!) { unresolveReviewThread(input: {threadId: $id}) { clientMutationId } }"
        };
        self.graph::<IgnoredAny>(key, question, &json!({ "id": thread }))
            .map(drop)
    }

    /// Says that a draft can be reviewed and merged. `pull` is its node.
    pub fn is_ready(&self, pull: &str, key: &Key) -> Result<(), Problem> {
        let question = "mutation($id: ID!) { markPullRequestReadyForReview(input: {pullRequestId: $id}) { clientMutationId } }";
        self.graph::<IgnoredAny>(key, question, &json!({ "id": pull }))
            .map(drop)
    }
}
