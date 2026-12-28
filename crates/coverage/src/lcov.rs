//! Reads the two forms in which `llvm-cov` tells what ran.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{Coverage, Lines, tidy};

/// `is_wanted` chooses the files.
pub fn read(text: &str, is_wanted: &dyn Fn(&Path) -> bool) -> Coverage {
    let mut coverage = Coverage::default();
    let mut file: Option<(PathBuf, Lines)> = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            let path = tidy(Path::new(path));
            file = is_wanted(&path).then(|| (path, Lines::new()));
            continue;
        }
        let Some((_, lines)) = &mut file else {
            continue;
        };
        if let Some((number, count)) = line.strip_prefix("DA:").and_then(two) {
            lines.entry(number).or_default().count = count;
        } else if let Some(way) = line.strip_prefix("BRDA:") {
            // The line, two names of the way, and how often. "-" means that the line
            // never ran.
            let number = way.split(',').next().and_then(|it| it.parse().ok());
            if let Some(number) = number {
                let count = way.rsplit(',').next().and_then(|it| it.parse().ok());
                let line = lines.entry(number).or_default();
                line.ways.push(count.unwrap_or(0));
            }
        } else if line == "end_of_record" {
            coverage.files.extend(file.take());
        }
    }
    coverage
}

#[derive(Deserialize)]
struct Details {
    data: Vec<Program>,
}

#[derive(Deserialize)]
struct Program {
    files: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    filename: PathBuf,
    #[serde(default)]
    branches: Vec<Vec<u64>>,
}

/// The first form has a condition once for each copy of a template, and doesn't say
/// which belong together. `details`, the other form, says where each one is written.
/// But only the first leaves out conditions that nothing can change, such as `while (1)`.
pub fn join_copies(coverage: &mut Coverage, details: &str) {
    let Ok(details) = serde_json::from_str::<Details>(details) else {
        return;
    };
    for file in details.data.into_iter().flat_map(|program| program.files) {
        let Some(lines) = coverage.files.get_mut(&tidy(&file.filename)) else {
            continue;
        };
        let mut places: BTreeMap<[u64; 4], Vec<[u64; 2]>> = BTreeMap::new();
        for branch in &file.branches {
            // Two lines and columns, then how often it was true and false.
            if let [a, b, c, d, yes, no, ..] = branch[..] {
                places.entry([a, b, c, d]).or_default().push([yes, no]);
            }
        }
        for (place, copies) in places.iter().filter(|(_, copies)| copies.len() > 1) {
            let line = u32::try_from(place[0])
                .ok()
                .and_then(|it| lines.get_mut(&it));
            if let Some(line) = line {
                line.ways = joined(&line.ways, copies);
            }
        }
    }
}

fn joined(ways: &[u64], copies: &[[u64; 2]]) -> Vec<u64> {
    let mut conditions: Vec<[u64; 2]> = ways.as_chunks().0.to_vec();
    let mut first: Option<usize> = None;
    for copy in copies {
        let from = first.map_or(0, |first| first + 1);
        let found = conditions[from..].iter().position(|it| it == copy);
        match (first, found) {
            (_, None) => {}
            (None, found) => first = found,
            (Some(first), Some(at)) => {
                let [yes, no] = conditions.remove(from + at);
                conditions[first][0] += yes;
                conditions[first][1] += no;
            }
        }
    }
    conditions.concat()
}

fn two(text: &str) -> Option<(u32, u64)> {
    let mut parts = text.split(',');
    let number = parts.next()?.parse().ok()?;
    Some((number, parts.next()?.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::State;

    #[test]
    fn joins_the_copies_of_a_template() {
        // The second one is another condition of the line, from a macro.
        assert_eq!(joined(&[1, 0, 5, 0, 0, 2], &[[1, 0], [0, 2]]), [1, 2, 5, 0]);
        // One copy is left out, because nothing can change its condition.
        assert_eq!(joined(&[1, 0], &[[0, 0], [1, 0]]), [1, 0]);
    }

    #[test]
    fn reads_lines_and_ways() {
        let text = "SF:/p/a.c\nFN:1,main\nFNDA:1,main\nDA:1,3\nDA:2,0\nBRDA:1,0,0,3\nBRDA:1,0,1,0\nBRDA:2,0,0,-\nLF:2\nend_of_record\nSF:/usr/include/x.h\nDA:1,1\nend_of_record\n";
        let read = read(text, &|path| path.starts_with("/p"));
        assert_eq!(read.files.len(), 1);
        let lines = &read.files[Path::new("/p/a.c")];
        assert_eq!((lines[&1].count, lines[&1].state()), (3, State::Partly));
        assert_eq!((lines[&2].ways.as_slice(), lines.len()), (&[0][..], 2));
    }
}
