//! Finds what someone can open in a line of output: `main.c:12:5`, `main.c(12,5)`,
//! `File "main.py", line 12` and addresses of web pages.

use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    File {
        /// As the program wrote it.
        path: String,
        /// Both count from 1.
        line: Option<u32>,
        column: Option<u32>,
    },
    Web(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub range: Range<usize>,
    pub target: Target,
}

/// A name can have spaces, so several starts are tried, but not all of a long line.
const MOST_STARTS: usize = 24;
const LONGEST: usize = 4096;

/// Closes texts and lists that a name is in.
const AROUND: [char; 12] = ['"', '\'', '`', '<', '>', '(', ')', '[', ']', '{', '}', '|'];

/// What is at this place of the line. `exists` says whether a name is a file.
pub fn at(text: &str, place: usize, exists: impl Fn(&str) -> bool) -> Option<Link> {
    if text.len() > LONGEST || !text.is_char_boundary(place) || place >= text.len() {
        return None;
    }
    web(text, place).or_else(|| file(text, place, exists))
}

fn web(text: &str, place: usize) -> Option<Link> {
    let mut from = 0;
    while let Some(found) = text[from..].find("http") {
        let start = from + found;
        let rest = &text[start..];
        from = start + 4;
        if !rest.starts_with("http://") && !rest.starts_with("https://") {
            continue;
        }
        let ends =
            |sign: char| sign.is_whitespace() || sign.is_control() || "\"'`<>|".contains(sign);
        let mut address = rest.split(ends).next().unwrap_or_default();
        loop {
            // The end of the sentence isn't part of it, but brackets inside are.
            let open = |sign| address.matches(sign).count();
            let is_extra = match address.chars().next_back() {
                Some('.' | ',' | ';' | ':' | '!' | '?') => true,
                Some(')') => open(')') > open('('),
                Some(']') => open(']') > open('['),
                _ => false,
            };
            if !is_extra {
                break;
            }
            address = &address[..address.len() - 1];
        }
        let range = start..start + address.len();
        let has_host = address.split_once("//").is_some_and(|it| !it.1.is_empty());
        if has_host && range.contains(&place) {
            let target = Target::Web(address.to_owned());
            return Some(Link { range, target });
        }
    }
    None
}

/// Digits at the start, and what follows.
fn number(text: &str) -> Option<(u32, &str)> {
    let digits = text.len()
        - text
            .trim_start_matches(|it: char| it.is_ascii_digit())
            .len();
    Some((text[..digits].parse().ok()?, &text[digits..]))
}

/// The line and column behind a name, and where they end.
fn position(rest: &str) -> (Option<u32>, Option<u32>, usize) {
    let end = |left: &str| rest.len() - left.len();
    let after =
        |sign: char, text| -> Option<(u32, &str)> { number(str::strip_prefix(text, sign)?) };
    if let Some((line, left)) = after(':', rest) {
        return match after(':', left) {
            Some((column, left)) => (Some(line), Some(column), end(left)),
            None => (Some(line), None, end(left)),
        };
    }
    if let Some((line, left)) = after('(', rest) {
        let (column, left) = match after(',', left) {
            Some((column, left)) => (Some(column), left),
            None => (None, left),
        };
        if let Some(left) = left.strip_prefix(')') {
            return (Some(line), column, end(left));
        }
    }
    let words = rest.strip_prefix("\", line ");
    if let Some((line, left)) = words.and_then(number) {
        return (Some(line), None, end(left));
    }
    (None, None, 0)
}

/// Asking for such a name tells another computer that someone is here.
fn is_elsewhere(name: &str) -> bool {
    name.starts_with("\\\\") || name.starts_with("//")
}

