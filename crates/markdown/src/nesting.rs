//! Texts with parts inside of parts, thousands of times. Everything that reads or draws
//! Markdown goes one step deeper for each, until the memory for steps is used up, and
//! that ends the whole app. So such a text is found before and shown as it is written.
//!
//! The depth is estimated from the characters, without reading the text for real. It may
//! be too high for odd texts, but never much too low.

use std::borrow::Cow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use markdown::mdast::Node;
use markdown::{ParseOptions, to_mdast};

/// Texts of people stay far below, and the app manages a few hundred.
const DEEPEST: usize = 60;
const MOST_MARKS: usize = 1500;

/// Elements that end by themselves, so that a list of them isn't deep.
const ENDS_ALONE: &[&str] = &[
    "area", "base", "br", "col", "dd", "dt", "embed", "hr", "img", "input", "li", "link", "meta",
    "option", "p", "param", "source", "td", "th", "tr", "track", "wbr",
];

/// The text itself, or a block of code with it if it goes too deep to be drawn.
pub fn shallow(source: &str) -> Cow<'_, str> {
    if is_shallow(source) {
        return Cow::Borrowed(source);
    }
    let longest = source.split(|letter| letter != '`').map(str::len).max();
    let fence = "`".repeat(longest.unwrap_or_default().max(2) + 1);
    Cow::Owned(format!("{fence}text\n{}\n{fence}\n", source.trim_end()))
}

/// Reads a text that can be anyone's.
pub fn read(source: &str, options: &ParseOptions) -> Option<Node> {
    if !is_shallow(source) {
        return None;
    }
    // The package panics for a few texts.
    let node = catch_unwind(AssertUnwindSafe(|| to_mdast(source, options)));
    node.ok()?.ok()
}

fn is_shallow(source: &str) -> bool {
    let mut depth = Depth::default();
    source.lines().all(|line| depth.after(line) <= DEEPEST)
}

struct Fence {
    mark: u8,
    length: usize,
    /// What it is inside of. A line outside of that ends it.
    quotes: usize,
    column: usize,
}

#[derive(Default)]
struct Depth {
    /// Where the lists that are open have their mark and the least column of their text.
    lists: Vec<(usize, usize)>,
    /// The line before had no text.
    was_empty: bool,
    marks: [Marks; 4],
    elements: usize,
    /// In a drawing, elements can end where they start.
    is_drawing: bool,
    fence: Option<Fence>,
    /// Blocks of code that only ended with their list or quote. For the package, what
    /// comes after is inside of them.
    left_open: usize,
}

/// Emphasis with one of its characters, or brackets, in a paragraph.
#[derive(Clone, Copy, Default)]
struct Marks {
    open: usize,
    opened: usize,
    most: usize,
    closed: usize,
}

impl Marks {
    fn open(&mut self, count: usize) {
        self.open += count;
        self.opened += count;
        self.most = self.most.max(self.open);
    }

    fn close(&mut self, count: usize) {
        self.open = self.open.saturating_sub(count);
        self.closed += count;
    }

    /// What nothing closes is only a letter.
    fn depth(self) -> usize {
        // The exact rules of emphasis are longer than those here, so a paragraph that is
        // nearly only emphasis counts too.
        match self.opened.min(self.closed) {
            pairs if pairs > MOST_MARKS => pairs,
            _ => self.most.min(self.closed),
        }
    }
}

/// What stands before the text of a line.
struct Before {
    quotes: usize,
    /// Where the text starts, in the line and as a column.
    at: usize,
    column: usize,
}

impl Depth {
    /// The deepest place of a line.
    fn after(&mut self, line: &str) -> usize {
        let bytes = line.as_bytes();
        if let Some(fence) = &self.fence {
            let before = quotes(bytes, fence.quotes);
            let text = &bytes[before.at..];
            let is_inside =
                before.quotes == fence.quotes && (text.is_empty() || before.column >= fence.column);
            if is_inside {
                let marks = text.iter().take_while(|byte| **byte == fence.mark).count();
                if marks >= fence.length && text[marks..].trim_ascii().is_empty() {
                    self.fence = None;
                }
                return 0;
            }
            self.fence = None;
            self.left_open += 1;
        }
        let before = self.containers(bytes);
        let text = &bytes[before.at..];
        let begins_code = text.starts_with(b"```") || text.starts_with(b"~~~");
        // Other text can go on with a list from the start of the next line.
        if self.was_empty && !text.is_empty() || begins_code {
            self.lists.retain(|(mark, _)| *mark < before.column);
        }
        self.was_empty = text.is_empty();
        let outside = before.quotes + 2 * self.lists.len() + self.left_open;
        if text.is_empty() {
            self.marks = Default::default();
            self.elements = 0;
            return outside;
        }
        if let mark @ (b'`' | b'~') = text[0] {
            let length = text.iter().take_while(|byte| **byte == mark).count();
            if length >= 3 && !(mark == b'`' && text[length..].contains(&mark)) {
                self.fence = Some(Fence {
                    mark,
                    length,
                    quotes: before.quotes,
                    column: self.lists.last().map_or(0, |(_, text)| *text),
                });
                return outside;
            }
        }
        outside + self.inside(text)
    }

