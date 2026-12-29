//! Vim's patterns, turned into those of the `regex` crate, and finding them.

use std::ops::Range;

use clover_words::t;
use regex::{Regex, RegexBuilder};

/// Turns a pattern into a regular expression. Vim's have a backslash before most signs
/// with a meaning, such as `\(a\|b\)\+`, unless the pattern starts with `\v`.
pub fn compile(pattern: &str) -> Result<Regex, String> {
    let mut out = String::new();
    // How many signs work without a backslash: `\V`, `\M`, `\m` and `\v`.
    let mut level = 2;
    let mut ignores_case = false;
    let mut letters = pattern.chars().peekable();
    let mut starts = true;
    while let Some(letter) = letters.next() {
        let started = std::mem::take(&mut starts);
        let (letter, is_escaped) = match letter {
            '\\' => match letters.next() {
                Some(next) => (next, true),
                None => return Err(t("The pattern ends with a backslash").into()),
            },
            _ => (letter, false),
        };
        if is_escaped {
            match letter {
                'v' => {
                    level = 3;
                    starts = started;
                    continue;
                }
                'm' => {
                    level = 2;
                    continue;
                }
                'M' => {
                    level = 1;
                    continue;
                }
                'V' => {
                    level = 0;
                    continue;
                }
                'c' => {
                    ignores_case = true;
                    starts = started;
                    continue;
                }
                'C' => {
                    ignores_case = false;
                    continue;
                }
                _ => {}
            }
        }
        // Whether this sign has its special meaning, which starts at some level.
        let is_special = |from: u8| (level >= from) != is_escaped;
        match letter {
            '(' if is_special(3) => {
                out.push('(');
                starts = true;
            }
            '%' if is_special(3) && letters.peek() == Some(&'(') => {
                letters.next();
                out.push_str("(?:");
                starts = true;
            }
            '|' if is_special(3) => {
                out.push('|');
                starts = true;
            }
            ')' if is_special(3) => out.push(')'),
            '+' if is_special(3) => out.push('+'),
            '?' | '=' if is_special(3) => out.push('?'),
            '<' | '>' if is_special(3) => {
                out.push_str(if letter == '<' {
                    r"\b{start}"
                } else {
                    r"\b{end}"
                });
            }
            '{' if is_special(3) => {
                let mut inside = String::new();
                for next in letters.by_ref() {
                    match next {
                        '}' => break,
                        '\\' => {}
                        _ => inside.push(next),
                    }
                }
                let (is_lazy, inside) = match inside.strip_prefix('-') {
                    Some(inside) => (true, inside),
                    None => (false, &*inside),
                };
                match inside {
                    "" => out.push('*'),
                    _ if inside.starts_with(',') => out.push_str(&format!("{{0{inside}}}")),
                    _ => out.push_str(&format!("{{{inside}}}")),
                }
                if is_lazy {
                    out.push('?');
                }
            }
            '*' if is_special(2) && !started => out.push('*'),
            '.' if is_special(2) => out.push_str(r"[^\n]"),
            '[' if is_special(2) => list(&mut letters, &mut out),
            '^' if !is_escaped && started => {
                out.push('^');
                starts = true;
            }
            '$' if !is_escaped && is_end(letters.clone()) => out.push('$'),
            'n' if is_escaped => out.push_str(r"\n"),
            't' if is_escaped => out.push_str(r"\t"),
            'r' if is_escaped => out.push_str(r"\r"),
            'e' if is_escaped => out.push_str(r"\x1b"),
            '1'..='9' if is_escaped => {
                return Err(t!("\\{letter} in a pattern isn't supported", letter));
            }
            '_' if is_escaped => match letters.next() {
                Some('s') => out.push_str(r"[ \t\n]"),
                Some('.') => out.push_str(r"[\s\S]"),
                _ => return Err("\\_ only works with s and . here".into()),
            },
            _ if is_escaped => match class(letter) {
                Some(class) => out.push_str(class),
                None if letter.is_alphanumeric() => {
                    return Err(t!("\\{letter} in a pattern isn't supported", letter));
                }
                None => out.push_str(&regex::escape(&letter.to_string())),
            },
            _ => out.push_str(&regex::escape(&letter.to_string())),
        }
    }
    RegexBuilder::new(&out)
        .multi_line(true)
        .case_insensitive(ignores_case)
        .build()
        .map_err(|_| t!("This isn't a valid pattern: {pattern}", pattern))
}

