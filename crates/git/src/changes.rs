//! Choosing what the next commit has, committing, and undoing changes.

use clover_words::t;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::program::{Problem, Repository};
use crate::status::{Change, Doing, Kind, Status};

/// Lines of new files are only counted in this many files, up to this size.
const MOST_COUNTED: usize = 300;
const LARGEST_COUNTED: u64 = 1024 * 1024;

/// How many lines a file has more than in the last commit, and how many it lacks.
pub type Lines = HashMap<String, (usize, usize)>;

/// The two sides of a conflict, whole files.
pub struct Sides {
    /// Those above the middle of each conflict.
    pub first: Vec<u8>,
    pub second: Vec<u8>,
    /// Both together, with marks around each conflict.
    pub merged: Vec<u8>,
    /// Mine come second where they are put on top of the others: in a rebase, and when
    /// changes come back that were put aside.
    pub is_first_mine: bool,
}

impl Repository {
    /// Puts all of these files in the next commit.
    pub fn choose(&self, changes: &[&Change]) -> Result<(), Problem> {
        self.with_names(&["add", "-A"], changes.iter().map(|change| &change.name))
    }

    /// Leaves them out of the next commit. The files themselves stay as they are.
    pub fn leave_out(&self, changes: &[&Change]) -> Result<(), Problem> {
        let names = changes
            .iter()
            .flat_map(|change| [Some(&change.name), change.before.as_ref()])
            .flatten();
        if self.run(&["rev-parse", "--verify", "-q", "HEAD"]).is_ok() {
            self.with_names(&["reset", "-q", "HEAD"], names)
        } else {
            self.with_names(&["rm", "-q", "--cached", "-r", "--ignore-unmatch"], names)
        }
    }

    /// Brings files back as they are in the last commit. A new file isn't touched:
    /// nobody could bring that back.
    pub fn undo(&self, changes: &[&Change]) -> Result<(), Problem> {
        self.leave_out(changes)?;
        let committed: Vec<_> = changes
            .iter()
            .filter_map(|change| change.committed_name().map(str::to_owned))
            .collect();
        if committed.is_empty() {
            return Ok(());
        }
        self.with_names(&["checkout", "-q", "HEAD"], committed.iter())
    }

    /// A file as it is in a commit or, without one, as it was chosen.
    pub fn file_at(&self, commit: &str, name: &str) -> Result<Vec<u8>, Problem> {
        // The filters give it the line endings that it has in the folder.
        self.run(&["cat-file", "--filters", &format!("{commit}:{name}")])
    }

    /// Puts another text of a file in the next commit than the one in the folder.
    pub fn choose_text(&self, name: &str, text: &[u8]) -> Result<(), Problem> {
        let known = self.run(&["--literal-pathspecs", "ls-files", "-s", "-z", "--", name])?;
        let known = String::from_utf8_lossy(&known);
        // Such as whether it can be run.
        let kind = known.split(' ').next().filter(|kind| !kind.is_empty());
        let kind =
            kind.ok_or_else(|| Problem::Refused(t!("Git doesn't know {name} yet.", name)))?;
        // With the name, the filters turn the line endings into those of the commit.
        let of_file = format!("--path={name}");
        let content = self.run_with(&["hash-object", "-w", "--stdin", &of_file], text)?;
        let content = String::from_utf8_lossy(&content);
        let entry = format!("{kind} {}\t{name}\0", content.trim());
        self.run_with(&["update-index", "-z", "--index-info"], entry.as_bytes())
            .map(|_| ())
    }

