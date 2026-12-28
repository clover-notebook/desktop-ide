//! Text objects apart from words: brackets, quotes, paragraphs and arguments.

use std::ops::Range;

use crate::text::{
    after, before, first_letter, is_empty_line, last_row, line_end, line_start, row_of, row_start,
};

/// The bracket that belongs to the one here.
pub fn partner(text: &str, at: usize) -> Option<usize> {
    let bracket = text[at..].chars().next()?;
    let (open, close, is_forward) = match bracket {
        '(' => ('(', ')', true),
        '[' => ('[', ']', true),
        '{' => ('{', '}', true),
        ')' => ('(', ')', false),
        ']' => ('[', ']', false),
        '}' => ('{', '}', false),
        _ => return None,
    };
    let mut depth = 0;
    let mut count = |letter: char| {
        if letter == bracket {
            depth += 1;
        } else if letter == open || letter == close {
            depth -= 1;
        }
        depth == 0
    };
    if is_forward {
        let mut letters = text[at..].char_indices();
        letters
            .find(|(_, it)| count(*it))
            .map(|(inner, _)| at + inner)
    } else {
        let mut letters = text[..=at].char_indices().rev();
        letters.find(|(_, it)| count(*it)).map(|(place, _)| place)
    }
}

/// The brackets around a place. On a bracket, those are meant.
pub fn around(text: &str, at: usize, open: char, count: usize) -> Option<(usize, usize)> {
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => '>',
    };
    let mut start = at;
    let here = text[at..].chars().next();
    let mut left = count;
    if here == Some(open) {
        left -= 1;
    }
    let mut depth = 0;
    let mut letters = text[..at].char_indices().rev();
    while left > 0 {
        let (place, letter) = letters.next()?;
        if letter == close {
            depth += 1;
        } else if letter == open {
            if depth == 0 {
                left -= 1;
                start = place;
            } else {
                depth -= 1;
            }
        }
    }
    let mut depth = 0;
    for (inner, letter) in text[start..].char_indices() {
        if letter == open {
            depth += 1;
        } else if letter == close {
            depth -= 1;
            if depth == 0 {
                return Some((start, start + inner));
            }
        }
    }
    None
}

/// `[(` and `])`: the bracket around a place that starts or ends there.
pub fn unmatched(text: &str, at: usize, open: char, is_back: bool, count: usize) -> Option<usize> {
    let close = if open == '(' { ')' } else { '}' };
    let (inner, outer) = if is_back {
        (close, open)
    } else {
        (open, close)
    };
    let mut depth = 0;
    let mut left = count;
    let mut is_it = |letter: char| {
        if letter == inner {
            depth += 1;
        } else if letter == outer {
            if depth == 0 {
                left -= 1;
            } else {
                depth -= 1;
            }
        }
        left == 0
    };
    if is_back {
        let mut letters = text[..at].char_indices().rev();
        letters
            .find(|(_, letter)| is_it(*letter))
            .map(|(place, _)| place)
    } else {
        let start = after(text, at);
        let mut letters = text[start..].char_indices();
        letters
            .find(|(_, letter)| is_it(*letter))
            .map(|(place, _)| start + place)
    }
}

/// The inside of brackets, without the line breaks and the indentation at its ends.
pub fn inside_block(text: &str, open: usize, close: usize) -> Range<usize> {
    let mut start = after(text, open);
    if text[start..].starts_with('\n') {
        start += 1;
    }
    let line = line_start(text, close);
    let is_alone = text[line..close].chars().all(|it| it == ' ' || it == '\t');
    let end = if is_alone && line > start {
        line
    } else {
        close
    };
    start.min(end)..end
}

/// The quotes around a place in its line, or the next ones after it.
pub fn quotes(text: &str, at: usize, quote: char, around: bool) -> Option<Range<usize>> {
    let (from, to) = (line_start(text, at), line_end(text, at));
    let mut places = Vec::new();
    let mut is_escaped = false;
    for (inner, letter) in text[from..to].char_indices() {
        match letter {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            _ if letter == quote => places.push(from + inner),
            _ => {}
        }
    }
    let pair = places.as_chunks().0.iter().find(|[_, end]| *end >= at)?;
    let [start, end] = *pair;
    if !around {
        return Some(start + 1..end);
    }
    let blank = |it: char| it == ' ' || it == '\t';
    let rest = &text[end + 1..to];
    let later = rest.len() - rest.trim_start_matches(blank).len();
    if later > 0 {
        return Some(start..end + 1 + later);
    }
    let earlier = text[from..start].trim_end_matches(blank).len();
    Some(from + earlier..end + 1)
}

