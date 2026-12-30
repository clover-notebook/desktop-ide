//! Tidying up the layout of code with clang-format, which is part of clangd.
//!
//! A project can describe its style in a file named `.clang-format`. clangd only finds
//! such a file from the place of the code, and has no option for a style of our own. So
//! code without one is shown to it under a name in our data folder, beside our style.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use lsp_types::{Position, TextEdit};

use crate::convert::{self, Lines};

/// How wide lines may get, as in the web IDE.
const WIDEST: usize = 100;

/// The layout for projects that don't describe their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub width: usize,
    /// Indents with tabs, which look `width` wide.
    pub tabs: bool,
}

/// The file that describes the style of this code, if its project has one.
pub fn own_style(file: &Path) -> Option<PathBuf> {
    file.ancestors().skip(1).find_map(|folder| {
        [".clang-format", "_clang-format"]
            .map(|name| folder.join(name))
            .into_iter()
            .find(|file| file.is_file())
    })
}

/// The name under which code gets our style. No such file exists, only its style does.
pub fn stand_in(data: &Path, style: Style, cpp: bool) -> io::Result<PathBuf> {
    let Style { width, tabs } = style;
    let kind = if tabs { "tabs" } else { "spaces" };
    let folder = data.join("format").join(format!("{kind}-{width}"));
    let use_tab = if tabs {
        "ForContinuationAndIndentation"
    } else {
        "Never"
    };
    // Another order of the includes can break C code.
    let words = format!(
        "BasedOnStyle: LLVM\nIndentWidth: {width}\nTabWidth: {width}\nUseTab: {use_tab}\n\
         ColumnLimit: {WIDEST}\nSortIncludes: Never\n"
    );
    let file = folder.join(".clang-format");
    if fs::read_to_string(&file).ok().as_deref() != Some(&words) {
        fs::create_dir_all(&folder)?;
        fs::write(&file, words)?;
    }
    Ok(folder.join(if cpp { "code.cpp" } else { "code.c" }))
}

/// A changed text, and its changed lines from the top to the bottom.
pub fn changed_lines(text: &str, edits: &[TextEdit]) -> (String, Vec<lsp_types::Range>) {
    let lines = Lines::new(text);
    let new = convert::apply(text, edits);
    let mut edits: Vec<_> = edits.iter().collect();
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let (mut found, mut moved) = (Vec::<(u32, u32)>::new(), 0);
    let new_lines = Lines::new(&new);
    for edit in edits {
        let (start, end) = (lines.offset(edit.range.start), lines.offset(edit.range.end));
        let from = start.saturating_add_signed(moved);
        moved += edit.new_text.len() as isize - (end - start) as isize;
        let first = new_lines.position(from).line;
        let last = new_lines
            .position(from + edit.new_text.trim_end().len())
            .line;
        match found.last_mut() {
            Some((_, before)) if first <= *before + 1 => *before = last.max(*before),
            _ => found.push((first, last)),
        }
    }
    let place = |(first, last)| {
        let end = new_lines.line(last).chars().count() as u32;
        lsp_types::Range::new(Position::new(first, 0), Position::new(last, end))
    };
    let found = found.into_iter().map(place).collect();
    (new, found)
}

/// Puts an empty line below a new function that ends right above another one, which
/// clangd leaves out. Takes and gives what [`changed_lines`] says.
pub fn apart(text: String, ranges: Vec<lsp_types::Range>) -> (String, Vec<lsp_types::Range>) {
    let mut lines: Vec<&str> = text.split('\n').collect();
    let mut added = 0;
    let ranges = ranges.into_iter().map(|mut range| {
        range.start.line += added;
        range.end.line += added;
        let mut at = range.start.line as usize + 1;
        // The next function can be a part of the same change.
        while at <= range.end.line as usize && at + 1 < lines.len() {
            let below = lines[at + 1].chars().next();
            if lines[at].trim_end() == "}"
                && below.is_some_and(|letter| letter.is_alphabetic() || letter == '_')
            {
                lines.insert(at + 1, "");
                added += 1;
                if at < range.end.line as usize {
                    range.end.line += 1;
                }
            }
            at += 1;
        }
        range
    });
    let ranges = ranges.collect();
    (lines.join("\n"), ranges)
}

/// The one change that turns the first text into the second.
pub fn difference(before: &str, after: &str) -> TextEdit {
    let same = |(a, b): &(char, char)| a == b;
    let length = |letter: (char, char)| letter.0.len_utf8();
    let start: usize = before
        .chars()
        .zip(after.chars())
        .take_while(same)
        .map(length)
        .sum();
    let ends = before[start..]
        .chars()
        .rev()
        .zip(after[start..].chars().rev());
    let end: usize = ends.take_while(same).map(length).sum();
    let lines = Lines::new(before);
    let range = lsp_types::Range::new(lines.position(start), lines.position(before.len() - end));
    TextEdit::new(range, after[start..after.len() - end].to_owned())
}