    pub fn count_lines(&self, status: &Status) -> Lines {
        let mut lines = Lines::new();
        if status.commit.is_some()
            && let Ok(answer) = self.run(&["diff", "--numstat", "-z", "--no-renames", "HEAD"])
        {
            for entry in String::from_utf8_lossy(&answer).split('\0') {
                let mut parts = entry.splitn(3, '\t');
                let mut count = || parts.next()?.parse::<usize>().ok();
                // Files that aren't text have a line instead of numbers.
                if let (Some(added), Some(removed)) = (count(), count())
                    && let Some(name) = parts.next()
                {
                    lines.insert(name.to_owned(), (added, removed));
                }
            }
        }
        let new = status
            .changes
            .iter()
            .filter(|change| change.kind() == Kind::New);
        for change in new.take(MOST_COUNTED) {
            let is_small = fs::metadata(&change.path)
                .is_ok_and(|about| about.is_file() && about.len() <= LARGEST_COUNTED);
            if is_small
                && let Ok(text) = fs::read(&change.path)
                && !text.contains(&0)
            {
                let count = text.split_inclusive(|byte| *byte == b'\n').count();
                lines.insert(change.name.clone(), (count, 0));
            }
        }
        lines
    }

    /// Solves a conflict with the whole file of one side: `mine`, or what comes in.
    pub fn take(&self, change: &Change, mine: bool, doing: Option<Doing>) -> Result<(), Problem> {
        // Where mine come second, the others are "ours" for Git.
        let ours = mine == is_first_mine(doing);
        let side = if ours { "--ours" } else { "--theirs" };
        let stage = if ours { ":2:" } else { ":3:" };
        let names = || std::iter::once(&change.name);
        if self
            .run(&["cat-file", "-e", &format!("{stage}{}", change.name)])
            .is_err()
        {
            // This side deleted the file.
            return self.with_names(&["rm", "-q", "-f"], names());
        }
        self.with_names(&["checkout", "-q", side], names())?;
        self.with_names(&["add"], names())
    }

    /// Both sides of a file that has a conflict, or nothing if one side deleted it or
    /// the conflict is solved.
    pub fn sides(&self, change: &Change, doing: Option<Doing>) -> Result<Option<Sides>, Problem> {
        let of_stage = |stage: &str| {
            let place = format!("{stage}{}", change.name);
            let is_there = self.run(&["cat-file", "-e", &place]).is_ok();
            is_there
                .then(|| self.run(&["cat-file", "--filters", &place]))
                .transpose()
        };
        let (Some(first), Some(second)) = (of_stage(":2:")?, of_stage(":3:")?) else {
            return Ok(None);
        };
        Ok(Some(Sides {
            merged: self.merged(change)?,
            is_first_mine: is_first_mine(doing),
            first,
            second,
        }))
    }