/// Whole rows of a paragraph: lines with text, or the empty ones between them.
pub fn paragraph(text: &str, at: usize, count: usize, around: bool) -> Option<(usize, usize)> {
    let last = last_row(text);
    let row = row_of(text, at).min(last);
    let is_blank = |row: usize| {
        let start = row_start(text, row);
        text[start..line_end(text, start)].trim().is_empty()
    };
    let begins_blank = is_blank(row);
    let mut start = row;
    while start > 0 && is_blank(start - 1) == begins_blank {
        start -= 1;
    }
    let skip = |mut end: usize, blank: bool| {
        while end < last && is_blank(end + 1) == blank {
            end += 1;
        }
        end
    };
    // These steps are those of Vim, where a count takes more or less at the ends.
    let mut end = start.checked_sub(1);
    if begins_blank {
        end = Some(skip(start, true));
    }
    let rounds = if !around && begins_blank {
        count - 1
    } else {
        count
    };
    for left in (0..rounds).rev() {
        let next = end.map_or(0, |end| end + 1);
        if next > last {
            return None;
        }
        let takes_blank = !around && is_blank(next);
        let mut now = next.saturating_sub(1);
        if !takes_blank {
            now = skip(next, false);
        }
        if left == 0 && begins_blank && around {
            end = Some(now);
            break;
        }
        if around || takes_blank {
            now = skip(if takes_blank { next } else { now }, true);
        }
        end = Some(now);
    }
    let end = end?;
    if around && !begins_blank && !is_blank(end) {
        // Without empty lines after it, those before it go.
        while start > 0 && is_blank(start - 1) {
            start -= 1;
        }
    }
    Some((start, end))
}

/// An argument of a call or a parameter: the text between two commas of a pair of
/// brackets. `around` takes one comma with it.
pub fn argument(text: &str, at: usize, around: bool) -> Option<Range<usize>> {
    let brackets = ['(', '[', '{'].into_iter();
    let here = text[at..].chars().next();
    // On the bracket itself, what is before or after it is meant.
    let at = if matches!(here, Some('(')) {
        after(text, at)
    } else {
        at
    };
    let (open, close) = brackets
        .filter_map(|open| self::around(text, at, open, 1))
        .filter(|(open, _)| *open < at || matches!(here, Some('(')))
        .max_by_key(|(open, _)| *open)?;
    let mut parts = vec![open];
    let mut depth = 0;
    let mut quote = None;
    let mut skips = false;
    for (inner, letter) in text[open + 1..close].char_indices() {
        if std::mem::take(&mut skips) {
            continue;
        }
        match (letter, quote) {
            ('\\', _) => skips = true,
            (_, Some(sign)) => {
                if letter == sign {
                    quote = None;
                }
            }
            ('"' | '\'', None) => quote = Some(letter),
            ('(' | '[' | '{', None) => depth += 1,
            (')' | ']' | '}', None) => depth -= 1,
            (',', None) if depth == 0 => parts.push(open + 1 + inner),
            _ => {}
        }
    }
    parts.push(close);
    let index = parts.windows(2).position(|pair| at <= pair[1])?;
    let (from, to) = (parts[index] + 1, parts[index + 1]);
    let inside = &text[from..to];
    let start = from + (inside.len() - inside.trim_start().len());
    let end = from + inside.trim_end().len();
    if start >= end {
        return None;
    }
    if !around {
        return Some(start..end);
    }
    if index + 2 < parts.len() {
        // Up to the next one, with the comma and the space after it.
        let rest = &text[to + 1..close];
        return Some(start..to + 1 + rest.len() - rest.trim_start().len());
    }
    if index > 0 {
        return Some(parts[index]..end);
    }
    Some(start..end)
}