/// Where the cursor belongs after only spaces and lines changed: at the same letter.
pub fn same_letter(before: &str, after: &str, cursor: usize) -> usize {
    let (head, tail) = before.split_at(cursor);
    let letters = head.chars().filter(|char| !char.is_whitespace()).count();
    let mut place = after
        .char_indices()
        .filter(|(_, char)| !char.is_whitespace());
    let end = match letters.checked_sub(1) {
        None => 0,
        Some(last) => match place.nth(last) {
            Some((at, char)) => at + char.len_utf8(),
            None => return after.len(),
        },
    };
    let written = head.trim_end();
    if head.len() == written.len() {
        return end;
    }
    let next = after[end..]
        .find(|char: char| !char.is_whitespace())
        .map_or(after.len(), |more| end + more);
    // Right before a letter, or on an empty line that may be gone.
    if tail.starts_with(|char: char| !char.is_whitespace()) {
        return next;
    }
    let lines = head[written.len()..].matches('\n').count();
    let gap = &after[end..next];
    match gap.match_indices('\n').take(lines).last() {
        Some((at, _)) => end + at + 1,
        None => end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_cursor_at_its_letter() {
        let before = "int  é( ){\n\n\nreturn  1 ;}";
        let after = "int é() {\n\n    return 1;\n}\n";
        let place = |words: &str| before.find(words).unwrap();
        let there = |words: &str| after.find(words).unwrap();
        assert_eq!(same_letter(before, after, 0), 0);
        assert_eq!(same_letter(before, after, place("é")), there("é"));
        assert_eq!(same_letter(before, after, place("return")), there("return"));
        assert_eq!(same_letter(before, after, place("turn")), there("turn"));
        // The empty line, and the spaces after a word.
        assert_eq!(
            same_letter(before, after, place("\n\n") + 1),
            there("\n\n") + 1
        );
        assert_eq!(same_letter(before, after, place("  1") + 1), there(" 1"));
        assert_eq!(same_letter(before, after, before.len()), there("\n}") + 2);
        assert_eq!(same_letter("a b", "", 3), 0);
    }

    #[test]
    fn keeps_a_new_function_apart_from_the_next() {
        let new = "void A::a() {\n    b();\n}\nvoid A::c() {\n    d();\n}\n";
        let at = |line| Position::new(line, 0);
        let ranges = vec![
            lsp_types::Range::new(at(0), at(2)),
            lsp_types::Range::new(at(4), at(4)),
        ];
        let (text, moved) = apart(new.to_owned(), ranges.clone());
        assert_eq!(text, new.replacen("}\n", "}\n\n", 1));
        assert_eq!(moved[1], lsp_types::Range::new(at(5), at(5)));
        let whole = vec![lsp_types::Range::new(at(0), at(3))];
        assert_eq!(
            apart(new.to_owned(), whole),
            (text.clone(), vec![lsp_types::Range::new(at(0), at(4))])
        );
        // Once is enough.
        assert_eq!(apart(text.clone(), ranges).0, text);
    }

    #[test]
    fn finds_the_changed_lines() {
        let at = |line, letter| Position::new(line, letter);
        let edit = |start, end, new: &str| {
            TextEdit::new(lsp_types::Range::new(start, end), new.to_owned())
        };
        let text = "é\nb\nc\nd\ne\n";
        let edits = [
            edit(at(4, 0), at(4, 1), "E"),
            edit(at(0, 1), at(0, 1), "1\n2"),
            edit(at(1, 0), at(1, 1), "B"),
        ];
        let (new, lines) = changed_lines(text, &edits);
        assert_eq!(new, "é1\n2\nB\nc\nd\nE\n");
        let lines: Vec<_> = lines
            .iter()
            .map(|it| (it.start.line, it.end.line))
            .collect();
        assert_eq!(lines, [(0, 2), (5, 5)]);
        let only = difference(text, &new);
        assert_eq!(convert::apply(text, &[only]), new);
        assert_eq!(difference("aa", "aaa"), edit(at(0, 2), at(0, 2), "a"));
    }

    #[test]
    fn finds_the_style_of_a_project() {
        let place = tempfile::tempdir().unwrap();
        let code = place.path().join("src/a.c");
        assert_eq!(own_style(&code), None);
        let style = place.path().join(".clang-format");
        fs::write(&style, "BasedOnStyle: GNU\n").unwrap();
        assert_eq!(own_style(&code), Some(style));
    }
}
