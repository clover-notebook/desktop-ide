//! Comments that say what is left to do. The web IDE has the same tags.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clover_toolchain::language;
use clover_workspace::text;

/// More text than this isn't written by hand.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tag {
    Todo,
    Fixme,
    Bug,
}

impl Tag {
    pub const ALL: [Self; 3] = [Self::Todo, Self::Fixme, Self::Bug];

    pub fn label(self) -> &'static str {
        match self {
            Self::Todo => "TODO",
            Self::Fixme => "FIXME",
            Self::Bug => "BUG",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub tag: Tag,
    /// Counted from 0.
    pub line: usize,
    /// Where the tag is in the text, in bytes.
    pub range: Range<usize>,
    /// What comes after it in the same line.
    pub words: String,
}

/// How a language writes comments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comments {
    C,
    Hash,
}

impl Comments {
    /// For a file by its name, or `None` where nobody writes such comments.
    pub fn of(path: &Path) -> Option<Self> {
        if language::of_source(path).is_some() || language::is_header(path) {
            return Some(Self::C);
        }
        let name = path.file_name()?.to_str()?;
        let builds = [
            "CMakeLists.txt",
            "Makefile",
            "makefile",
            "GNUmakefile",
            "meson.build",
        ];
        let ending = path.extension().unwrap_or_default();
        let is_build = builds.contains(&name) || ending == "cmake" || ending == "mk";
        is_build.then_some(Self::Hash)
    }

    /// All comments of a text, with their signs.
    pub fn ranges(self, text: &str) -> Vec<Range<usize>> {
        match self {
            Self::C => comments_of_c(text),
            Self::Hash => comments_with_hash(text),
        }
    }
}

/// All tags in the comments of a text.
pub fn find(text: &str, comments: Comments) -> Vec<Todo> {
    // Most texts have none, and reading their comments would take longer.
    if tags_in(text).next().is_none() {
        return Vec::new();
    }
    let mut all = Vec::new();
    let (mut line, mut counted) = (0, 0);
    for range in comments.ranges(text) {
        let comment = &text[range.clone()];
        let tags: Vec<_> = tags_in(comment).collect();
        for (index, (tag, found)) in tags.iter().enumerate() {
            let next = tags.get(index + 1).map_or(comment.len(), |it| it.1.start);
            let start = range.start + found.start;
            line += text[counted..start].matches('\n').count();
            counted = start;
            let words = words_after(&comment[found.end..next]);
            // Some write FIXME FIXME FIXME to shout. It is still one thing.
            let before = all.last_mut();
            if let Some(before) = before
                .filter(|it: &&mut Todo| it.words.is_empty() && it.tag == *tag && it.line == line)
            {
                before.range.end = range.start + found.end;
                before.words = words;
                continue;
            }
            all.push(Todo {
                tag: *tag,
                line,
                range: start..range.start + found.end,
                words,
            });
        }
    }
    all
}

fn is_of_word(byte: u8) -> bool {
    // Every byte of a letter such as é is above 127.
    byte.is_ascii_alphanumeric() || byte == b'_' || byte > 127
}

/// Small letters only count with a colon, because "a bug in the driver" isn't one of ours.
fn tags_in(text: &str) -> impl Iterator<Item = (Tag, Range<usize>)> {
    let bytes = text.as_bytes();
    let starts = bytes.iter().enumerate().filter(|(at, byte)| {
        matches!(byte, b'T' | b't' | b'F' | b'f' | b'B' | b'b')
            && (*at == 0 || !is_of_word(bytes[at - 1]))
    });
    starts.filter_map(|(start, _)| {
        let tag = Tag::ALL.into_iter().find(|tag| {
            let end = start + tag.label().len();
            let found = bytes.get(start..end);
            found.is_some_and(|found| found.eq_ignore_ascii_case(tag.label().as_bytes()))
        })?;
        let end = start + tag.label().len();
        let next = bytes.get(end).copied();
        let is_exact = &bytes[start..end] == tag.label().as_bytes();
        let is_tag = match next {
            Some(next) if is_of_word(next) => false,
            Some(b':') => true,
            _ => is_exact,
        };
        is_tag.then_some((tag, start..end))
    })
}

fn words_after(rest: &str) -> String {
    let line = rest.lines().next().unwrap_or_default().trim_start();
    let line = line.strip_prefix([':', '-']).unwrap_or(line).trim();
    line.strip_suffix("*/").unwrap_or(line).trim().to_owned()
}

