//! Finds which brackets belong together, and what is around a selection. It works for
//! unfinished code, and for every language with brackets.

use std::collections::HashMap;
use std::ops::Range;

/// A bracket and the one that closes it, both included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub range: Range<usize>,
    pub open: u8,
}

#[derive(Default)]
struct Read {
    /// The inner ones come before those around them.
    pairs: Vec<Pair>,
    /// Texts in quotes and comments.
    quoted: Vec<Range<usize>>,
}

pub fn closing(open: u8) -> u8 {
    match open {
        b'(' => b')',
        b'[' => b']',
        _ => b'}',
    }
}

pub fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// The end of what starts at `at`, if this is a text in quotes or a comment. `sign`
/// starts a comment in this language.
pub fn end_of_quoted(source: &str, at: usize, sign: &str) -> Option<usize> {
    let bytes = source.as_bytes();
    let rest = &source[at..];
    let line = || rest.find('\n').map_or(source.len(), |end| at + end);
    if !sign.is_empty() && rest.starts_with(sign) {
        return Some(line());
    }
    if sign == "//" && rest.starts_with("/*") {
        return Some(
            rest[2..]
                .find("*/")
                .map_or(source.len(), |end| at + end + 4),
        );
    }
    let quote = bytes[at];
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let before = source[..at]
        .bytes()
        .rev()
        .take_while(|byte| is_word(*byte))
        .count();
    let before = &source[at - before..at];
    if quote == b'\'' && !["", "L", "u", "U", "u8"].contains(&before) {
        // As in 1'000'000, or in an English word.
        return None;
    }
    if quote == b'"' && sign == "//" && before.ends_with('R') {
        let mark = rest[1..].split_once('(').map_or("", |(mark, _)| mark);
        let end = format!("){mark}\"");
        return Some(
            rest.find(&end)
                .map_or(source.len(), |found| at + found + end.len()),
        );
    }
    let mut end = at + 1;
    while end < bytes.len() {
        match bytes[end] {
            b'\\' => end += 1,
            // It was never closed.
            b'\n' => return Some(end),
            byte if byte == quote => return Some(end + 1),
            _ => {}
        }
        end += 1;
    }
    Some(source.len())
}

fn read(source: &str, sign: &str) -> Read {
    let bytes = source.as_bytes();
    let mut read = Read::default();
    let mut open: Vec<usize> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if source.is_char_boundary(at)
            && let Some(end) = end_of_quoted(source, at, sign)
        {
            read.quoted.push(at..end);
            at = end;
            continue;
        }
        match bytes[at] {
            b'(' | b'[' | b'{' => open.push(at),
            byte @ (b')' | b']' | b'}') => {
                let fits = |start: &usize| closing(bytes[*start]) == byte;
                // One that was never closed doesn't confuse those around it. But a brace
                // isn't given up for a wrong parenthesis.
                let found = open.iter().rposition(fits).filter(|place| {
                    byte == b'}' || open[*place..].iter().all(|start| bytes[*start] != b'{')
                });
                if let Some(place) = found {
                    let start = open[place];
                    open.truncate(place);
                    read.pairs.push(Pair {
                        range: start..at + 1,
                        open: bytes[start],
                    });
                }
            }
            _ => {}
        }
        at += 1;
    }
    read
}

/// Where the other bracket is, for the one beside the cursor. Inside of brackets it is
/// the end of the closest ones.
pub fn matching(source: &str, at: usize, sign: &str) -> Option<usize> {
    let pairs = read(source, sign).pairs;
    let beside = |place: usize| {
        pairs.iter().find_map(|Pair { range, .. }| {
            let last = range.end - 1;
            if range.start == place {
                Some(range.end)
            } else {
                (last == place).then_some(range.start)
            }
        })
    };
    beside(at)
        .or_else(|| beside(at.checked_sub(1)?))
        .or_else(|| {
            let around = pairs.iter().filter(|pair| pair.range.contains(&at));
            around.map(|pair| pair.range.end).min()
        })
}