    /// Goes past the quotes and lists at the start of a line.
    fn containers(&mut self, line: &[u8]) -> Before {
        // A line only of these is a line across the page.
        let is_rule = [b'-', b'*'].iter().any(|mark| {
            let mut marks = line.iter().filter(|byte| !byte.is_ascii_whitespace());
            marks.clone().count() > 2 && marks.all(|byte| byte == mark)
        });
        let mut before = Before {
            quotes: 0,
            at: 0,
            column: 0,
        };
        loop {
            let found = quotes(&line[before.at..], usize::MAX);
            before.quotes += found.quotes;
            before.at += found.at;
            before.column += found.column;
            let rest = &line[before.at..];
            let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
            let mark = match rest.get(digits) {
                Some(b'-' | b'+' | b'*') if digits == 0 && !is_rule => 1,
                Some(b'.' | b')') if (1..10).contains(&digits) => digits + 1,
                _ => return before,
            };
            if rest
                .get(mark)
                .is_some_and(|byte| !byte.is_ascii_whitespace())
            {
                return before;
            }
            let column = before.column;
            self.lists.retain(|(mark, _)| *mark < column);
            self.lists.push((column, column + mark + 1));
            before.at += mark;
            before.column += mark;
        }
    }

    /// The deepest place of emphasis, brackets and elements in the text of a line.
    fn inside(&mut self, text: &[u8]) -> usize {
        let mut deepest = self.sum();
        let mut at = 0;
        while let Some(&byte) = text.get(at) {
            let run = text[at..].iter().take_while(|it| **it == byte).count();
            let (last, next) = (at.checked_sub(1).map(|at| &text[at]), text.get(at + run));
            match byte {
                b'\\' => at += 2,
                b'`' => at += code(&text[at..], run),
                b'*' | b'_' | b'~' => {
                    let kind = [b'*', b'_', b'~'].iter().position(|it| *it == byte);
                    let marks = &mut self.marks[kind.unwrap_or_default()];
                    let can_open = touches(next, last);
                    let can_close = touches(last, next);
                    if byte == b'_' && [last, next].iter().all(|it| is_letter(*it)) {
                        // Part of a name.
                    } else if can_close && (marks.open > 0 || !can_open) {
                        marks.close(run);
                    } else if can_open {
                        marks.open(run);
                    }
                    at += run;
                }
                b'[' => {
                    self.marks[3].open(run);
                    at += run;
                }
                b']' => {
                    self.marks[3].close(run);
                    at += run;
                }
                b'<' => {
                    at += 1;
                    let is_end = text.get(at) == Some(&b'/');
                    at += usize::from(is_end);
                    let name = text[at..].iter();
                    let length = name
                        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'-')
                        .count();
                    let name = &text[at..at + length];
                    let is_element = name.first().is_some_and(u8::is_ascii_alphabetic)
                        && (text.get(at + length)).is_none_or(|byte| {
                            byte.is_ascii_whitespace() || matches!(byte, b'/' | b'>')
                        })
                        && !(ENDS_ALONE.iter()).any(|it| it.as_bytes().eq_ignore_ascii_case(name));
                    let is = |other: &str| name.eq_ignore_ascii_case(other.as_bytes());
                    if is("svg") || is("foreignObject") {
                        self.is_drawing = is("svg") != is_end;
                    }
                    let mut rest = text[at..].split(|byte| *byte == b'>');
                    let ends_here = rest.next().is_some_and(|it| it.ends_with(b"/"));
                    match (is_element, is_end) {
                        (true, true) => self.elements = self.elements.saturating_sub(1),
                        (true, false) if !(self.is_drawing && ends_here) => self.elements += 1,
                        _ => {}
                    }
                    at += length;
                }
                _ => at += 1,
            }
            deepest = deepest.max(self.sum());
        }
        deepest
    }

    fn sum(&self) -> usize {
        self.marks.iter().map(|marks| marks.depth()).sum::<usize>() + self.elements
    }
}

