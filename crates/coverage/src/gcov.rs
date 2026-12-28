//! Reads the form in which `gcov` tells what ran: one JSON text for each compiled file.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{Coverage, Line, Lines, tidy};

#[derive(Deserialize)]
struct Answer {
    current_working_directory: PathBuf,
    files: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    file: PathBuf,
    lines: Vec<Entry>,
}

/// A line has one for each copy of a template.
#[derive(Deserialize)]
struct Entry {
    line_number: u32,
    count: u64,
    #[serde(default)]
    branches: Vec<Branch>,
}

#[derive(Deserialize)]
struct Branch {
    count: u64,
    throw: bool,
    fallthrough: bool,
}

/// `is_wanted` chooses the files.
pub fn read(text: &str, is_wanted: &dyn Fn(&Path) -> bool) -> Coverage {
    let mut coverage = Coverage::default();
    // A line that isn't JSON is about a file that gcov couldn't read.
    let answers = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Answer>(line).ok());
    for answer in answers {
        for file in answer.files {
            let path = tidy(&answer.current_working_directory.join(file.file));
            if !is_wanted(&path) {
                continue;
            }
            let mut lines = Lines::new();
            for entry in file.lines {
                let line = Line {
                    count: entry.count,
                    ways: ways(&entry.branches),
                };
                lines.entry(entry.line_number).or_default().add(&line);
            }
            coverage.add(Coverage {
                files: [(path, lines)].into(),
            });
        }
    }
    coverage
}

/// GCC also counts whether each call threw an exception, which nobody wrote as a
/// condition. Such a way comes right after the one where nothing was thrown.
fn ways(branches: &[Branch]) -> Vec<u64> {
    let mut ways: Vec<&Branch> = Vec::new();
    for branch in branches {
        if !branch.throw {
            ways.push(branch);
        } else if ways.last().is_some_and(|before| before.fallthrough) {
            ways.pop();
        }
    }
    ways.into_iter().map(|branch| branch.count).collect()
}

/// In C++, GCC also counts conditions that it made itself, such as for the end of a
/// list of objects. Only a line that has one of its own keeps what is known about it.
pub fn leave_out_hidden_ways(lines: &mut Lines, text: &str) {
    let mut written = text.lines();
    let mut next = 1;
    for (&number, line) in lines.iter_mut() {
        let skipped = (number.max(next) - next) as usize;
        next = number + 1;
        if !written.nth(skipped).is_some_and(has_condition) {
            line.ways.clear();
        }
    }
}

fn has_condition(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or_default();
    let is_part = |char: char| char.is_alphanumeric() || char == '_';
    ["&&", "||", "?"].iter().any(|sign| code.contains(sign))
        || code
            .split(|char| !is_part(char))
            .any(|word| WORDS.contains(&word))
}

const WORDS: &[&str] = &[
    "if", "for", "while", "switch", "case", "default", "and", "or",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_conditions_that_someone_wrote() {
        let text = "int a = b ? 1 : 2;\n} // for all\n\n    if (a)\nforward(a);\n";
        let line = Line {
            count: 1,
            ways: vec![1, 0],
        };
        let mut lines: Lines = [1, 2, 4, 5, 9].map(|at| (at, line.clone())).into();
        leave_out_hidden_ways(&mut lines, text);
        let kept = lines.iter().filter(|(_, line)| !line.ways.is_empty());
        assert_eq!(kept.map(|(&at, _)| at).collect::<Vec<_>>(), [1, 4]);
    }

    #[test]
    fn adds_copies_of_templates_and_leaves_out_exceptions() {
        let branch = |count: u64, fallthrough: bool, throw: bool| {
            format!(r#"{{"count":{count},"fallthrough":{fallthrough},"throw":{throw}}}"#)
        };
        let entry = |line: u32, count: u64, branches: &[String]| {
            let branches = branches.join(",");
            format!(
                r#"{{"line_number":{line},"count":{count},"unexecuted_block":true,"branches":[{branches}]}}"#
            )
        };
        let lines = [
            entry(4, 1, &[branch(0, true, false), branch(1, false, false)]),
            entry(4, 2, &[branch(2, true, false), branch(0, false, false)]),
            entry(9, 1, &[branch(1, true, false), branch(0, false, true)]),
        ];
        let text = format!(
            "not JSON\n{{\"current_working_directory\":\"/p/out\",\"files\":[{{\"file\":\"../a.cpp\",\"lines\":[{}]}},{{\"file\":\"/usr/x.h\",\"lines\":[]}}]}}\n",
            lines.join(",")
        );
        let read = read(&text, &|path| path.starts_with("/p"));
        assert_eq!(read.files.len(), 1);
        let lines = &read.files[Path::new("/p/a.cpp")];
        assert_eq!((lines[&4].count, &lines[&4].ways), (3, &vec![2, 1]));
        assert!(lines[&9].ways.is_empty());
    }
}
