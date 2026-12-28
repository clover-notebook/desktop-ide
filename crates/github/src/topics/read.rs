//! Reads lists of topics and everything about one.

use std::collections::HashMap;
use std::thread;

use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};

use super::when::seconds;
use super::{
    Changed, Check, Comment, Filter, Id, Kind, Label, Merging, Outcome, PAGE, Page, Place, Pull,
    Rights, Said, Side, State, Thread, Topic, Way, Which,
};
use crate::web::{Key, Problem, Server};

/// GitHub's own most.
const AT_ONCE: usize = 100;
/// Longer conversations continue on GitHub's page.
const MOST_PAGES: usize = 10;

/// Such as `ada/engine`, from the address of a repository at GitHub.
pub fn repository_of(address: &str, site: &str) -> Option<String> {
    let host = site.split_once("://").map_or(site, |(_, host)| host);
    let address = address.trim();
    let rest = match address.split_once("://") {
        Some((_, rest)) => {
            let (place, path) = rest.split_once('/')?;
            // Such as `git@github.com` or `ssh.github.com:443`.
            let place = place.rsplit_once('@').map_or(place, |(_, place)| place);
            let is_there = place == host || place.split(':').next() == Some(host);
            is_there.then_some(path)?
        }
        None => {
            let (place, path) = address.split_once(':')?;
            let place = place.rsplit_once('@').map_or(place, |(_, place)| place);
            (place == host).then_some(path)?
        }
    };
    let name = rest.trim_matches('/');
    let name = name.strip_suffix(".git").unwrap_or(name);
    crate::repositories::is_full_name(name).then(|| name.to_owned())
}

#[derive(Deserialize)]
struct Person {
    login: String,
}

/// Deleted accounts are nobody.
fn name(person: Option<Person>) -> String {
    person.map_or_else(|| "ghost".to_owned(), |person| person.login)
}

#[derive(Deserialize)]
struct RawLabel {
    name: String,
    #[serde(default)]
    color: String,
}

#[derive(Deserialize)]
struct Merged {
    merged_at: Option<String>,
}

#[derive(Deserialize)]
struct RawTopic {
    number: u64,
    title: String,
    state: String,
    state_reason: Option<String>,
    #[serde(default)]
    draft: bool,
    user: Option<Person>,
    #[serde(default)]
    labels: Vec<RawLabel>,
    #[serde(default)]
    comments: u64,
    created_at: String,
    updated_at: String,
    body: Option<String>,
    pull_request: Option<Merged>,
}

impl RawTopic {
    fn topic(&self) -> Topic {
        let is_open = self.state == "open";
        let state = match &self.pull_request {
            Some(_) if is_open && self.draft => State::Draft,
            _ if is_open => State::Open,
            Some(pull) if pull.merged_at.is_some() => State::Merged,
            Some(_) => State::Closed,
            None if self.state_reason.as_deref() == Some("completed") => State::Done,
            None => State::Closed,
        };
        let labels = self.labels.iter().map(|label| Label {
            name: label.name.clone(),
            color: u32::from_str_radix(&label.color, 16).unwrap_or(0x0080_8080),
        });
        Topic {
            kind: match self.pull_request {
                Some(_) => Kind::Pull,
                None => Kind::Issue,
            },
            number: self.number,
            title: self.title.clone(),
            state,
            author: self
                .user
                .as_ref()
                .map_or_else(|| "ghost".to_owned(), |it| it.login.clone()),
            labels: labels.collect(),
            comments: self.comments,
            opened: seconds(&self.created_at),
            changed: seconds(&self.updated_at),
        }
    }
}

#[derive(Deserialize)]
struct RawPlace {
    #[serde(rename = "ref")]
    branch: String,
    sha: String,
    repo: Option<RawName>,
}

#[derive(Deserialize)]
struct RawName {
    full_name: String,
}

impl From<RawPlace> for Place {
    fn from(raw: RawPlace) -> Self {
        Self {
            branch: raw.branch,
            commit: raw.sha,
            repository: raw.repo.map(|repository| repository.full_name),
        }
    }
}