fn is_letter(byte: Option<&u8>) -> bool {
    byte.is_some_and(|byte| !byte.is_ascii_whitespace() && !byte.is_ascii_punctuation())
}

/// Whether a mark of emphasis belongs to what is on this side of it.
fn touches(here: Option<&u8>, there: Option<&u8>) -> bool {
    is_letter(here) || here.is_some_and(u8::is_ascii_punctuation) && !is_letter(there)
}

/// Goes past at most this many quotes, and the spaces around them.
fn quotes(line: &[u8], most: usize) -> Before {
    let mut before = Before {
        quotes: 0,
        at: 0,
        column: 0,
    };
    for byte in line {
        match byte {
            b'\t' => before.column += 4 - before.column % 4,
            byte if byte.is_ascii_whitespace() => before.column += 1,
            b'>' if before.quotes < most => {
                before.quotes += 1;
                before.column += 1;
            }
            _ => break,
        }
        before.at += 1;
    }
    before
}

/// How long the code is that these backticks begin, or only they without an end.
fn code(text: &[u8], ticks: usize) -> usize {
    let mut at = ticks;
    while at < text.len() {
        let run = text[at..].iter().take_while(|byte| **byte == b'`').count();
        if run == ticks {
            return at + run;
        }
        at += run.max(1);
    }
    ticks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_is_too_deep() {
        let many = 2000;
        let steps = |step: &dyn Fn(usize) -> String| (0..200).map(step).collect::<String>();
        for text in [
            "> ".repeat(many) + "hi",
            ">".repeat(many) + "hi",
            "- ".repeat(many) + "hi",
            "1. ".repeat(many) + "hi",
            "> - ".repeat(many) + "hi",
            steps(&|at| format!("{}- x\n", "  ".repeat(at))),
            steps(&|at| format!("{}- x\n", "> ".repeat(at))),
            "<div>".repeat(many),
            "<DIV\nclass=a>".repeat(many),
            format!("{}a{}", "*".repeat(many), "*".repeat(many)),
            format!("{}a{}", "*a __b ".repeat(many), "__ *".repeat(many)),
            format!("{}a{}", "![".repeat(many), "](b)".repeat(many)),
            "- ```\n".repeat(many),
            // The code ended before, with its list or quote.
            format!("- ```\n\n{}hi", "> ".repeat(many)),
            format!("> ```\n{}", "<div>".repeat(many)),
        ] {
            let start: String = text.chars().take(30).collect();
            assert!(!is_shallow(&text), "{start}");
            assert!(read(&text, &ParseOptions::gfm()).is_none());
            let shown = shallow(&text);
            assert!(is_shallow(&shown), "{start}");
            let root = read(&shown, &ParseOptions::gfm()).unwrap();
            let [Node::Code(code)] = &root.children().unwrap()[..] else {
                panic!("{start} isn't one block of code");
            };
            assert_eq!(code.value, text.trim_end());
        }
    }

    #[test]
    fn leaves_the_texts_of_people() {
        for text in [
            "> > > a quote\n\n- a\n  - b\n    - c\n",
            &"- [x] one of *many*, with `*code` and a [link](a_b_c)\n".repeat(500),
            &"- - - - -\n\n".repeat(100),
            &"<p align=center>\n<img src=a.png><br>\n".repeat(100),
            &"<details>\n<summary>a</summary>\nb\n</details>\n".repeat(100),
            &"int *a, **b; a_name = 2 * 3;\n\n".repeat(100),
            &format!("```cpp\n{}```\n", "#include <vector>\n".repeat(300)),
            &format!("- a\n  ```\n{}  ```\n", "  > > > * *a <b>\n".repeat(300)),
            &format!("~~~\n{}\n", "> ".repeat(300)),
            &"*[ABI]: Application Binary Interface\n".repeat(300),
            &format!("<svg>\n{}</svg>\n", "<path d=\"\"/>\n".repeat(300)),
            &"| *a* | **b** | `c` | <kbd>d</kbd> |\n".repeat(300),
        ] {
            assert_eq!(shallow(text), text);
        }
    }
}