/// `}` and `{`: the next empty line. Also says whether the end of the file is meant.
pub fn next_paragraph(text: &str, at: usize, count: usize, is_back: bool) -> Option<(usize, bool)> {
    let last = last_row(text);
    let mut row = row_of(text, at).min(last);
    let is_empty = |row: usize| is_empty_line(text, row_start(text, row));
    for left in (0..count).rev() {
        let mut has_text = false;
        let mut is_first = true;
        loop {
            has_text |= !is_empty(row);
            if !is_first && has_text && is_empty(row) {
                break;
            }
            is_first = false;
            let next = if is_back {
                row.checked_sub(1)
            } else {
                Some(row + 1)
            };
            match next.filter(|next| *next <= last) {
                Some(next) => row = next,
                None if left > 0 => return None,
                None => break,
            }
        }
    }
    let start = row_start(text, row);
    if row == last && !is_back && !is_empty(row) {
        return Some((before(text, line_end(text, start)), true));
    }
    Some((start, false))
}

/// `)` and `(`: the start of the next or the last sentence. A sentence ends with a
/// sign such as a point and a blank after it, or with an empty line.
pub fn next_sentence(text: &str, at: usize, is_back: bool) -> usize {
    let end = text.len() - usize::from(text.ends_with('\n'));
    let starts = |place: usize| {
        if place == 0 {
            return true;
        }
        let here = text[place..].chars().next();
        if is_empty_line(text, place) {
            return !is_empty_line(text, before(text, place));
        }
        if here.is_none_or(char::is_whitespace) {
            return false;
        }
        let earlier = &text[..place];
        let trimmed = earlier.trim_end_matches([' ', '\t', '\n']);
        if trimmed.len() == earlier.len() {
            return false;
        }
        earlier[trimmed.len()..].contains("\n\n")
            || trimmed
                .trim_end_matches([')', ']', '"', '\''])
                .ends_with(['.', '!', '?'])
    };
    let mut place = at;
    loop {
        if is_back {
            if place == 0 {
                return 0;
            }
            place = before(text, place);
        } else {
            place = after(text, place);
            if place >= end {
                return before(text, end).max(line_start(text, end));
            }
        }
        if starts(place) {
            return place;
        }
    }
}

/// `[[` and `]]`: the next line that starts with a brace, where functions begin in C.
pub fn next_section(text: &str, at: usize, is_back: bool, sign: char) -> usize {
    let last = last_row(text);
    let mut row = row_of(text, at).min(last);
    loop {
        if is_back && row == 0 {
            return 0;
        }
        if !is_back && row == last {
            return first_letter(text, row_start(text, last));
        }
        row = if is_back { row - 1 } else { row + 1 };
        let start = row_start(text, row);
        let line = &text[start..line_end(text, start)];
        // Most people write the brace at the end of the line of the function.
        let opens = sign == '{'
            && line.trim_end().ends_with('{')
            && !line.starts_with([' ', '\t', '#', '/', '}']);
        if line.starts_with(sign) || opens {
            return start;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_arguments() {
        let text = "add(one, two(3, 4), \"a, b\");";
        let of = |at, around| &text[argument(text, at, around).unwrap()];
        assert_eq!(of(5, false), "one");
        assert_eq!(of(5, true), "one, ");
        assert_eq!(of(9, false), "two(3, 4)");
        assert_eq!(of(13, false), "3");
        assert_eq!(of(22, false), "\"a, b\"");
        assert_eq!(of(22, true), ", \"a, b\"");
    }

    #[test]
    fn finds_brackets_and_quotes() {
        let text = "f(a[1], \"x\") {\n  b;\n}\n";
        assert_eq!(partner(text, 1), Some(11));
        assert_eq!(partner(text, 11), Some(1));
        assert_eq!(around(text, 4, '(', 1), Some((1, 11)));
        assert_eq!(around(text, 4, '{', 1), None);
        assert_eq!(quotes(text, 0, '"', false), Some(9..10));
        let (open, close) = around(text, 17, '{', 1).unwrap();
        assert_eq!(&text[inside_block(text, open, close)], "  b;\n");
    }
}
