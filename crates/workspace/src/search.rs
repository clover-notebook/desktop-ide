//! Finding and replacing text in all files of a project.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use clover_words::t;
use regex::{Regex, RegexBuilder};

/// Bigger files are data rather than something people wrote.
const LARGEST_FILE: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub match_case: bool,
    pub whole_word: bool,
    /// `text` is a regular expression.
    pub pattern: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Counted from 0.
    pub line: usize,
    /// Where the match is in the text, in bytes.
    pub range: Range<usize>,
    /// The line it starts in, and its place inside `preview`.
    pub preview: String,
    pub in_preview: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatches {
    pub path: PathBuf,
    pub matches: Vec<Match>,
}

impl Query {
    pub fn compile(&self) -> Result<Regex, String> {
        let mut pattern = if self.pattern {
            self.text.clone()
        } else {
            regex::escape(&self.text)
        };
        if self.whole_word {
            pattern = format!(r"\b(?:{pattern})\b");
        }
        RegexBuilder::new(&pattern)
            .case_insensitive(!self.match_case)
            .multi_line(true)
            .build()
            .map_err(|error| match error {
                regex::Error::CompiledTooBig(_) => t("This pattern is too large.").to_owned(),
                // The last line of the message says what is wrong.
                error => {
                    let message = error.to_string();
                    let reason = message.lines().last().unwrap_or_default();
                    reason.trim_start_matches("error: ").to_owned()
                }
            })
    }
}

pub fn find(expression: &Regex, text: &str, limit: usize) -> Vec<Match> {
    let mut line = 0;
    let mut counted = 0;
    expression
        .find_iter(text)
        .filter(|found| !found.is_empty())
        .take(limit)
        .map(|found| {
            line += text[counted..found.start()].matches('\n').count();
            counted = found.start();
            let start = text[..found.start()].rfind('\n').map_or(0, |at| at + 1);
            let end = text[found.start()..]
                .find('\n')
                .map_or(text.len(), |at| found.start() + at);
            Match {
                line,
                range: found.range(),
                preview: text[start..end].to_owned(),
                in_preview: found.start() - start..found.end().min(end) - start,
            }
        })
        .collect()
}

/// Searches many files at once with all processor cores. `open` holds the text
/// of files that are open and may not be saved. Set `stop` to end early.
pub fn find_in_files(
    expression: &Regex,
    files: &[PathBuf],
    open: &HashMap<PathBuf, String>,
    limit: usize,
    stop: &AtomicBool,
) -> Vec<FileMatches> {
    let (next, total) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (sender, receiver) = mpsc::channel();
    let threads = thread::available_parallelism()
        .map_or(4, usize::from)
        .min(16);
    thread::scope(|scope| {
        for _ in 0..threads {
            let sender = sender.clone();
            let (next, total) = (&next, &total);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) && total.load(Ordering::Relaxed) < limit {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = files.get(index) else { return };
                    let read;
                    let text = match open.get(path) {
                        Some(text) => text,
                        None => match read_text(path) {
                            Some(text) => {
                                read = text;
                                &read
                            }
                            None => continue,
                        },
                    };
                    let matches = find(expression, text, limit);
                    if !matches.is_empty() {
                        total.fetch_add(matches.len(), Ordering::Relaxed);
                        let _ = sender.send((index, matches));
                    }
                }
            });
        }
    });
    drop(sender);
    let mut found: Vec<_> = receiver.into_iter().collect();
    found.sort_by_key(|(index, _)| *index);
    let mut left = limit;
    found
        .into_iter()
        .filter_map(|(index, mut matches)| {
            matches.truncate(left);
            left -= matches.len();
            let path = files[index].clone();
            (!matches.is_empty()).then_some(FileMatches { path, matches })
        })
        .collect()
}

fn read_text(path: &Path) -> Option<String> {
    if fs::metadata(path).ok()?.len() > LARGEST_FILE {
        return None;
    }
    Some(crate::text::decode(&fs::read(path).ok()?)?.source)
}

/// The text with every match replaced. With a pattern, `$1` stands for its first
/// group.
pub fn replace(expression: &Regex, text: &str, replacement: &str, pattern: bool) -> String {
    if pattern {
        expression.replace_all(text, replacement).into_owned()
    } else {
        expression
            .replace_all(text, regex::NoExpand(replacement))
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str) -> Query {
        Query {
            text: text.into(),
            ..Query::default()
        }
    }

    #[test]
    fn finds_lines_and_places() {
        let found = find(
            &query("INT").compile().unwrap(),
            "int a;\n\n  int é, print;",
            10,
        );
        let places: Vec<_> = found
            .iter()
            .map(|m| (m.line, m.in_preview.clone()))
            .collect();
        assert_eq!(places, [(0, 0..3), (2, 2..5), (2, 12..15)]);
        assert_eq!(found[1].preview, "  int é, print;");
    }

    #[test]
    fn follows_its_options() {
        let count = |query: Query| find(&query.compile().unwrap(), "a.b axb A.B a.bc", 10).len();
        assert_eq!(count(query("a.b")), 3);
        assert_eq!(
            count(Query {
                match_case: true,
                ..query("a.b")
            }),
            2
        );
        assert_eq!(
            count(Query {
                whole_word: true,
                ..query("a.b")
            }),
            2
        );
        assert_eq!(
            count(Query {
                pattern: true,
                ..query("a.b")
            }),
            4
        );
        let broken = Query {
            pattern: true,
            ..query("(")
        }
        .compile()
        .unwrap_err();
        assert_eq!(broken, "unclosed group");
        assert_eq!(
            count(Query {
                pattern: true,
                ..query("x*")
            }),
            1,
            "empty matches are left out"
        );
    }

    #[test]
    fn a_match_can_span_lines() {
        let several = Query {
            pattern: true,
            ..query(r"a\nb")
        };
        let found = find(&several.compile().unwrap(), "xa\nb", 10);
        assert_eq!(
            (found[0].range.clone(), found[0].in_preview.clone()),
            (1..4, 1..2)
        );
    }

    #[test]
    fn searches_open_files_as_they_are_on_screen() {
        let folder = tempfile::tempdir().unwrap();
        let files: Vec<_> = (0..200)
            .map(|number| {
                let path = folder.path().join(format!("{number:03}.c"));
                fs::write(&path, "needle needle").unwrap();
                path
            })
            .collect();
        let open = HashMap::from([(files[0].clone(), "changed".to_owned())]);
        let expression = query("needle").compile().unwrap();
        let stop = AtomicBool::new(false);
        let found = find_in_files(&expression, &files, &open, 10_000, &stop);
        assert_eq!(found.len(), 199);
        assert_eq!(found[0].path, files[1]);
        let some = find_in_files(&expression, &files, &open, 5, &stop);
        assert_eq!(some.iter().map(|file| file.matches.len()).sum::<usize>(), 5);
        stop.store(true, Ordering::Relaxed);
        assert!(find_in_files(&expression, &files, &open, 5, &stop).is_empty());
    }

    #[test]
    fn replaces_literally_unless_it_is_a_pattern() {
        let plain = query("a").compile().unwrap();
        assert_eq!(replace(&plain, "a-a", "$1", false), "$1-$1");
        let pattern = Query {
            pattern: true,
            ..query(r"(\w)-(\w)")
        }
        .compile()
        .unwrap();
        assert_eq!(replace(&pattern, "x-y", "$2-$1", true), "y-x");
    }
}