    /// The file as Git left it. It writes this only into a folder, so that is another one
    /// than that of the person.
    fn merged(&self, change: &Change) -> Result<Vec<u8>, Problem> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("clover-merge-{}-{number}", std::process::id());
        let folder = self.data.join(name);
        fs::create_dir(&folder)?;
        let mut arguments: Vec<OsString> = ["-c", "rerere.enabled=false", "--literal-pathspecs"]
            .map(OsString::from)
            .into();
        arguments.push("--work-tree".into());
        arguments.push(folder.clone().into());
        arguments.extend(["checkout", "-q", "-m", "--", &change.name].map(OsString::from));
        let merged = self
            .run(&arguments)
            .and_then(|_| Ok(fs::read(folder.join(&change.name))?));
        let _ = fs::remove_dir_all(&folder);
        merged
    }

    /// Whether Git knows whose name to write into a commit.
    pub fn knows_me(&self) -> bool {
        let known = |name: &str, variable: &str| {
            std::env::var_os(variable).is_some()
                || self
                    .text(&["config", name])
                    .is_ok_and(|value| !value.is_empty())
        };
        known("user.name", "GIT_AUTHOR_NAME") && known("user.email", "GIT_AUTHOR_EMAIL")
    }

    /// Tells Git who makes the commits, in every repository of this computer.
    pub fn introduce(&self, name: &str, email: &str) -> Result<(), Problem> {
        self.run(&["config", "--global", "user.name", name])?;
        self.run(&["config", "--global", "user.email", email])
            .map(|_| ())
    }

    pub fn commit(&self, message: &str, amend: bool) -> Result<(), Problem> {
        let mut arguments = vec!["commit", "-q", "-F", "-"];
        if amend {
            arguments.push("--amend");
        }
        self.run_with(&arguments, message.as_bytes()).map(|_| ())
    }

    pub fn last_message(&self) -> Result<String, Problem> {
        self.text(&["log", "-1", "--format=%B"])
    }

    /// The message that Git prepared, for example for a merge.
    pub fn prepared_message(&self) -> Option<String> {
        let text = fs::read_to_string(self.data.join("MERGE_MSG")).ok()?;
        let lines = text.lines().filter(|line| !line.starts_with('#'));
        let text = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
        (!text.is_empty()).then_some(text)
    }

    /// Goes on after every conflict is solved.
    pub fn go_on(&self, doing: Doing) -> Result<(), Problem> {
        self.run(&[doing.command(), "--continue"]).map(|_| ())
    }

    /// Everything is as it was before.
    pub fn give_up(&self, doing: Doing) -> Result<(), Problem> {
        self.run(&[doing.command(), "--abort"]).map(|_| ())
    }

    /// Takes all changes away and keeps them for later.
    pub fn put_aside(&self, message: &str) -> Result<(), Problem> {
        let mut arguments = vec!["stash", "push", "-q", "--include-untracked"];
        if !message.is_empty() {
            arguments.extend(["-m", message]);
        }
        self.run(&arguments).map(|_| ())
    }

    pub fn bring_back(&self, entry: usize) -> Result<(), Problem> {
        let entry = format!("stash@{{{entry}}}");
        self.run(&["stash", "pop", "-q", "--index", &entry])
            .or_else(|problem| match problem {
                // What was chosen can't always be restored, but the changes can.
                Problem::Refused(words) if words.contains("--index") => {
                    self.run(&["stash", "pop", "-q", &entry])
                }
                problem => Err(problem),
            })
            .map(|_| ())
            .map_err(|problem| match (problem, self.status()) {
                // What Git says about it differs from version to version.
                (Problem::Refused(words), Ok(status)) if status.has_conflicts() => {
                    Problem::Refused(format!("CONFLICT: {words}"))
                }
                (problem, _) => problem,
            })
    }

    pub fn drop_aside(&self, entry: usize) -> Result<(), Problem> {
        self.run(&["stash", "drop", "-q", &format!("stash@{{{entry}}}")])
            .map(|_| ())
    }

    /// What was put aside, newest first.
    pub fn aside(&self) -> Result<Vec<String>, Problem> {
        let text = self.text(&["stash", "list", "--format=%gs"])?;
        Ok(text.lines().map(str::to_owned).collect())
    }

    /// Any number of files, because they don't go through the command line, whose
    /// length has a limit.
    fn with_names<'a>(
        &self,
        command: &[&str],
        names: impl Iterator<Item = &'a String>,
    ) -> Result<(), Problem> {
        let mut input = Vec::new();
        for name in names {
            input.extend(name.as_bytes());
            input.push(0);
        }
        if input.is_empty() {
            return Ok(());
        }
        // A `*` in the name of a file is only a star. This isn't set for every
        // command, because Git's own `stash` needs its patterns.
        let mut arguments = vec![OsString::from("--literal-pathspecs")];
        arguments.extend(command.iter().map(OsString::from));
        arguments.extend(["--pathspec-from-file=-", "--pathspec-file-nul"].map(OsString::from));
        self.run_with(&arguments, &input).map(|_| ())
    }
}

/// Only changes that come back leave a conflict without anything to finish.
fn is_first_mine(doing: Option<Doing>) -> bool {
    !matches!(doing, None | Some(Doing::Rebase))
}

impl Change {
    /// Whether undoing it would lose a file that no commit has.
    pub fn is_only_here(&self) -> bool {
        matches!(self.kind(), Kind::New | Kind::Added)
    }
}