/// The next larger part of the text around a selection: the word, the text in quotes,
/// what is in the brackets, the statement, the block, and in the end everything.
pub fn grow(source: &str, selection: &Range<usize>, sign: &str) -> Range<usize> {
    let read = read(source, sign);
    let mut best = 0..source.len();
    let mut offer = |range: Range<usize>| {
        let is_around = range.start <= selection.start && range.end >= selection.end;
        if is_around && range != *selection && range.len() < best.len() {
            best = range;
        }
    };
    if source[selection.clone()].bytes().all(is_word) {
        offer(word(source, selection));
    }
    for quoted in &read.quoted {
        let text = &source[quoted.clone()];
        if text.starts_with(['"', '\'']) && text.len() > 1 {
            offer(quoted.start + 1..quoted.end - 1);
        } else if quoted == selection {
            let line = trimmed(source, lines(source, selection));
            if line != *selection {
                return line;
            }
        }
        offer(quoted.clone());
    }
    for (inner, is_block) in regions(source, &read) {
        if inner.start > selection.start || inner.end < selection.end {
            continue;
        }
        for part in parts(source, &inner, is_block, &read) {
            offer(part);
        }
        offer(trimmed(source, inner.clone()));
        if inner.start > 0 {
            offer(inner.start - 1..(inner.end + 1).min(source.len()));
        }
    }
    best
}

/// What is inside of each pair, and the whole text.
fn regions<'a>(source: &str, read: &'a Read) -> impl Iterator<Item = (Range<usize>, bool)> + 'a {
    let inner = |pair: &Pair| (pair.range.start + 1..pair.range.end - 1, pair.open == b'{');
    read.pairs
        .iter()
        .map(inner)
        .chain([(0..source.len(), true)])
}

/// The word that a cursor touches.
fn word(source: &str, selection: &Range<usize>) -> Range<usize> {
    let before = source[..selection.start].bytes().rev();
    let after = source[selection.end..].bytes();
    let before = before.take_while(|byte| is_word(*byte)).count();
    let after = after.take_while(|byte| is_word(*byte)).count();
    selection.start - before..selection.end + after
}

fn lines(source: &str, selection: &Range<usize>) -> Range<usize> {
    let start = source[..selection.start].rfind('\n').map_or(0, |at| at + 1);
    let end = source[selection.end..].find('\n');
    start..end.map_or(source.len(), |at| selection.end + at)
}

fn trimmed(source: &str, range: Range<usize>) -> Range<usize> {
    let text = &source[range.clone()];
    let start = range.start + text.len() - text.trim_start().len();
    start..start + text.trim().len()
}

/// The statements of a block, or what commas divide.
fn parts(source: &str, region: &Range<usize>, is_block: bool, read: &Read) -> Vec<Range<usize>> {
    let bytes = source.as_bytes();
    let mut inside: Vec<(Range<usize>, bool)> = read
        .pairs
        .iter()
        .map(|pair| (pair.range.clone(), pair.open == b'{'))
        .chain(read.quoted.iter().map(|range| (range.clone(), false)))
        .filter(|(range, _)| range.start >= region.start && range.end <= region.end)
        .collect();
    inside.sort_by_key(|(range, _)| (range.start, usize::MAX - range.end));
    let mut inside = inside.into_iter().peekable();
    let mut parts = Vec::new();
    let (mut start, mut at) = (region.start, region.start);
    while at < region.end {
        while inside.next_if(|(range, _)| range.start < at).is_some() {}
        if let Some((range, has_braces)) = inside.next_if(|(range, _)| range.start == at) {
            at = range.end;
            if is_block && has_braces && ends_there(&source[at..region.end]) {
                parts.push(trimmed(source, start..at));
                start = at;
            }
            continue;
        }
        let byte = bytes[at];
        at += 1;
        let is_order = byte == b'\n' && {
            let line = source[start..at].trim();
            line.starts_with('#') && !line.ends_with('\\')
        };
        if is_block && (byte == b';' || is_order) {
            parts.push(trimmed(source, start..at));
            start = at;
        } else if !is_block && byte == b',' {
            parts.push(trimmed(source, start..at - 1));
            start = at;
        }
    }
    parts.push(trimmed(source, start..region.end));
    parts.retain(|part| !part.is_empty());
    parts
}