fn class(letter: char) -> Option<&'static str> {
    Some(match letter {
        's' => r"[ \t]",
        'S' => r"[^ \t\n]",
        'd' => "[0-9]",
        'D' => r"[^0-9\n]",
        'x' => "[0-9A-Fa-f]",
        'X' => r"[^0-9A-Fa-f\n]",
        'o' => "[0-7]",
        'w' => "[0-9A-Za-z_]",
        'W' => r"[^0-9A-Za-z_\n]",
        'h' => "[A-Za-z_]",
        'H' => r"[^A-Za-z_\n]",
        'a' => "[A-Za-z]",
        'A' => r"[^A-Za-z\n]",
        'l' => "[a-z]",
        'L' => r"[^a-z\n]",
        'u' => "[A-Z]",
        'U' => r"[^A-Z\n]",
        'i' | 'k' => r"[\w]",
        _ => return None,
    })
}

/// `$` only means the end of a line at the end of a branch.
fn is_end(mut rest: impl Iterator<Item = char>) -> bool {
    match rest.next() {
        None | Some('|' | ')') => true,
        Some('\\') => matches!(rest.next(), Some('|' | ')' | 'n')),
        _ => false,
    }
}

/// A list of letters such as `[a-z]`. Without its end it is an ordinary sign.
fn list(letters: &mut (impl Iterator<Item = char> + Clone), out: &mut String) {
    let mut inside = String::from("[");
    let mut rest = letters.clone();
    let mut is_first = true;
    while let Some(letter) = rest.next() {
        match letter {
            '^' if is_first && inside == "[" => {
                // Vim's lists never take a line break.
                inside.push_str(r"^\n");
                continue;
            }
            ']' if !is_first => {
                inside.push(']');
                out.push_str(&inside);
                *letters = rest;
                return;
            }
            '[' => {
                let is_class = rest.clone().next() == Some(':');
                inside.push_str(if is_class { "[" } else { r"\[" });
                if is_class {
                    for next in rest.by_ref() {
                        inside.push(next);
                        if next == ']' {
                            break;
                        }
                    }
                }
            }
            '\\' => match rest.next() {
                Some(next @ ('n' | 't' | 'r' | '\\' | ']' | '^' | '-')) => {
                    inside.push('\\');
                    inside.push(next);
                }
                Some(next) => {
                    inside.push_str(r"\\");
                    inside.push(next);
                }
                None => break,
            },
            ']' | '&' | '~' => {
                inside.push('\\');
                inside.push(letter);
            }
            _ => inside.push(letter),
        }
        is_first = false;
    }
    out.push_str(r"\[");
}

/// The next place, from here on or back, and around the end of the file.
pub fn find(text: &str, from: usize, pattern: &Regex, is_back: bool) -> Option<Range<usize>> {
    // The line after the last break isn't one of Vim's.
    let end = text.len() - usize::from(text.ends_with('\n') && text.len() > 1);
    let fits = |found: &regex::Match| found.start() < end || text.len() <= 1;
    if is_back {
        let mut last = None;
        let mut before = None;
        for found in all(text, pattern).filter(fits) {
            if found.start() < from {
                before = Some(found.range());
            }
            last = Some(found.range());
        }
        return before.or(last);
    }
    let next = crate::text::after(text, from);
    let later = (next <= text.len())
        .then(|| starting_after(text, pattern, from).find(|found| fits(found)))
        .flatten();
    later
        .or_else(|| all(text, pattern).find(|found| fits(found)))
        .map(|found| found.range())
}

fn all<'a>(text: &'a str, pattern: &'a Regex) -> impl Iterator<Item = regex::Match<'a>> {
    pattern.find_iter(text)
}