#[derive(Deserialize)]
struct RawPull {
    node_id: String,
    head: RawPlace,
    base: RawPlace,
    mergeable: Option<bool>,
    #[serde(default)]
    mergeable_state: String,
    #[serde(default)]
    commits: u64,
    #[serde(default)]
    changed_files: u64,
    #[serde(default)]
    additions: u64,
    #[serde(default)]
    deletions: u64,
}

impl From<RawPull> for Pull {
    fn from(raw: RawPull) -> Self {
        let merging = match (raw.mergeable, raw.mergeable_state.as_str()) {
            (Some(false), _) | (_, "dirty") => Merging::Conflicts,
            (_, "blocked") => Merging::Blocked,
            (_, "behind") => Merging::Behind,
            (_, "unstable") => Merging::Unsure,
            (Some(true), _) => Merging::Ready,
            (None, _) => Merging::Unknown,
        };
        Self {
            from: raw.head.into(),
            into: raw.base.into(),
            merging,
            commits: raw.commits,
            files: raw.changed_files,
            added: raw.additions,
            removed: raw.deletions,
            node: raw.node_id,
            left_a_branch: false,
        }
    }
}

#[derive(Deserialize)]
struct RawComment {
    id: u64,
    user: Option<Person>,
    created_at: String,
    body: Option<String>,
}

#[derive(Deserialize)]
struct RawReview {
    id: u64,
    user: Option<Person>,
    body: Option<String>,
    state: String,
    submitted_at: Option<String>,
}

#[derive(Deserialize)]
struct RawRemark {
    id: u64,
    in_reply_to_id: Option<u64>,
    user: Option<Person>,
    created_at: String,
    body: Option<String>,
    path: String,
    line: Option<u64>,
    side: Option<String>,
    subject_type: Option<String>,
    #[serde(default)]
    diff_hunk: String,
}

#[derive(Deserialize)]
struct RawFile {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    additions: u64,
    deletions: u64,
    patch: Option<String>,
}

#[derive(Deserialize)]
struct RawRun {
    name: String,
    conclusion: Option<String>,
    html_url: Option<String>,
    #[serde(default)]
    output: RawOutput,
}

#[derive(Default, Deserialize)]
struct RawOutput {
    title: Option<String>,
}

#[derive(Deserialize)]
struct Runs {
    check_runs: Vec<RawRun>,
}

#[derive(Deserialize)]
struct RawStatus {
    context: String,
    state: String,
    description: Option<String>,
    target_url: Option<String>,
}

#[derive(Deserialize)]
struct Statuses {
    statuses: Vec<RawStatus>,
}

/// The parts of an address that people wrote.
fn escape(words: &str) -> String {
    let mut escaped = String::new();
    for byte in words.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            escaped.push(char::from(byte));
        } else {
            escaped.push_str(&format!("%{byte:02X}"));
        }
    }
    escaped
}

/// A branch in an address. Its name can have slashes.
pub(super) fn branch_path(branch: &str) -> String {
    let parts: Vec<_> = branch.split('/').map(escape).collect();
    parts.join("/")
}

/// Sorts answers to what they answer.
fn threads(remarks: Vec<RawRemark>, solved: &HashMap<u64, (String, bool)>) -> Vec<Thread> {
    let mut threads: Vec<Thread> = Vec::new();
    let mut known = HashMap::new();
    for raw in remarks {
        let comment = Comment {
            id: raw.id,
            author: name(raw.user),
            when: seconds(&raw.created_at),
            text: raw.body.unwrap_or_default(),
            said: Said::Comment,
        };
        let first = raw.in_reply_to_id.and_then(|first| known.get(&first));
        if let Some(at) = first.copied() {
            let thread: &mut Thread = &mut threads[at];
            thread.comments.push(comment);
            known.insert(raw.id, at);
            continue;
        }
        known.insert(raw.id, threads.len());
        let (node, is_solved) = match solved.get(&raw.id) {
            Some((node, is_solved)) => (Some(node.clone()), *is_solved),
            None => (None, false),
        };
        threads.push(Thread {
            path: raw.path,
            line: raw.line,
            side: match raw.side.as_deref() {
                Some("LEFT") => Side::Before,
                _ => Side::After,
            },
            is_old: raw.line.is_none() && raw.subject_type.as_deref() != Some("file"),
            excerpt: raw.diff_hunk,
            comments: vec![comment],
            node,
            is_solved,
        });
    }
    threads
}