/// Whether a statement ends with its block. It goes on in `if … else`, in
/// `do … while` and in `struct … name;`.
fn ends_there(rest: &str) -> bool {
    let next = rest.trim_start();
    let word: String = next
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    if ["else", "catch"].contains(&word.as_str()) {
        return false;
    }
    let line = rest.split('\n').next().unwrap_or_default().trim_start();
    line.is_empty() || line.starts_with(['}', '/'])
}

/// The lines of everything that has braces, such as functions, classes and loops: the
/// one where it starts, and the one of its last brace. The outer ones come first.
pub fn blocks(source: &str, sign: &str) -> Vec<Range<usize>> {
    blocks_from(source, sign, |_| 0)
}

/// The same from the line that says most about each, such as the one with the name of a
/// function.
pub fn named_blocks(source: &str, sign: &str) -> Vec<Range<usize>> {
    blocks_from(source, sign, telling_part)
}

/// `first` finds the place to start from in the words before a block.
fn blocks_from(source: &str, sign: &str, first: impl Fn(&str) -> usize) -> Vec<Range<usize>> {
    let read = read(source, sign);
    let starts: Vec<usize> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let line_of = |at: usize| starts.partition_point(|start| *start <= at) - 1;
    let mut parts: HashMap<usize, usize> = HashMap::new();
    let pairs = read.pairs.iter().filter(|pair| pair.open != b'{');
    let whole = pairs.map(|pair| &pair.range).chain(&read.quoted);
    parts.extend(whole.map(|range| (range.end, range.start)));
    let braces = read.pairs.iter().filter(|pair| pair.open == b'{');
    let mut found: Vec<Range<usize>> = braces
        .map(|pair| {
            let start = start_of_statement(source, pair.range.start, &parts);
            let start = start + first(&source[start..pair.range.start]);
            line_of(start)..line_of(pair.range.end - 1)
        })
        .filter(|lines| !lines.is_empty())
        .collect();
    found.sort_by_key(|lines| (lines.start, usize::MAX - lines.end));
    // `if (…) {` and what else starts in the same line is one line to show.
    found.dedup_by_key(|lines| lines.start);
    found
}

/// Where the name of a function is in the words before its block. It says more than the
/// `template <…>` or the type that some people write in the line above it.
fn telling_part(words: &str) -> usize {
    let template = words
        .strip_prefix("template")
        .filter(|rest| rest.trim_start().starts_with('<'))
        .and_then(|rest| {
            let end = rest.find('>')? + 1;
            let rest = rest[end..].trim_start();
            Some(words.len() - rest.len())
        });
    let template = template.unwrap_or(0);
    words[template..]
        .find('(')
        .map_or(template, |at| template + at)
}

/// Whether a line ends before a statement without a sign of it: orders of the
/// preprocessor and labels, such as `public:` and `case 1:`.
fn stands_alone(line: &str) -> bool {
    let line = line.trim();
    if line.starts_with('#') {
        return true;
    }
    let code = line.find("//").map_or(line, |at| &line[..at]);
    let code = code.split("/*").next().unwrap_or_default().trim_end();
    let Some(label) = code.strip_suffix(':').map(str::trim_end) else {
        return false;
    };
    let label = label.strip_suffix(" slots").unwrap_or(label);
    label.starts_with("case ") || (!label.is_empty() && label.bytes().all(is_word))
}