/// Those that start after a place. One that starts before can hide another that
/// overlaps it, so each line is read from its start.
fn starting_after<'a>(
    text: &'a str,
    pattern: &'a Regex,
    from: usize,
) -> impl Iterator<Item = regex::Match<'a>> {
    let mut at = crate::text::line_start(text, from);
    std::iter::from_fn(move || {
        loop {
            if at > text.len() {
                return None;
            }
            let found = pattern.find_at(text, at)?;
            at = match found.end() > found.start() {
                true => found.end(),
                false if found.end() >= text.len() => text.len() + 1,
                false => crate::text::after(text, found.end()),
            };
            if found.start() > from {
                return Some(found);
            }
        }
    })
}

/// What `:s` writes for one place, from its own signs such as `&` and `\1`.
pub fn replacement(with: &str, found: &regex::Captures) -> String {
    #[derive(Clone, Copy, PartialEq)]
    enum Case {
        Same,
        Upper,
        Lower,
    }
    let mut out = String::new();
    let (mut case, mut once) = (Case::Same, Case::Same);
    let mut add = |text: &str, case: Case, once: &mut Case| {
        for letter in text.chars() {
            let now = match std::mem::replace(once, Case::Same) {
                Case::Same => case,
                now => now,
            };
            match now {
                Case::Same => out.push(letter),
                Case::Upper => out.extend(letter.to_uppercase()),
                Case::Lower => out.extend(letter.to_lowercase()),
            }
        }
    };
    let group = |index: usize| found.get(index).map_or("", |part| part.as_str());
    let mut letters = with.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '&' => add(group(0), case, &mut once),
            '\\' => match letters.next() {
                Some(digit @ '0'..='9') => add(group(digit as usize - 48), case, &mut once),
                Some('r' | 'n') => add("\n", case, &mut once),
                Some('t') => add("\t", case, &mut once),
                Some('u') => once = Case::Upper,
                Some('l') => once = Case::Lower,
                Some('U') => case = Case::Upper,
                Some('L') => case = Case::Lower,
                Some('e' | 'E') => (case, once) = (Case::Same, Case::Same),
                Some(other) => add(other.encode_utf8(&mut [0; 4]), case, &mut once),
                None => {}
            },
            _ => add(letter.encode_utf8(&mut [0; 4]), case, &mut once),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_patterns_of_vim() {
        let first = |pattern: &str, text: &str| {
            let found = compile(pattern).unwrap().find(text)?;
            Some(found.as_str().to_owned())
        };
        assert_eq!(first(r"\(ab\)\+", "xababy").as_deref(), Some("abab"));
        assert_eq!(first(r"\v(ab)+", "xababy").as_deref(), Some("abab"));
        assert_eq!(first(r"\<list\>", "lists list").as_deref(), Some("list"));
        assert_eq!(first("a+b?", "aab a+b?").as_deref(), Some("a+b?"));
        assert_eq!(first(r"\V.*", "a .*").as_deref(), Some(".*"));
        assert_eq!(first(r"a\{2,}", "abaaa").as_deref(), Some("aaa"));
        assert_eq!(first(r"\cLIST", "a list").as_deref(), Some("list"));
        assert_eq!(first("^b$", "a\nb\nc").as_deref(), Some("b"));
        assert_eq!(first("*a", "**a").as_deref(), Some("*a"));
        assert_eq!(first("[^a]", "a\nb").as_deref(), Some("b"));
        assert_eq!(first("x[", "x[1]").as_deref(), Some("x["));
        assert_eq!(first(r"arr\[\d\]", "arr[1]").as_deref(), Some("arr[1]"));
        assert!(compile(r"\(a").is_err());
    }

    #[test]
    fn goes_around_the_end() {
        let pattern = compile("a").unwrap();
        let find = |from, back| find("abca\n", from, &pattern, back).map(|it| it.start);
        assert_eq!(find(0, false), Some(3));
        assert_eq!(find(3, false), Some(0));
        assert_eq!(find(3, true), Some(0));
        assert_eq!(find(0, true), Some(3));
    }

    #[test]
    fn writes_what_was_found() {
        let pattern = compile(r"\(\w\+\) \(\w\+\)").unwrap();
        let found = pattern.captures("one two").unwrap();
        assert_eq!(
            replacement(r"\2, \u\1 [&]\r", &found),
            "two, One [one two]\n"
        );
        assert_eq!(replacement(r"\U\1\E-\2", &found), "ONE-two");
        assert_eq!(replacement(r"\&\/", &found), "&/");
    }
}
