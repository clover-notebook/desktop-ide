//! What changed in a text since clangd saw it, so that a long one isn't sent again for
//! every letter.

use std::ops::Range;

use clover_language::lsp_types::{Position, Range as Lines, TextDocumentContentChangeEvent};
use gpui_kit::component::input::{Rope, RopeExt};

/// The lines that changed. They are whole ones, so that no letter is cut and it doesn't
/// matter how letters are counted.
pub fn between(before: &Rope, after: &Rope) -> TextDocumentContentChangeEvent {
    let (old, new) = changed(before, after);
    let place = |at| {
        let place = before.offset_to_position(at);
        Position::new(place.line, place.character)
    };
    TextDocumentContentChangeEvent {
        range: Some(Lines::new(place(old.start), place(old.end))),
        range_length: None,
        text: after.slice(new).to_string(),
    }
}

/// The bytes that `before` had and those that `after` has in their place. Both begin and
/// end where a line does.
fn changed(before: &Rope, after: &Rope) -> (Range<usize>, Range<usize>) {
    let same = shared(before.chunks(), after.chunks(), false);
    let start = line_start(before, same);
    let most = before.len().min(after.len()) - start;
    let same = shared(
        before.chunks_at(before.len()).0.reversed(),
        after.chunks_at(after.len()).0.reversed(),
        true,
    )
    .min(most);
    let end = next_line(before, before.len() - same);
    (start..end, start..end + after.len() - before.len())
}

/// The same without what the changed lines have in common.
pub fn changed_bytes(before: &Rope, after: &Rope) -> (Range<usize>, Range<usize>) {
    let (old, new) = changed(before, after);
    let (one, other) = (before.slice(old.clone()), after.slice(new.clone()));
    let (one, other) = (one.to_string(), other.to_string());
    let count = |same: usize, letter: char| same + letter.len_utf8();
    let same = one.chars().zip(other.chars());
    let same = same.take_while(|(a, b)| a == b);
    let start = same.map(|(letter, _)| letter).fold(0, count);
    let (one, other) = (&one[start..], &other[start..]);
    let same = one.chars().rev().zip(other.chars().rev());
    let same = same.take_while(|(a, b)| a == b);
    let end = same.map(|(letter, _)| letter).fold(0, count);
    let inside = |range: Range<usize>| range.start + start..range.end - end;
    (inside(old), inside(new))
}

/// How many bytes are the same, from the start or, with pieces that come from there, from
/// the end.
fn shared<'a>(
    mut one: impl Iterator<Item = &'a str>,
    mut other: impl Iterator<Item = &'a str>,
    from_end: bool,
) -> usize {
    let (mut a, mut b): (&[u8], &[u8]) = (&[], &[]);
    let mut count = 0;
    loop {
        if a.is_empty() {
            let Some(next) = one.next() else { return count };
            a = next.as_bytes();
        } else if b.is_empty() {
            let Some(next) = other.next() else {
                return count;
            };
            b = next.as_bytes();
        } else {
            let most = a.len().min(b.len());
            let is_same = match from_end {
                true => a[a.len() - most..] == b[b.len() - most..],
                false => a[..most] == b[..most],
            };
            if !is_same {
                let same = |(a, b): &(&u8, &u8)| a == b;
                return count
                    + match from_end {
                        true => a.iter().rev().zip(b.iter().rev()).take_while(same).count(),
                        false => a.iter().zip(b).take_while(same).count(),
                    };
            }
            count += most;
            (a, b) = match from_end {
                true => (&a[..a.len() - most], &b[..b.len() - most]),
                false => (&a[most..], &b[most..]),
            };
        }
    }
}

/// The start of the line that has this byte.
fn line_start(text: &Rope, at: usize) -> usize {
    let (mut pieces, mut start) = text.chunks_at(at);
    let here = pieces.next().map(|piece| &piece.as_bytes()[..at - start]);
    let is_break = |&byte: &u8| byte == b'\n';
    if let Some(found) = here.and_then(|here| here.iter().rposition(is_break)) {
        return start + found + 1;
    }
    let mut before = text.chunks_at(start).0.reversed();
    while let Some(piece) = before.next() {
        start -= piece.len();
        if let Some(found) = piece.as_bytes().iter().rposition(is_break) {
            return start + found + 1;
        }
    }
    0
}

/// The start of the first line behind this byte, or the end of the text.
fn next_line(text: &Rope, at: usize) -> usize {
    let (pieces, mut start) = text.chunks_at(at);
    for piece in pieces {
        let from = at.saturating_sub(start);
        let mut bytes = piece.as_bytes()[from..].iter();
        if let Some(found) = bytes.position(|&byte| byte == b'\n') {
            return start + from + found + 1;
        }
        start += piece.len();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    /// What clangd makes of a change.
    fn apply(before: &str, change: &TextDocumentContentChangeEvent) -> String {
        let range = change.range.unwrap();
        let at = |place: Position| {
            let mut lines = before.split_inclusive('\n');
            let start: usize = lines.by_ref().take(place.line as usize).map(str::len).sum();
            let line = before[start..].chars().take(place.character as usize);
            start + line.map(char::len_utf8).sum::<usize>()
        };
        let (start, end) = (at(range.start), at(range.end));
        format!("{}{}{}", &before[..start], change.text, &before[end..])
    }

    #[test]
    fn finds_the_letters_that_changed() {
        let changed = |a: &str, b: &str| changed_bytes(&Rope::from(a), &Rope::from(b));
        assert_eq!(changed("a\nbé;\nc", "a\nbéé;\nc"), (5..5, 5..7));
        assert_eq!(changed("a\nb\nc", "a\nc"), (2..4, 2..2));
        assert_eq!(changed("aa", "a"), (1..2, 1..1));
        assert_eq!(changed("è", "é"), (0..2, 0..2));
        assert_eq!(changed("", "x\n"), (0..0, 0..2));
    }

    #[test]
    fn every_change_leads_to_the_new_text() {
        let texts = [
            "",
            "\n",
            "a",
            "a\n",
            "\n\n",
            "é\nè\n",
            "è\nè\n",
            "a\na\na\n",
            "a\na\n",
            "a\nab\nb",
            "a\nb",
            "ab\nab",
            "x\r\ny\r\n",
            "x\ny\n",
            "日本\n日月\n",
            "日本\n日本",
        ];
        for before in texts {
            for after in texts {
                let change = between(&Rope::from(before), &Rope::from(after));
                assert_eq!(
                    apply(before, &change),
                    after,
                    "{before:?} {after:?} {change:?}"
                );
            }
        }
    }

    #[test]
    fn a_letter_in_a_long_text_sends_its_line() {
        let long: String = (0..50_000)
            .map(|line| format!("int été{line};\n"))
            .collect();
        let before = Rope::from(long.as_str());
        for line in [0, 1, 777, 25_000, 49_999] {
            let at = before.line_start_offset(line);
            let mut after = before.clone();
            after.insert(at + 4, "x");
            let change = between(&before, &after);
            assert_eq!(change.text, format!("int xété{line};\n"));
            assert_eq!(apply(&long, &change), after.to_string());
            let back = between(&after, &before);
            assert_eq!(apply(&after.to_string(), &back), long);
        }
        assert_eq!(between(&before, &before).text, "");
    }
}