/// Where the statement starts whose block starts at `brace`. `parts` has the start of each
/// text, comment and pair of parentheses by its end.
fn start_of_statement(source: &str, brace: usize, parts: &HashMap<usize, usize>) -> usize {
    let bytes = source.as_bytes();
    let (mut at, mut start) = (brace, brace);
    while at > 0 {
        if let Some(before) = parts.get(&at) {
            at = *before;
            // A comment above a function isn't its first line.
            if !matches!(bytes[at], b'/' | b'#') {
                start = at;
            }
            continue;
        }
        at -= 1;
        match bytes[at] {
            b';' | b'{' | b'}' | b'(' | b'[' | b',' => break,
            b'\n' => {
                let line = source[..at].rsplit('\n').next().unwrap_or("");
                if stands_alone(line) {
                    break;
                }
            }
            byte if !byte.is_ascii_whitespace() => start = at,
            _ => {}
        }
    }
    start
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    /// All steps from a cursor to the whole text.
    fn steps<'a>(source: &'a str, before: &str) -> Vec<&'a str> {
        let at = source.find(before).unwrap();
        let mut selection = at..at;
        let mut steps = Vec::new();
        while selection != (0..source.len()) {
            selection = grow(source, &selection, "//");
            steps.push(&source[selection.clone()]);
            assert!(steps.len() < 30, "{steps:?}");
        }
        steps
    }

    #[test]
    fn a_selection_grows() {
        let source = "#include <a.h>\nint é(int a) {\n    if (a > 1) {\n        call(a, \"(é b\", f(2));\n    } else {\n        b();\n    }\n    return 1'000;\n}\n";
        assert_eq!(
            steps(source, "é b\""),
            [
                "é",
                "(é b",
                "\"(é b\"",
                "a, \"(é b\", f(2)",
                "(a, \"(é b\", f(2))",
                "call(a, \"(é b\", f(2));",
                "{\n        call(a, \"(é b\", f(2));\n    }",
                "if (a > 1) {\n        call(a, \"(é b\", f(2));\n    } else {\n        b();\n    }",
                &source[source.find("if (a").unwrap()..source.find("\n}\n").unwrap()],
                &source[source.find("{\n").unwrap()..source.len() - 1],
                &source[source.find("int é").unwrap()..source.len() - 1],
                source.trim(),
                source,
            ]
        );
        assert_eq!(
            steps(source, "2)")[..4],
            ["2", "(2)", "f(2)", "a, \"(é b\", f(2)"]
        );
        assert_eq!(steps("", "").len(), 0);
        assert_eq!(
            steps("int a; // two words\nb", "words")[..3],
            ["words", "// two words", "int a; // two words"]
        );
    }

    #[test]
    fn brackets_belong_together() {
        let source = "f(a[1], \")\", ')') /* } */ { x; // }\n}";
        let at = |text: &str| source.find(text).unwrap();
        assert_eq!(matching(source, 1, "//"), Some(at(" /*")));
        assert_eq!(matching(source, at(" /*"), "//"), Some(1));
        assert_eq!(matching(source, at("{ x"), "//"), Some(source.len()));
        assert_eq!(matching(source, at("x;"), "//"), Some(source.len()));
        assert_eq!(matching(source, 0, "//"), None);
        // Broken code, raw texts and other languages.
        assert_eq!(matching("{ ( }", 0, "//"), Some(5));
        assert_eq!(matching("(R\"x()\")x\")", 0, "//"), Some(11));
        assert_eq!(matching("set(a # )\n)", 3, "#"), Some(11));
        assert_eq!(matching("(\"é", 0, "//"), None);
    }

    #[test]
    fn finds_the_lines_of_blocks() {
        let source = "namespace a\n{\n#define X\n// f\nstatic int\nf(int a,\n  int b) /* { */\n{\n    for (;;) {\n        g({1,\n           2});\n        h();\n    }\n}\n}\n";
        assert_eq!(blocks(source, "//"), [0..14, 4..13, 8..12, 9..10]);
        assert_eq!(named_blocks(source, "//"), [0..14, 5..13, 8..12, 9..10]);
        assert_eq!(
            blocks("int a[] = {\n    1,\n};\nint b[] = {1};\n", "//"),
            std::slice::from_ref(&(0..2))
        );
        assert_eq!(
            blocks("{\n  \"a\": {\n    \"b\": 1\n  }\n}", "//"),
            [0..4, 1..3]
        );
    }

    #[test]
    fn blocks_start_where_their_name_is() {
        let source = "class List : public Base {\npublic: // for all\n    void add(int value) {\n        grow();\n    }\n    template <typename T, int size = 3>\n    T *\n    find(T value)\n    {\n        switch (value) {\n        case 1:\n            while (true) {\n                stop();\n            }\n        }\n    }\n};\n";
        assert_eq!(
            named_blocks(source, "//"),
            [0..16, 2..4, 7..15, 9..14, 11..13]
        );
        // The label isn't a part of what comes after it.
        assert_eq!(blocks(source, "//"), [0..16, 2..4, 5..15, 9..14, 11..13]);
        assert_eq!(
            named_blocks("template <class T>\nstruct A {\n  T a;\n};", "//"),
            std::slice::from_ref(&(1..3))
        );
    }
}