fn comments_of_c(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut all = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let start = at;
        if rest.starts_with(b"//") {
            // A backslash at the end of a line makes the next one part of it.
            loop {
                at = line_end(bytes, at);
                let line = bytes[start..at].strip_suffix(b"\r");
                if !line.unwrap_or(&bytes[start..at]).ends_with(b"\\") || at == bytes.len() {
                    break;
                }
                at += 1;
            }
            all.push(start..at);
        } else if rest.starts_with(b"/*") {
            at = find_from(text, at + 2, "*/").map_or(bytes.len(), |end| end + 2);
            all.push(start..at);
        } else if rest[0] == b'"' {
            at = match raw_end(text, at) {
                Some(end) => end,
                None => string_end(bytes, at),
            };
        } else if rest[0] == b'\'' && is_prefix(word_before(bytes, at)) {
            // One inside of a number or a word, such as 1'000 or don't, starts nothing.
            at = string_end(bytes, at);
        } else {
            at += 1;
        }
    }
    all
}

fn find_from(text: &str, from: usize, what: &str) -> Option<usize> {
    Some(from + text.get(from..)?.find(what)?)
}

fn line_end(bytes: &[u8], from: usize) -> usize {
    let rest = bytes[from..].iter().position(|&byte| byte == b'\n');
    rest.map_or(bytes.len(), |length| from + length)
}

/// The end of a text or letter in quotes. Without a second quote it ends with its line,
/// as in `#error don't`.
fn string_end(bytes: &[u8], from: usize) -> usize {
    let mut at = from + 1;
    while at < bytes.len() && bytes[at] != b'\n' {
        match bytes[at] {
            b'\\' => at += 2,
            byte if byte == bytes[from] => return at + 1,
            _ => at += 1,
        }
    }
    at.min(bytes.len())
}

fn word_before(bytes: &[u8], at: usize) -> &[u8] {
    let letters = bytes[..at].iter().rev();
    let length = letters.take_while(|&&byte| is_of_word(byte)).count();
    &bytes[at - length..at]
}

/// What can be in front of the quote of a text or letter.
fn is_prefix(word: &[u8]) -> bool {
    matches!(word, b"" | b"L" | b"u" | b"U" | b"u8")
}

/// The end of a raw string of C++, whose quote is at `quote`.
fn raw_end(text: &str, quote: usize) -> Option<usize> {
    let prefix = word_before(text.as_bytes(), quote).strip_suffix(b"R")?;
    if !is_prefix(prefix) {
        return None;
    }
    let open = find_from(text, quote, "(")?;
    let mark = &text[quote + 1..open];
    if mark.len() > 16 || mark.contains([' ', '\\', ')', '\n']) {
        return None;
    }
    let close = format!("){mark}\"");
    Some(find_from(text, open, &close).map_or(text.len(), |end| end + close.len()))
}

fn comments_with_hash(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut all = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'#' => {
                let end = line_end(bytes, at);
                all.push(at..end);
                at = end;
            }
            b'"' => at = string_end(bytes, at),
            b'\\' => at += 2,
            _ => at += 1,
        }
    }
    all
}

/// Reads only files that changed since the last time.
#[derive(Debug, Default)]
pub struct Finder {
    known: HashMap<PathBuf, (SystemTime, u64, Vec<Todo>)>,
}

impl Finder {
    /// What is in these files, in their order. `open` has the texts of files that may not
    /// be saved, and of all cells.
    pub fn find(
        &mut self,
        files: &[PathBuf],
        open: &HashMap<PathBuf, String>,
    ) -> Vec<(PathBuf, Vec<Todo>)> {
        let mut before = std::mem::take(&mut self.known);
        let mut all = Vec::new();
        for path in files {
            let Some(comments) = Comments::of(path) else {
                continue;
            };
            let todos = match open.get(path) {
                Some(text) => find(text, comments),
                None => match self.on_disk(path, comments, before.remove(path)) {
                    Some(todos) => todos,
                    None => continue,
                },
            };
            if !todos.is_empty() {
                all.push((path.clone(), todos));
            }
        }
        all
    }

