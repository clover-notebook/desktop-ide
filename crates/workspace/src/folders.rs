//! Which files of two folders differ.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::files;

/// Larger files are only compared byte by byte.
const LARGEST_TEXT: u64 = 4 << 20;
const PIECE: usize = 64 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difference {
    Changed,
    /// Windows writes line ends in another way. The text is the same.
    LineEnds,
    OnlyFirst,
    OnlySecond,
    /// One of them can't be read.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// From both folders on.
    pub name: PathBuf,
    pub difference: Difference,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compared {
    /// Only the files that differ, in the order of their names.
    pub rows: Vec<Row>,
    pub same: usize,
    /// There were too many files to look at all.
    pub is_cut: bool,
}

/// Leaves out what programs made, such as build folders. Nothing if it was stopped.
pub fn compare(first: &Path, second: &Path, limit: usize, stop: &AtomicBool) -> Option<Compared> {
    let mut all: BTreeMap<PathBuf, (bool, bool)> = BTreeMap::new();
    let mut is_cut = false;
    for (folder, is_first) in [(first, true), (second, false)] {
        let found = files::all(folder, limit);
        is_cut |= found.len() >= limit;
        for path in found {
            let Ok(name) = path.strip_prefix(folder) else {
                continue;
            };
            let sides = all.entry(name.to_owned()).or_default();
            if is_first {
                sides.0 = true;
            } else {
                sides.1 = true;
            }
        }
    }
    let mut compared = Compared {
        is_cut,
        ..Compared::default()
    };
    for (name, sides) in all {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let difference = match sides {
            (_, false) => Difference::OnlyFirst,
            (false, _) => Difference::OnlySecond,
            _ => match differ(&first.join(&name), &second.join(&name)) {
                Ok(None) => {
                    compared.same += 1;
                    continue;
                }
                Ok(Some(difference)) => difference,
                Err(_) => Difference::Unknown,
            },
        };
        compared.rows.push(Row { name, difference });
    }
    // The list of one side ended early, so nobody knows what is missing there.
    if is_cut {
        let is_known = |row: &Row| {
            !matches!(
                row.difference,
                Difference::OnlyFirst | Difference::OnlySecond
            ) || !(first.join(&row.name).exists() && second.join(&row.name).exists())
        };
        compared.rows.retain(is_known);
    }
    Some(compared)
}

fn differ(first: &Path, second: &Path) -> io::Result<Option<Difference>> {
    let sizes = (fs::metadata(first)?.len(), fs::metadata(second)?.len());
    if sizes.0 == sizes.1 {
        let same = have_same_bytes(first, second)?;
        return Ok((!same).then_some(Difference::Changed));
    }
    if sizes.0.max(sizes.1) > LARGEST_TEXT {
        return Ok(Some(Difference::Changed));
    }
    let (first, second) = (fs::read(first)?, fs::read(second)?);
    let is_text = !first.contains(&0) && !second.contains(&0);
    Ok(Some(match is_text && lines(&first).eq(lines(&second)) {
        true => Difference::LineEnds,
        false => Difference::Changed,
    }))
}

fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let lines = text.split(|&byte| byte == b'\n');
    lines.map(|line| line.strip_suffix(b"\r").unwrap_or(line))
}

fn have_same_bytes(first: &Path, second: &Path) -> io::Result<bool> {
    let mut first = BufReader::new(File::open(first)?);
    let mut second = BufReader::new(File::open(second)?);
    let (mut one, mut other) = (Vec::with_capacity(PIECE), Vec::with_capacity(PIECE));
    loop {
        one.clear();
        other.clear();
        first.by_ref().take(PIECE as u64).read_to_end(&mut one)?;
        second.by_ref().take(PIECE as u64).read_to_end(&mut other)?;
        if one != other {
            return Ok(false);
        }
        if one.is_empty() {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, name: &str, text: &[u8]) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn finds_what_differs() {
        let root = tempfile::Builder::new()
            .prefix("deux été ")
            .tempdir()
            .unwrap();
        let (one, two) = (root.path().join("one"), root.path().join("two"));
        for (name, first, second) in [
            ("same.c", Some("int a;\n"), Some("int a;\n")),
            ("src/changed.c", Some("int a;\n"), Some("int b;\n")),
            ("src/longer.c", Some("int a;\n"), Some("int a;\nint b;\n")),
            ("ends.c", Some("a\nb\n"), Some("a\r\nb\r\n")),
            ("bytes.bin", Some("\0\na"), Some("\0\r\na")),
            ("gone.c", Some("a"), None),
            ("src/new.c", None, Some("a")),
            ("node_modules/x.js", Some("a"), None),
        ] {
            for (folder, text) in [(&one, first), (&two, second)] {
                if let Some(text) = text {
                    write(folder, name, text.as_bytes());
                }
            }
        }
        let large = vec![7; PIECE * 2 + 5];
        write(&one, "large", &large);
        write(&two, "large", &large);
        let stop = AtomicBool::new(false);
        let compared = compare(&one, &two, 1000, &stop).unwrap();
        let rows: Vec<_> = compared
            .rows
            .iter()
            .map(|row| {
                let name = row.name.to_string_lossy().replace('\\', "/");
                (name, row.difference)
            })
            .collect();
        let expected = [
            ("bytes.bin", Difference::Changed),
            ("ends.c", Difference::LineEnds),
            ("gone.c", Difference::OnlyFirst),
            ("src/changed.c", Difference::Changed),
            ("src/longer.c", Difference::Changed),
            ("src/new.c", Difference::OnlySecond),
        ];
        let expected = expected.map(|(name, difference)| (name.to_owned(), difference));
        assert_eq!(rows, expected);
        assert_eq!((compared.same, compared.is_cut), (2, false));
        assert_eq!(compare(&one, &one, 1000, &stop).unwrap().rows, []);

        stop.store(true, Ordering::Relaxed);
        assert_eq!(compare(&one, &two, 1000, &stop), None);
    }

    #[test]
    fn says_nothing_wrong_about_files_that_it_did_not_reach() {
        let root = tempfile::tempdir().unwrap();
        let (one, two) = (root.path().join("one"), root.path().join("two"));
        for index in 0..9 {
            write(&one, &format!("{index}.c"), b"a");
            write(&two, &format!("{index}.c"), b"a");
        }
        write(&one, "0.a", b"a");
        let compared = compare(&one, &two, 5, &AtomicBool::new(false)).unwrap();
        assert!(compared.is_cut);
        let names: Vec<_> = compared.rows.iter().map(|row| row.name.as_path()).collect();
        assert_eq!(names, [Path::new("0.a")]);
    }
}
