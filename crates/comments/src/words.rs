//! Finds the words in a comment or a text that are worth looking up. What could be code,
//! a name or an address is left out, because a mark that is wrong is worse than none.

use std::ops::Range;

/// Commands of Doxygen that have a name after them, or something else that isn't prose.
const WITH_NAME: [&str; 24] = [
    "param",
    "tparam",
    "p",
    "c",
    "a",
    "e",
    "ref",
    "throw",
    "throws",
    "exception",
    "retval",
    "file",
    "class",
    "struct",
    "union",
    "enum",
    "fn",
    "var",
    "def",
    "typedef",
    "namespace",
    "defgroup",
    "ingroup",
    "sa",
];
/// After these, a whole line is about people and other places.
const WHOLE_LINE: [&str; 7] = [
    "author",
    "authors",
    "copyright",
    "license",
    "date",
    "version",
    "see",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub range: Range<usize>,
    /// The first one after a full stop, where a capital letter means nothing.
    pub starts_sentence: bool,
}

/// The words of one comment, or of one part of a text. Places count from the start of
/// `text`, and `start` is added to them.
pub fn of_comment(text: &str, start: usize, all: &mut Vec<Word>) {
    let mut at = 0;
    let mut is_code = false;
    let mut starts_sentence = true;
    for line in text.split_inclusive('\n') {
        let line_start = at;
        at += line.len();
        let (inside, before) = without_signs(line);
        let place = start + line_start + before;
        if inside.is_empty() || inside.starts_with("- ") {
            starts_sentence = true;
        }
        let command = command(inside.trim_start());
        match command {
            Some("code" | "verbatim" | "dot" | "msc" | "startuml" | "f[") => is_code = true,
            Some("endcode" | "endverbatim" | "enddot" | "endmsc" | "enduml" | "f]") => {
                is_code = false;
                continue;
            }
            _ => {}
        }
        if is_code || looks_like_code(inside) || is_about_people(inside, command) {
            starts_sentence = true;
            continue;
        }
        of_line(inside, place, &mut starts_sentence, all);
    }
}

/// A line without what makes it a comment, and how much was before that.
fn without_signs(line: &str) -> (&str, usize) {
    let trimmed = line.trim_start();
    let inside = trimmed.trim_start_matches(['/', '*', '!', '#', '<']);
    let before = line.len() - inside.len();
    let inside = inside.trim_end();
    let inside = inside.strip_suffix("*/").unwrap_or(inside);
    (inside.trim_end_matches(['*', ' ', '\t']), before)
}

/// The name of the command that a text starts with, such as `param` in `@param`.
pub fn command(text: &str) -> Option<&str> {
    let rest = text.strip_prefix(['@', '\\'])?;
    let rest = rest.strip_prefix('\\').unwrap_or(rest);
    let end = rest.find(|letter: char| !letter.is_ascii_alphanumeric());
    let name = &rest[..end.unwrap_or(rest.len())];
    if name == "f" && rest[1..].starts_with(['[', ']']) {
        return Some(&rest[..2]);
    }
    (!name.is_empty()).then_some(name)
}

/// Code that someone took out for a while.
fn looks_like_code(line: &str) -> bool {
    let line = line.trim();
    line.ends_with([';', '{', '}']) || line.starts_with("#include") || line.starts_with("include <")
}

fn is_about_people(line: &str, command: Option<&str>) -> bool {
    let lower = line.trim_start().to_ascii_lowercase();
    command.is_some_and(|it| WHOLE_LINE.contains(&it))
        || ["copyright", "author", "created by", "written by", "spdx-"]
            .iter()
            .any(|start| lower.starts_with(start))
        || lower.contains("(c) ")
}

