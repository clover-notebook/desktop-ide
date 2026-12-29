//! Pull requests and issues. Both are a "topic" here, because GitHub counts them
//! together and people talk about both in the same way.

use clover_words::t;
mod actions;
mod read;
mod when;

pub use actions::{NewPull, Remark, Verdict, Way};
pub use read::repository_of;

/// How many topics a list gets at once.
pub const PAGE: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Pull,
    Issue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    Draft,
    Merged,
    /// An issue that is solved.
    Done,
    /// Closed without being merged or solved.
    Closed,
}

impl State {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Open | Self::Draft)
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Open => t("Open"),
            Self::Draft => t("Draft"),
            Self::Merged => t("Merged"),
            Self::Done => t("Done"),
            Self::Closed => t("Closed"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    /// Red, green and blue.
    pub color: u32,
}

/// Which topic it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Id {
    /// Such as `ada/engine`.
    pub repository: String,
    pub number: u64,
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Topic {
    pub kind: Kind,
    pub number: u64,
    pub title: String,
    pub state: State,
    pub author: String,
    pub labels: Vec<Label>,
    pub comments: u64,
    /// In seconds since 1970.
    pub opened: i64,
    pub changed: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Open,
    Closed,
    /// Made by the person who is signed in.
    Mine,
    /// Pull requests that wait for this person's review, or issues given to them.
    ForMe,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub kind: Kind,
    pub which: Which,
    /// Also takes what GitHub's own search knows, such as `label:bug`.
    pub words: String,
}

/// One end of a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub branch: String,
    pub commit: String,
    /// Nothing if someone deleted the repository.
    pub repository: Option<String>,
}

/// What GitHub says about merging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merging {
    /// GitHub is still finding out.
    Unknown,
    Ready,
    Conflicts,
    /// A rule of the repository isn't fulfilled, such as a missing review.
    Blocked,
    /// The other branch went on, and a rule wants its commits first.
    Behind,
    /// It can be merged, although a check failed or still runs.
    Unsure,
}

/// What only a pull request has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    /// Where the changes are.
    pub from: Place,
    /// Where they should go.
    pub into: Place,
    pub merging: Merging,
    pub commits: u64,
    pub files: u64,
    pub added: u64,
    pub removed: u64,
    /// Its name for `Server::graph`.
    pub node: String,
    /// It is merged, but its branch is still in the repository.
    pub left_a_branch: bool,
}

impl Pull {
    pub fn is_from_a_copy(&self) -> bool {
        self.from.repository != self.into.repository
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Comment,
    Approved,
    WantsChanges,
    /// A review with remarks but without a verdict.
    Reviewed,
    /// Its verdict doesn't count anymore.
    Dismissed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub id: u64,
    pub author: String,
    pub when: i64,
    pub text: String,
    pub said: Said,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Before,
    After,
}

/// What was said about a line of a pull request, with all answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub path: String,
    /// Nothing if it is about the whole file or about lines that changed since.
    pub line: Option<u64>,
    pub side: Side,
    /// The lines are others now.
    pub is_old: bool,
    /// The lines around it as they were, in the form of a patch.
    pub excerpt: String,
    pub comments: Vec<Comment>,
    /// Its name for `Server::graph`, if someone is signed in.
    pub node: Option<String>,
    pub is_solved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Running,
    Good,
    Bad,
    /// It was skipped or has no opinion.
    Neutral,
}

/// Something that ran for the last commit, such as tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub outcome: Outcome,
    pub detail: String,
    pub page: Option<String>,
}

/// A file that a pull request changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub name: String,
    /// Its name before, if that was another one.
    pub before: Option<String>,
    pub is_new: bool,
    pub is_gone: bool,
    pub added: u64,
    pub removed: u64,
    /// Nothing for files that aren't text and for very large changes.
    pub patch: Option<String>,
}

/// What the person may do in a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    /// They may push, merge, and close what others opened.
    pub may_write: bool,
    /// The ways to merge that the repository allows.
    pub ways: Vec<Way>,
    pub main_branch: String,
    /// The repository that this one was copied from.
    pub origin: Option<String>,
}

/// Everything about one topic, except the changed files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub topic: Topic,
    pub text: String,
    pub pull: Option<Pull>,
    /// The oldest first.
    pub comments: Vec<Comment>,
    pub threads: Vec<Thread>,
    pub checks: Vec<Check>,
    /// GitHub has more comments than were read.
    pub has_more: bool,
}
