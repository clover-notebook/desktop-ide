//! The tests that a project lists with `test()`. Meson says how each starts, but not where
//! the project adds it, so that is looked up in the files.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use clover_cmake::listed::Listed;
use clover_toolchain::paths::joined;
use serde::Deserialize;

pub const TESTS: &str = "meson-info/intro-tests.json";

#[derive(Deserialize)]
pub struct Found {
    name: String,
    cmd: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    workdir: Option<String>,
}

/// `files` are those that describe the project, the first one first.
pub fn describe(found: Vec<Found>, place: &Path, files: &[PathBuf]) -> Vec<Listed> {
    let mut calls = Vec::new();
    for file in files {
        let text = fs::read_to_string(file).unwrap_or_default();
        calls.extend(calls_in(&text).into_iter().map(|call| (file, call)));
    }
    let tests = found.into_iter().filter_map(|test| {
        let mut command = test.cmd.into_iter();
        let program = joined(place, &command.next()?);
        let known = place_of(&test.name, &calls);
        let first = || Some((files.first()?.clone(), 1));
        let (file, line) = known.or_else(first)?;
        Some(Listed {
            name: test.name,
            program,
            arguments: command.collect(),
            file,
            line,
            folder: test
                .workdir
                .map_or(place.to_owned(), |folder| joined(place, &folder)),
            environment: test.env.into_iter().collect(),
        })
    });
    tests.collect()
}

#[derive(Debug, PartialEq)]
struct Call {
    line: u32,
    /// The words that the name starts with.
    start: String,
    /// They are all of it. Otherwise it is only known once Meson reads the file.
    is_whole: bool,
}

fn place_of(name: &str, calls: &[(&PathBuf, Call)]) -> Option<(PathBuf, u32)> {
    // Meson doesn't allow a colon in names and writes something else.
    let is_it = |call: &Call| call.is_whole && call.start.replace(':', "_") == name;
    let whole = calls.iter().find(|(_, call)| is_it(call));
    let can_be = |call: &Call| !call.is_whole && name.starts_with(&call.start);
    let parts = calls.iter().filter(|(_, call)| can_be(call));
    let (file, call) = whole.or_else(|| parts.max_by_key(|(_, call)| call.start.len()))?;
    Some(((*file).clone(), call.line))
}

/// The calls of `test` in a file of Meson.
fn calls_in(text: &str) -> Vec<Call> {
    let mut calls = Vec::new();
    let (mut at, mut before) = (0, ' ');
    let line_at = |at: usize| text[..at].matches('\n').count() as u32 + 1;
    while let Some(letter) = text[at..].chars().next() {
        let rest = &text[at..];
        if letter == '#' {
            at += rest.find('\n').unwrap_or(rest.len());
            continue;
        }
        if letter == '\'' {
            at += string(rest).map_or(rest.len(), |(_, length)| length);
            before = '\'';
            continue;
        }
        let is_free = !(before.is_alphanumeric() || ['_', '.'].contains(&before));
        let inside = rest.strip_prefix("test").map(str::trim_start);
        if let Some(inside) = inside.and_then(|rest| rest.strip_prefix('('))
            && is_free
        {
            calls.push(call(inside, line_at(at)));
        }
        before = letter;
        at += letter.len_utf8();
    }
    calls
}

fn call(inside: &str, line: u32) -> Call {
    let mut rest = inside.trim_start();
    // A comment can stand before the name.
    while rest.starts_with('#') {
        rest = rest
            .split_once('\n')
            .map_or("", |(_, rest)| rest)
            .trim_start();
    }
    let is_filled = rest.starts_with("f'");
    let text = rest.strip_prefix('f').filter(|_| is_filled).unwrap_or(rest);
    let Some((name, length)) = string(text) else {
        return Call {
            line,
            start: String::new(),
            is_whole: false,
        };
    };
    let is_alone = text[length..].trim_start().starts_with([',', ')']);
    if is_alone && !is_filled {
        return Call {
            line,
            start: name,
            is_whole: true,
        };
    }
    // `@` stands for what is filled in.
    let start = name.split('@').next().unwrap_or_default().to_owned();
    Call {
        line,
        start,
        is_whole: false,
    }
}

/// A text in quotes at the start, and how long it is with them.
fn string(text: &str) -> Option<(String, usize)> {
    if let Some(inside) = text.strip_prefix("'''") {
        let end = inside.find("'''")?;
        return Some((inside[..end].to_owned(), end + 6));
    }
    let mut value = String::new();
    let mut letters = text.strip_prefix('\'')?.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\'' => return Some((value, at + 2)),
            '\n' => return None,
            '\\' => match letters.next()?.1 {
                letter @ ('\'' | '\\') => value.push(letter),
                letter => value.extend(['\\', letter]),
            },
            _ => value.push(letter),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_where_tests_are_added() {
        let text = "# test('no', x)
note = 'test(1)'
test('it\\'s: deep', a)
foreach level : ['4', '5']
  test('level ' + level, a)
  test(
    # Which one
    f'run @level@', a)
  test('@0@ x'.format(level), a)
endforeach
latest('no', a)
x.test('no', a)
benchmark('no', a)
test('''level 5''', a)
test(name, a)
";
        let calls = calls_in(text);
        let lines: Vec<_> = calls.iter().map(|call| call.line).collect();
        assert_eq!(lines, [3, 5, 6, 9, 14, 15]);
        let file = PathBuf::from("meson.build");
        let calls: Vec<_> = calls.into_iter().map(|call| (&file, call)).collect();
        let line = |name: &str| place_of(name, &calls).unwrap().1;
        assert_eq!(line("it's_ deep"), 3);
        assert_eq!(line("level 4"), 5);
        assert_eq!(line("level 5"), 14);
        assert_eq!(line("run 3"), 6);
        assert!([9, 15].contains(&line("other")));
    }

    #[test]
    fn survives_unfinished_files() {
        for text in ["test(", "test('a", "test(''' a", "# é", "test(f'", "'é\\"] {
            calls_in(text);
        }
    }
}