    fn on_disk(
        &mut self,
        path: &Path,
        comments: Comments,
        known: Option<(SystemTime, u64, Vec<Todo>)>,
    ) -> Option<Vec<Todo>> {
        let about = fs::metadata(path).ok()?;
        if about.len() > MOST_BYTES {
            return None;
        }
        let changed = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let entry = match known {
            Some(entry) if (entry.0, entry.1) == (changed, about.len()) => entry,
            _ => {
                let source = text::decode(&fs::read(path).ok()?)?.source;
                (changed, about.len(), find(&source, comments))
            }
        };
        let todos = entry.2.clone();
        self.known.insert(path.to_owned(), entry);
        Some(todos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, comments: Comments) -> Vec<(&'static str, usize, String)> {
        let all = find(text, comments).into_iter();
        all.map(|todo| {
            let tags = text[todo.range.clone()].split(' ');
            assert!(
                tags.into_iter()
                    .all(|it| it.eq_ignore_ascii_case(todo.tag.label()))
            );
            (todo.tag.label(), todo.line, todo.words)
        })
        .collect()
    }

    fn expect(all: &[(&'static str, usize, &str)]) -> Vec<(&'static str, usize, String)> {
        let all = all.iter();
        all.map(|&(tag, line, words)| (tag, line, words.to_owned()))
            .collect()
    }

    #[test]
    fn finds_tags_in_comments() {
        let text = "// TODO: read é\nint a; /* FIXME - wrong total */\n/*\n * bug: crash\n * TODO(ana) later\n */\n// TODO one FIXME two\r\n//BUG\n\
            // FIXME FIXME FIXME soon";
        let all = [
            ("TODO", 0, "read é"),
            ("FIXME", 1, "wrong total"),
            ("BUG", 3, "crash"),
            ("TODO", 4, "(ana) later"),
            ("TODO", 6, "one"),
            ("FIXME", 6, "two"),
            ("BUG", 7, ""),
            ("FIXME", 8, "soon"),
        ];
        assert_eq!(found(text, Comments::C), expect(&all));
    }

    #[test]
    fn leaves_the_rest_alone() {
        let text = "// Works around a bug in the driver, TODOS and éTODO.\nint TODO = 1'000; // fine\nputs(\"// TODO: no\"); char a = '\"'; puts(\"\\\"// TODO no\");\nchar32_t b = U'\"'; puts(\"// TODO no\");\n";
        assert_eq!(found(text, Comments::C), []);
        let odd = "#error don't // TODO yes\n";
        assert_eq!(found(odd, Comments::C), expect(&[("TODO", 0, "yes")]));
        let raw = "auto a = u8R\"x(\n\" // TODO no )\"\n)x\"; // TODO yes\nBAR\"(\" // TODO too\n";
        let all = [("TODO", 2, "yes"), ("TODO", 3, "too")];
        assert_eq!(found(raw, Comments::C), expect(&all));
        let long = "// a \\\nTODO: goes on\nTODO();";
        assert_eq!(found(long, Comments::C), expect(&[("TODO", 1, "goes on")]));
        for unfinished in ["/* TODO", "\"TODO\\", "// TODO\\", "R\"(TODO", "'TODO"] {
            find(unfinished, Comments::C);
        }
    }

    #[test]
    fn reads_the_files_of_build_tools() {
        let text = "set(A \"# TODO no\") # TODO: more files\n\\# TODO\nproject(TODO)\n";
        let all = [("TODO", 0, "more files")];
        assert_eq!(found(text, Comments::Hash), expect(&all));
        assert_eq!(
            Comments::of(Path::new("a/CMakeLists.txt")),
            Some(Comments::Hash)
        );
        assert_eq!(Comments::of(Path::new("a/list.hpp")), Some(Comments::C));
        assert_eq!(Comments::of(Path::new("notes.md")), None);
    }

    #[test]
    fn looks_through_a_project() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::write(path("a.c"), "// TODO: a\n").unwrap();
        fs::write(path("b.c"), "// TODO: saved\n").unwrap();
        fs::write(path("c.txt"), "// TODO: not code\n").unwrap();
        let files = ["a.c", "b.c", "c.txt", "gone.c"].map(path);
        let open = HashMap::from([(path("b.c"), "\n// BUG: unsaved\n".to_owned())]);
        let mut finder = Finder::default();
        let words = |finder: &mut Finder, open: &HashMap<_, _>| {
            let all = finder.find(&files, open).into_iter();
            all.flat_map(|(_, todos)| todos.into_iter().map(|todo| todo.words))
                .collect::<Vec<_>>()
        };
        assert_eq!(words(&mut finder, &open), ["a", "unsaved"]);
        fs::write(path("a.c"), "// TODO: longer\n").unwrap();
        assert_eq!(words(&mut finder, &HashMap::new()), ["longer", "saved"]);
        assert_eq!(words(&mut finder, &HashMap::new()), ["longer", "saved"]);
    }
}