fn file(text: &str, place: usize, exists: impl Fn(&str) -> bool) -> Option<Link> {
    let is_edge = |sign: char| sign.is_whitespace() || sign.is_control() || AROUND.contains(&sign);
    let ends = |sign: char| is_edge(sign) || ":,;".contains(sign);
    // Every place where a name could start, from the start of the line.
    let mut starts: Vec<usize> = vec![0];
    let signs = text[..place].char_indices();
    starts.extend(
        signs
            .filter(|it| is_edge(it.1) || it.1 == ':')
            .map(|(at, it)| at + it.len_utf8()),
    );
    let from = starts.len().saturating_sub(MOST_STARTS);
    // Every place where one could end, the nearest first. The mouse can also be on the
    // numbers behind it.
    let mut stops: Vec<usize> = Vec::new();
    for (at, sign) in text.char_indices() {
        if ends(sign) {
            stops.push(at);
        }
    }
    stops.push(text.len());
    let near = stops.partition_point(|stop| *stop <= place);
    let stops = &stops[near.saturating_sub(4)..(near + 8).min(stops.len())];
    let mut best: Option<Link> = None;
    for start in &starts[from..] {
        for stop in stops {
            let Some(name) = text.get(*start..*stop) else {
                continue;
            };
            let name = match name.strip_suffix('.') {
                Some(name) if !name.ends_with('.') => name,
                _ => name,
            };
            let is_name = !name.is_empty()
                && name.trim() == name
                && !name.chars().all(|it| it == '.' || it == '/')
                && !is_elsewhere(name);
            if !is_name {
                continue;
            }
            let stop = start + name.len();
            let (line, column, more) = position(&text[stop..]);
            let range = *start..stop + more;
            let is_better = best
                .as_ref()
                .is_none_or(|best| best.range.len() < range.len());
            if range.contains(&place) && is_better && exists(name) {
                best = Some(Link {
                    range,
                    target: Target::File {
                        path: name.to_owned(),
                        line,
                        column,
                    },
                });
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(text: &str, word: &str, files: &[&str]) -> Option<(String, Target)> {
        let link = at(text, text.find(word).unwrap(), |name| files.contains(&name))?;
        Some((text[link.range].to_owned(), link.target))
    }

    fn place(path: &str, line: Option<u32>, column: Option<u32>) -> Target {
        let path = path.to_owned();
        Target::File { path, line, column }
    }

    #[test]
    fn finds_places_in_messages() {
        let files = [
            "src/main.c",
            "/home/a b/c.c",
            r"C:\new code\a.cpp",
            "x.py",
            "notes.txt",
        ];
        let cases = [
            (
                "src/main.c:12:5: error: no",
                "main",
                "src/main.c:12:5",
                place("src/main.c", Some(12), Some(5)),
            ),
            (
                "src/main.c:12:5: error: no",
                "12",
                "src/main.c:12:5",
                place("src/main.c", Some(12), Some(5)),
            ),
            (
                "at src/main.c:7",
                "src",
                "src/main.c:7",
                place("src/main.c", Some(7), None),
            ),
            (
                "In file included from /home/a b/c.c:3:",
                "b/",
                "/home/a b/c.c:3",
                place("/home/a b/c.c", Some(3), None),
            ),
            (
                r"C:\new code\a.cpp(4,9): error",
                "new",
                r"C:\new code\a.cpp(4,9)",
                place(r"C:\new code\a.cpp", Some(4), Some(9)),
            ),
            (
                r"C:\new code\a.cpp:4:9: error",
                "a.cpp",
                r"C:\new code\a.cpp:4:9",
                place(r"C:\new code\a.cpp", Some(4), Some(9)),
            ),
            (
                "  File \"x.py\", line 30, in f",
                "x.py",
                "x.py\", line 30",
                place("x.py", Some(30), None),
            ),
            (
                "wrote notes.txt.",
                "notes",
                "notes.txt",
                place("notes.txt", None, None),
            ),
            (
                "(src/main.c:2)",
                "src",
                "src/main.c:2",
                place("src/main.c", Some(2), None),
            ),
        ];
        for (text, word, shown, target) in cases {
            assert_eq!(
                look(text, word, &files),
                Some((shown.to_owned(), target)),
                "{text}"
            );
        }
        assert_eq!(look("src/other.c:1", "other", &files), None);
        assert_eq!(look("src/main.c:12: error", "error", &files), None);
    }

    #[test]
    fn finds_web_pages() {
        let web = |text, word| look(text, word, &[]).map(|(_, target)| target);
        let page = |address: &str| Some(Target::Web(address.to_owned()));
        assert_eq!(
            web("see https://a.org/b_(c)).", "b_"),
            page("https://a.org/b_(c)")
        );
        assert_eq!(
            web("at http://localhost:80/, now", "local"),
            page("http://localhost:80/")
        );
        assert_eq!(web("see https://a.org, now", "now"), None);
        assert_eq!(web("https:// http", "https"), None);
    }

    #[test]
    fn never_asks_other_computers() {
        for text in [r"\\server\share\a.c:3", "//server/a.c:3"] {
            for at in 0..text.len() {
                super::at(text, at, |name| {
                    assert!(!is_elsewhere(name));
                    false
                });
            }
        }
    }

    #[test]
    fn strange_lines_never_end_it() {
        let text = "é:(9999999999999,1) 日本.c:1:: \u{7}((\"";
        for place in 0..text.len() + 2 {
            at(text, place, |_| true);
        }
    }
}