fn of_line(line: &str, place: usize, starts_sentence: &mut bool, all: &mut Vec<Word>) {
    let mut at = 0;
    let mut in_quotes = false;
    let mut skips_next = false;
    while let Some(found) = line[at..].find(|letter: char| !letter.is_whitespace()) {
        let start = at + found;
        let length = line[start..].find(char::is_whitespace);
        at = length.map_or(line.len(), |length| start + length);
        let chunk = &line[start..at];
        // Between two ` there is code.
        let had_quotes = in_quotes;
        in_quotes ^= chunk.matches('`').count() % 2 == 1;
        if had_quotes || chunk.contains('`') {
            *starts_sentence = false;
            continue;
        }
        if let Some(name) = command(chunk) {
            skips_next = WITH_NAME.contains(&name);
            *starts_sentence = !skips_next || matches!(name, "param" | "tparam" | "retval");
            continue;
        }
        if !std::mem::take(&mut skips_next) {
            of_chunk(chunk, place + start, *starts_sentence, all);
            *starts_sentence = chunk
                .trim_end_matches([')', '"', '*', '_'])
                .ends_with(['.', '!', '?', ':']);
        }
    }
}

const AROUND: [char; 22] = [
    '(', ')', '[', ']', '{', '}', '"', '\'', '“', '”', '‘', '’', '«', '»', ',', '.', ';', ':', '!',
    '?', '*', '…',
];

/// What stands between two spaces.
fn of_chunk(chunk: &str, place: usize, starts_sentence: bool, all: &mut Vec<Word>) {
    // An option such as -ffast-math, or a function.
    let is_option = chunk.starts_with('-') && !chunk.trim_matches('-').is_empty();
    if is_option || chunk.contains("()") {
        return;
    }
    let inside = chunk.trim_start_matches(AROUND);
    let before = chunk.len() - inside.len();
    let inside = inside.trim_end_matches(AROUND);
    let is_prose = |letter: char| letter.is_alphabetic() || matches!(letter, '-' | '\'' | '’');
    if inside.is_empty() || !inside.chars().all(is_prose) {
        return;
    }
    let mut at = 0;
    for part in inside.split_inclusive('-') {
        let word = part.trim_end_matches('-');
        let start = place + before + at;
        at += part.len();
        if is_word(word) {
            all.push(Word {
                range: start..start + word.len(),
                starts_sentence: starts_sentence
                    && all.last().is_none_or(|it| it.range.end < place),
            });
        }
    }
}

/// Short ones, those with capitals inside and those in other scripts aren't looked up.
fn is_word(word: &str) -> bool {
    let mut letters = word.chars();
    letters.next();
    word.chars().count() > 2
        && letters.all(|letter| !letter.is_uppercase())
        && word
            .chars()
            .all(|letter| letter < '\u{250}' || letter == '’')
}

/// The parts of a Markdown text that are prose. `line` tells whether one belongs to them.
pub fn of_markdown(text: &str, all: &mut Vec<Word>) {
    let mut fence: Option<&str> = None;
    let mut at = 0;
    let mut starts_sentence = true;
    for (row, line) in text.split_inclusive('\n').enumerate() {
        let start = at;
        at += line.len();
        let trimmed = line.trim();
        let marks = ["```", "~~~", "$$", "---"];
        if let Some(mark) = fence {
            if trimmed.starts_with(mark) {
                fence = None;
            }
            continue;
        }
        let opens = marks.into_iter().find(|mark| trimmed.starts_with(mark));
        if let Some(mark) = opens.filter(|mark| *mark != "---" || row == 0) {
            // A formula can also end in the line where it starts.
            if mark != "$$" || trimmed.len() < 5 || !trimmed.ends_with("$$") {
                fence = Some(mark);
            }
            continue;
        }
        if trimmed.is_empty() || line.starts_with("    ") || line.starts_with('\t') {
            starts_sentence = true;
            continue;
        }
        if trimmed.starts_with(['#', '-', '*', '|', '>']) {
            starts_sentence = true;
        }
        let line = without_places(line);
        of_line(&line, start, &mut starts_sentence, all);
    }
}

/// A line of Markdown in which addresses, tags and formulas are spaces, so that every
/// other letter keeps its place.
fn without_places(line: &str) -> String {
    let mut line = line.to_owned();
    for (open, close) in [("](", ")"), ("<", ">"), ("$", "$"), ("[^", "]")] {
        let mut from = 0;
        while let Some(start) = line[from..].find(open).map(|at| from + at) {
            let inside = start + open.len();
            let Some(length) = line[inside..].find(close) else {
                break;
            };
            let end = inside + length + close.len();
            line.replace_range(start..end, &" ".repeat(end - start));
            from = end;
        }
    }
    let marks = ['#', '|', '>', '[', '~', '_'];
    line.replace(marks, " ")
}
