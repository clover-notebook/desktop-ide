//! Places in a text. A place is a byte. The place of a line break stands for the end
//! of its line, where Vim's cursor can only be for a moment.

use std::ops::Range;

pub fn char_at(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

/// The place after the character here.
pub fn after(text: &str, at: usize) -> usize {
    at + char_at(text, at).map_or(0, char::len_utf8)
}

/// The place before, or the start.
pub fn before(text: &str, at: usize) -> usize {
    text[..at]
        .chars()
        .next_back()
        .map_or(0, |last| at - last.len_utf8())
}

pub fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |found| found + 1)
}

/// Without the line break.
pub fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |found| at + found)
}

/// The last place where the cursor can rest in this line.
pub fn last_in_line(text: &str, at: usize) -> usize {
    let (start, end) = (line_start(text, at), line_end(text, at));
    if start == end {
        start
    } else {
        before(text, end)
    }
}

pub fn first_letter(text: &str, at: usize) -> usize {
    let start = line_start(text, at);
    let line = &text[start..line_end(text, at)];
    let blank = line.len() - line.trim_start_matches([' ', '\t']).len();
    if blank == line.len() {
        return last_in_line(text, at);
    }
    start + blank
}

pub fn row_of(text: &str, at: usize) -> usize {
    text[..at].bytes().filter(|&byte| byte == b'\n').count()
}

/// The start of a row, counted from 0. Too large a number gives the last one.
pub fn row_start(text: &str, row: usize) -> usize {
    if row == 0 {
        return 0;
    }
    let mut breaks = text.match_indices('\n');
    match breaks.nth(row - 1) {
        Some((at, _)) => at + 1,
        None => line_start(text, text.len()),
    }
}

/// For Vim, a line break at the end of a file ends the last line and starts no other.
pub fn last_row(text: &str) -> usize {
    let rows = row_of(text, text.len());
    if text.ends_with('\n') { rows - 1 } else { rows }
}

/// Whole lines with their breaks, by rows, both included.
pub fn lines(text: &str, first: usize, last: usize) -> Range<usize> {
    let start = row_start(text, first);
    let end = line_end(text, row_start(text, last));
    start..after(text, end)
}

fn width(letter: char, column: usize, tab: usize) -> usize {
    match letter {
        '\t' => tab - column % tab,
        _ => 1,
    }
}

/// Where a place is on the screen, counted from 0.
pub fn column(text: &str, at: usize, tab: usize) -> usize {
    let line = &text[line_start(text, at)..at];
    line.chars()
        .fold(0, |column, letter| column + width(letter, column, tab))
}

/// The place in the line of `at` that covers a column, or the end of the line.
pub fn at_column(text: &str, at: usize, wanted: usize, tab: usize) -> usize {
    let start = line_start(text, at);
    let mut column = 0;
    for (inner, letter) in text[start..line_end(text, at)].char_indices() {
        column += width(letter, column, tab);
        if column > wanted {
            return start + inner;
        }
    }
    line_end(text, at)
}

/// What words are made of: blanks, signs or letters. With `big`, only blanks part them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Sign,
    Word,
}

pub fn class(text: &str, at: usize, big: bool) -> Class {
    match char_at(text, at) {
        None | Some(' ' | '\t' | '\n') => Class::Blank,
        Some(letter) if big || letter.is_alphanumeric() || letter == '_' => Class::Word,
        Some(_) => Class::Sign,
    }
}

pub fn is_empty_line(text: &str, at: usize) -> bool {
    line_start(text, at) == at && line_end(text, at) == at
}

/// The spaces and tabs before the first letter.
pub fn indent(text: &str, at: usize) -> &str {
    let line = &text[line_start(text, at)..line_end(text, at)];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_lines_and_columns() {
        let text = "ab\n\tcé\n";
        assert_eq!(last_row(text), 1);
        assert_eq!(row_start(text, 1), 3);
        assert_eq!(lines(text, 0, 0), 0..3);
        assert_eq!(column(text, 4, 4), 4);
        assert_eq!(at_column(text, 3, 2, 4), 3);
        assert_eq!(at_column(text, 3, 5, 4), 5);
        assert_eq!(last_in_line(text, 4), 5);
        assert_eq!(first_letter(text, 5), 4);
        assert_eq!(before(text, 7), 5);
    }
}
