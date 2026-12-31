//! How long each file was after each commit.

use std::collections::HashMap;

use crate::program::{Problem, Repository};

/// A commit of the current branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moment {
    /// In seconds since 1970.
    pub when: i64,
    pub subject: String,
}

/// What the commits did to a few files. The oldest commit comes first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Growth {
    pub moments: Vec<Moment>,
    /// For each file, how many lines it had from a commit on. Only the commits that
    /// changed it are here. Before the first one, the file wasn't there.
    pub files: Vec<Vec<(usize, usize)>>,
}

impl Growth {
    /// How long a file was after a commit.
    pub fn lines(&self, file: usize, moment: usize) -> usize {
        let steps = self.files.get(file).map_or(&[][..], Vec::as_slice);
        let next = steps.partition_point(|(at, _)| *at <= moment);
        next.checked_sub(1).map_or(0, |last| steps[last].1)
    }
}

const FORM: &str = "--format=%x1e%ct%x1f%s%x1f";

impl Repository {
    /// For files with their names in this repository and the lines that they have
    /// now. Names from before a file was renamed are followed. It looks at `most`
    /// commits, and what is older than these counts as there from the start.
    pub fn growth(&self, files: &[(String, usize)], most: usize) -> Result<Growth, Problem> {
        let most = format!("--max-count={most}");
        // A merge counts as one step, or lines would come from two sides at once.
        let answer = self.run(&[
            "log",
            "--first-parent",
            "--diff-merges=first-parent",
            "--numstat",
            "-M",
            "-z",
            FORM,
            &most,
        ])?;
        Ok(read(&String::from_utf8_lossy(&answer), files))
    }
}

fn read(answer: &str, files: &[(String, usize)]) -> Growth {
    // From the newest commit to the oldest, because only the names of today are known.
    let mut names: HashMap<String, usize> = files
        .iter()
        .enumerate()
        .map(|(file, (name, _))| (name.clone(), file))
        .collect();
    let mut lines: Vec<usize> = files.iter().map(|(_, lines)| *lines).collect();
    let mut growth = Growth {
        moments: Vec::new(),
        files: vec![Vec::new(); files.len()],
    };
    for commit in answer.split('\u{1e}').skip(1) {
        let mut parts = commit.splitn(3, '\u{1f}');
        let when = parts.next().and_then(|when| when.trim().parse().ok());
        let (Some(when), Some(subject)) = (when, parts.next()) else {
            continue;
        };
        let from_now = growth.moments.len();
        growth.moments.push(Moment {
            when,
            subject: subject.to_owned(),
        });
        let changes = parts.next().unwrap_or_default();
        let mut changes = changes.trim_start_matches(['\0', '\n']).split('\0');
        while let Some(change) = changes.next() {
            let mut change = change.trim_start_matches('\n').splitn(3, '\t');
            let (Some(added), Some(removed), Some(name)) =
                (change.next(), change.next(), change.next())
            else {
                continue;
            };
            // A file with a new name has both names after this one, which is empty.
            let renamed = name.is_empty();
            let before = if renamed { changes.next() } else { None };
            let name = if renamed { changes.next() } else { Some(name) };
            let Some(file) = name.and_then(|name| names.get(name).copied()) else {
                continue;
            };
            growth.files[file].push((from_now, lines[file]));
            if let (Some(before), Some(name)) = (before, name) {
                names.remove(name);
                names.insert(before.to_owned(), file);
            }
            // Bytes have no lines, which Git writes as a dash.
            if let (Ok(added), Ok(removed)) = (added.parse::<usize>(), removed.parse::<usize>()) {
                lines[file] = (lines[file] + removed).saturating_sub(added);
            }
        }
    }
    growth.moments.reverse();
    let last = growth.moments.len().saturating_sub(1);
    for (steps, left) in growth.files.iter_mut().zip(lines) {
        steps.reverse();
        for (moment, _) in &mut *steps {
            *moment = last - *moment;
        }
        // Lines from before the commits that were read.
        if left > 0 && steps.first().is_none_or(|(moment, _)| *moment > 0) && !steps.is_empty() {
            steps.insert(0, (0, left));
        }
    }
    growth
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_lines_and_names_back_in_time() {
        let answer = "\u{1e}30\u{1f}Third\u{1f}\0\n5\t1\tsrc/new.c\0\
                      \u{1e}20\u{1f}Rename\u{1f}\0\n2\t0\t\0old.c\0src/new.c\0-\t-\tcat.png\0\
                      \u{1e}10\u{1f}Start\u{1f}\0\n10\t0\told.c\0";
        let files = [("src/new.c".to_owned(), 16), ("other.h".to_owned(), 4)];
        let growth = read(answer, &files);
        assert_eq!(
            growth.moments.iter().map(|it| it.when).collect::<Vec<_>>(),
            [10, 20, 30]
        );
        assert_eq!(growth.files[0], [(0, 10), (1, 12), (2, 16)]);
        assert_eq!(growth.lines(0, 1), 12);
        // A file that no commit has.
        assert_eq!(growth.lines(1, 2), 0);
    }

    #[test]
    fn keeps_what_is_older_than_the_commits() {
        let answer = "\u{1e}30\u{1f}Later\u{1f}\0\n5\t0\ta.c\0\u{1e}20\u{1f}Other\u{1f}";
        let growth = read(answer, &[("a.c".to_owned(), 100)]);
        assert_eq!(growth.files[0], [(0, 95), (1, 100)]);
    }
}
