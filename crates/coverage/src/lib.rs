//! Finds out which lines of a program ran. The compiler adds the counting
//! (`Options::coverage`), the program writes down what it counted when it ends, and
//! the tools of the compiler turn that into lines.

mod gcov;
mod lcov;
mod recorder;

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub use recorder::Recorder;

/// How often a line ran.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub count: u64,
    /// How often each outcome of its conditions happened.
    pub ways: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Reached,
    /// It ran, but a condition in it always had the same outcome.
    Partly,
    Missed,
}

impl Line {
    pub fn state(&self) -> State {
        match self.count {
            0 => State::Missed,
            _ if self.ways.contains(&0) => State::Partly,
            _ => State::Reached,
        }
    }

    /// Adds what another program, or another copy of a template, did.
    fn add(&mut self, other: &Self) {
        self.count = self.count.saturating_add(other.count);
        if self.ways.len() < other.ways.len() {
            self.ways.resize(other.ways.len(), 0);
        }
        for (mine, more) in self.ways.iter_mut().zip(&other.ways) {
            *mine = mine.saturating_add(*more);
        }
    }
}

/// The lines of a file that have code, counted from 1.
pub type Lines = BTreeMap<u32, Line>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub reached: usize,
    pub lines: usize,
    pub ways_taken: usize,
    pub ways: usize,
}

impl Sum {
    pub fn of(lines: &Lines) -> Self {
        let ways = || lines.values().flat_map(|line| &line.ways);
        Self {
            reached: lines.values().filter(|line| line.count > 0).count(),
            lines: lines.len(),
            ways_taken: ways().filter(|count| **count > 0).count(),
            ways: ways().count(),
        }
    }

    /// Never 100 while a line is missing.
    pub fn percent(&self) -> usize {
        (self.reached * 100).checked_div(self.lines).unwrap_or(100)
    }
}

impl std::ops::Add for Sum {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            reached: self.reached + other.reached,
            lines: self.lines + other.lines,
            ways_taken: self.ways_taken + other.ways_taken,
            ways: self.ways + other.ways,
        }
    }
}

/// What ran of each file, by its whole path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub files: BTreeMap<PathBuf, Lines>,
}

impl Coverage {
    pub fn add(&mut self, other: Self) {
        for (path, lines) in other.files {
            let mine = self.files.entry(path).or_default();
            for (number, line) in lines {
                mine.entry(number).or_default().add(&line);
            }
        }
    }

    pub fn sum(&self) -> Sum {
        let sums = self.files.values().map(Sum::of);
        sums.fold(Sum::default(), |all, one| all + one)
    }
}

/// Without `.` and `..`, which come from options such as `-I../lib`, so that it is the path that the app
/// knows.
fn tidy(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                tidy.pop();
            }
            part => tidy.push(part),
        }
    }
    tidy
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(count: u64, ways: &[u64]) -> Line {
        Line {
            count,
            ways: ways.to_vec(),
        }
    }

    #[test]
    fn adds_what_several_programs_did() {
        let one = |lines: &[(u32, Line)]| Coverage {
            files: [("/p/a.c".into(), lines.iter().cloned().collect())].into(),
        };
        let mut all = one(&[(1, line(2, &[2, 0])), (2, line(0, &[]))]);
        assert_eq!(
            all.files.values().next().unwrap()[&1].state(),
            State::Partly
        );
        assert_eq!(all.sum().percent(), 50);
        all.add(one(&[(1, line(1, &[0, 1])), (3, line(0, &[]))]));
        let lines = &all.files.values().next().unwrap();
        assert_eq!(lines[&1], line(3, &[2, 1]));
        assert_eq!(lines[&1].state(), State::Reached);
        assert_eq!(lines[&3].state(), State::Missed);
        let sum = all.sum();
        assert_eq!((sum.reached, sum.lines, sum.percent()), (1, 3, 33));
        assert_eq!((sum.ways_taken, sum.ways), (2, 2));
        assert_eq!(Coverage::default().sum().percent(), 100);
    }
}