fn checks(runs: Vec<RawRun>, statuses: Vec<RawStatus>) -> Vec<Check> {
    let runs = runs.into_iter().map(|run| {
        let outcome = match run.conclusion.as_deref() {
            None => Outcome::Running,
            Some("success") => Outcome::Good,
            Some("neutral" | "skipped") => Outcome::Neutral,
            Some(_) => Outcome::Bad,
        };
        Check {
            name: run.name,
            outcome,
            detail: run.output.title.unwrap_or_default(),
            page: run.html_url,
        }
    });
    let statuses = statuses.into_iter().map(|status| Check {
        name: status.context,
        outcome: match status.state.as_str() {
            "success" => Outcome::Good,
            "pending" => Outcome::Running,
            _ => Outcome::Bad,
        },
        detail: status.description.unwrap_or_default(),
        page: status.target_url,
    });
    let mut checks: Vec<_> = runs.chain(statuses).collect();
    // What needs someone comes first.
    checks.sort_by_key(|check| match check.outcome {
        Outcome::Bad => 0,
        Outcome::Running => 1,
        Outcome::Good => 2,
        Outcome::Neutral => 3,
    });
    checks
}

fn joined<T>(handle: thread::ScopedJoinHandle<'_, T>) -> T {
    handle
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

impl Server {
    /// All parts of a list, and whether there is even more.
    fn all<T: DeserializeOwned>(
        &self,
        path: &str,
        key: Option<&Key>,
    ) -> Result<(Vec<T>, bool), Problem> {
        let mut found = Vec::new();
        for page in 1..=MOST_PAGES {
            let path = format!("{path}?per_page={AT_ONCE}&page={page}");
            let mut more: Vec<T> = self.get(&path, key)?;
            let is_last = more.len() < AT_ONCE;
            found.append(&mut more);
            if is_last {
                return Ok((found, false));
            }
        }
        Ok((found, true))
    }

    /// The topics of a repository, the ones with news first. `page` starts at 1.
    pub fn topics(
        &self,
        repository: &str,
        filter: &Filter,
        page: usize,
        key: Option<&Key>,
    ) -> Result<Vec<Topic>, Problem> {
        #[derive(Deserialize)]
        struct Found {
            items: Vec<RawTopic>,
        }
        let words = filter.words.trim();
        // The search doesn't look at numbers.
        if let Ok(number) = words.trim_start_matches('#').parse::<u64>() {
            let found = self.get(&format!("/repos/{repository}/issues/{number}"), key);
            return match found {
                Ok(raw) => Ok(vec![RawTopic::topic(&raw)]),
                Err(Problem::Missing) => Ok(Vec::new()),
                Err(problem) => Err(problem),
            };
        }
        let kind = match filter.kind {
            Kind::Pull => "is:pr",
            Kind::Issue => "is:issue",
        };
        let which = match (filter.which, filter.kind) {
            (Which::Open, _) => "is:open",
            (Which::Closed, _) => "is:closed",
            (Which::Mine, _) => "author:@me",
            (Which::ForMe, Kind::Pull) => "is:open review-requested:@me",
            (Which::ForMe, Kind::Issue) => "is:open assignee:@me",
        };
        let question = format!("repo:{repository} {kind} {which} {words}");
        let path = format!(
            "/search/issues?q={}&sort=updated&order=desc&per_page={PAGE}&page={page}",
            escape(question.trim())
        );
        let found: Found = self.get(&path, key)?;
        Ok(found.items.iter().map(RawTopic::topic).collect())
    }

    pub fn rights(&self, repository: &str, key: Option<&Key>) -> Result<Rights, Problem> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Permissions {
            push: bool,
        }
        #[derive(Deserialize)]
        struct Raw {
            default_branch: String,
            #[serde(default)]
            permissions: Permissions,
            parent: Option<RawName>,
            #[serde(default)]
            allow_merge_commit: bool,
            #[serde(default)]
            allow_squash_merge: bool,
            #[serde(default)]
            allow_rebase_merge: bool,
        }
        let raw: Raw = self.get(&format!("/repos/{repository}"), key)?;
        let ways = [
            (Way::Merge, raw.allow_merge_commit),
            (Way::Squash, raw.allow_squash_merge),
            (Way::Rebase, raw.allow_rebase_merge),
        ];
        Ok(Rights {
            may_write: raw.permissions.push,
            ways: ways
                .into_iter()
                .filter_map(|(way, is_allowed)| is_allowed.then_some(way))
                .collect(),
            main_branch: raw.default_branch,
            origin: raw.parent.map(|parent| parent.full_name),
        })
    }

    /// The names of the branches, for a new pull request.
    pub fn branches(&self, repository: &str, key: &Key) -> Result<Vec<String>, Problem> {
        #[derive(Deserialize)]
        struct Raw {
            name: String,
        }
        let (found, _) = self.all::<Raw>(&format!("/repos/{repository}/branches"), Some(key))?;
        Ok(found.into_iter().map(|branch| branch.name).collect())
    }

    /// Everything about one topic. Its parts are asked for at the same time.
    pub fn page(&self, id: &Id, key: Option<&Key>) -> Result<Page, Problem> {
        let Id { repository, number } = id;
        let issue = format!("/repos/{repository}/issues/{number}");
        let pull = format!("/repos/{repository}/pulls/{number}");
        let raw: RawTopic = self.get(&issue, key)?;
        let topic = raw.topic();
        let is_pull = topic.kind == Kind::Pull;
        thread::scope(|scope| {
            let comments =
                scope.spawn(|| self.all::<RawComment>(&format!("{issue}/comments"), key));
            let about = is_pull.then(|| {
                scope.spawn(|| {
                    let mut found: Pull = self.get::<RawPull>(&pull, key)?.into();
                    if topic.state == State::Merged && !found.is_from_a_copy() {
                        let branch = branch_path(&found.from.branch);
                        let path = format!("/repos/{repository}/git/ref/heads/{branch}");
                        found.left_a_branch = self.get::<IgnoredAny>(&path, key).is_ok();
                    }
                    let checks = self.checks(repository, &found.from.commit, key);
                    Ok::<_, Problem>((found, checks))
                })
            });
            let reviews = is_pull
                .then(|| scope.spawn(|| self.all::<RawReview>(&format!("{pull}/reviews"), key)));
            let remarks = is_pull
                .then(|| scope.spawn(|| self.all::<RawRemark>(&format!("{pull}/comments"), key)));
            let solved = key
                .filter(|_| is_pull)
                .map(|key| scope.spawn(move || self.solved(id, key)));

            let (comments, mut has_more) = joined(comments)?;
            let about = about.map(joined).transpose()?;
            let reviews = reviews.map(joined).transpose()?.unwrap_or_default();
            let remarks = remarks.map(joined).transpose()?.unwrap_or_default();
            // Without it, the threads only can't be marked as solved.
            let solved = solved.map(joined).and_then(Result::ok).unwrap_or_default();
            has_more |= reviews.1 || remarks.1;

            let comments = comments.into_iter().map(|raw| Comment {
                id: raw.id,
                author: name(raw.user),
                when: seconds(&raw.created_at),
                text: raw.body.unwrap_or_default(),
                said: Said::Comment,
            });
            let reviews = reviews.0.into_iter().filter_map(review);
            let mut comments: Vec<_> = comments.chain(reviews).collect();
            comments.sort_by_key(|comment| comment.when);
            let (pull, checks) =
                about.map_or((None, Vec::new()), |(pull, checks)| (Some(pull), checks));
            Ok(Page {
                text: raw.body.clone().unwrap_or_default(),
                topic: topic.clone(),
                pull,
                comments,
                threads: threads(remarks.0, &solved),
                checks,
                has_more,
            })
        })
    }

    /// A key may not be allowed to see them, which is no reason to show nothing.
    fn checks(&self, repository: &str, commit: &str, key: Option<&Key>) -> Vec<Check> {
        let path = format!("/repos/{repository}/commits/{commit}");
        let runs = self.get::<Runs>(&format!("{path}/check-runs?per_page={AT_ONCE}"), key);
        let statuses = self.get::<Statuses>(&format!("{path}/status?per_page={AT_ONCE}"), key);
        checks(
            runs.map(|runs| runs.check_runs).unwrap_or_default(),
            statuses.map(|it| it.statuses).unwrap_or_default(),
        )
    }

    /// Which threads are solved, by the first comment of each.
    fn solved(&self, id: &Id, key: &Key) -> Result<HashMap<u64, (String, bool)>, Problem> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            repository: RawRepository,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawRepository {
            pull_request: RawThreads,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawThreads {
            review_threads: Nodes<RawThread>,
        }
        #[derive(Deserialize)]
        struct Nodes<T> {
            nodes: Vec<T>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawThread {
            id: String,
            is_resolved: bool,
            comments: Nodes<First>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct First {
            /// A number that GitHub writes as a text, because it can be very large.
            full_database_id: Value,
        }
        const QUESTION: &str = "query($owner: String!, $name: String!, $number: Int!) {
            repository(owner: $owner, name: $name) { pullRequest(number: $number) {
                reviewThreads(last: 100) { nodes {
                    id isResolved comments(first: 1) { nodes { fullDatabaseId } }
                } }
            } }
        }";
        let (owner, name) = id.repository.split_once('/').ok_or(Problem::Missing)?;
        let values = json!({ "owner": owner, "name": name, "number": id.number });
        let raw: Raw = self.graph(key, QUESTION, &values)?;
        let threads = raw.repository.pull_request.review_threads.nodes;
        let known = threads.into_iter().filter_map(|thread| {
            let first = thread.comments.nodes.first()?;
            let id = first.full_database_id.to_string();
            let id = id.trim_matches('"').parse().ok()?;
            Some((id, (thread.id, thread.is_resolved)))
        });
        Ok(known.collect())
    }

    /// The commit that a pull request ends with at the moment.
    pub fn last_commit(&self, id: &Id, key: Option<&Key>) -> Result<String, Problem> {
        let path = format!("/repos/{}/pulls/{}", id.repository, id.number);
        Ok(self.get::<RawPull>(&path, key)?.head.sha)
    }

    /// The files that a pull request changes, and whether there are more.
    pub fn changed_files(
        &self,
        id: &Id,
        key: Option<&Key>,
    ) -> Result<(Vec<Changed>, bool), Problem> {
        let path = format!("/repos/{}/pulls/{}/files", id.repository, id.number);
        let (files, has_more) = self.all::<RawFile>(&path, key)?;
        let files = files.into_iter().map(|raw| Changed {
            is_new: raw.status == "added",
            is_gone: raw.status == "removed",
            name: raw.filename,
            before: raw.previous_filename,
            added: raw.additions,
            removed: raw.deletions,
            patch: raw.patch,
        });
        Ok((files.collect(), has_more))
    }
}

fn review(raw: RawReview) -> Option<Comment> {
    let text = raw.body.unwrap_or_default();
    let said = match raw.state.as_str() {
        "APPROVED" => Said::Approved,
        "CHANGES_REQUESTED" => Said::WantsChanges,
        "DISMISSED" => Said::Dismissed,
        // Its remarks are shown on their own.
        "COMMENTED" if text.is_empty() => return None,
        "COMMENTED" => Said::Reviewed,
        // One that this person began on GitHub's page and didn't send.
        _ => return None,
    };
    Some(Comment {
        id: raw.id,
        author: name(raw.user),
        when: raw.submitted_at.as_deref().map_or(0, seconds),
        text,
        said,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_repository_in_an_address() {
        let site = "https://github.com";
        for address in [
            "https://github.com/ada/engine.git",
            "https://github.com/ada/engine",
            "https://ada@github.com/ada/engine/",
            "git@github.com:ada/engine.git",
            "ssh://git@github.com/ada/engine.git",
            "ssh://git@github.com:22/ada/engine.git",
        ] {
            let found = repository_of(address, site);
            assert_eq!(found.as_deref(), Some("ada/engine"), "{address}");
        }
        for address in [
            "https://gitlab.com/ada/engine.git",
            "https://github.com.evil.net/ada/engine",
            "git@example.org:ada/engine.git",
            "/home/ada/engine",
            r"C:\ada\engine",
            "https://github.com/ada",
        ] {
            assert_eq!(repository_of(address, site), None, "{address}");
        }
    }

    #[test]
    fn escapes_words() {
        assert_eq!(escape("is:pr é+1"), "is%3Apr%20%C3%A9%2B1");
    }
}
