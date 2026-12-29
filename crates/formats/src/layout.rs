//! Lays out JSON as most editors do: every value on a line of its own. All values and
//! comments stay as they are written, and so does an empty line between two of them.

use crate::json::{Problem, Style, Tree};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Start,
    Open,
    Close,
    Comma,
    Colon,
    Value,
    Comment,
    /// Goes on until the end of its line.
    LineComment,
}

struct Piece<'a> {
    part: Part,
    text: &'a str,
    /// How many lines ended before it, since the last piece.
    breaks: usize,
}

/// `indent` is one step, such as two spaces.
pub fn tidy(source: &str, style: Style, indent: &str) -> Result<String, Problem> {
    let tree = Tree::read(source.to_owned(), style)?;
    let source = tree.source();
    let mut text = String::with_capacity(source.len() * 2);
    let mut depth = 0;
    let mut last = Part::Start;
    for piece in pieces(source) {
        if piece.part == Part::Close {
            depth -= 1;
        }
        let is_comment = matches!(piece.part, Part::Comment | Part::LineComment);
        let has_line = match (last, piece.part) {
            (Part::Start, _) | (Part::Open, Part::Close) => false,
            (Part::LineComment, _) => true,
            (_, Part::Comma | Part::Colon) => false,
            (Part::Colon, _) if !is_comment => false,
            (Part::Comment, _) => piece.breaks > 0 || piece.part == Part::Close,
            _ if is_comment => piece.breaks > 0,
            _ => true,
        };
        if has_line {
            let is_apart = piece.breaks > 1 && last != Part::Open && piece.part != Part::Close;
            text += if is_apart { "\n\n" } else { "\n" };
            for _ in 0..depth {
                text += indent;
            }
        } else if last == Part::Colon
            || last == Part::Comment && !matches!(piece.part, Part::Comma | Part::Colon)
            || is_comment && last != Part::Start
        {
            text.push(' ');
        }
        text += piece.text;
        if piece.part == Part::Open {
            depth += 1;
        }
        last = piece.part;
    }
    if source.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

/// Only for a text that was read before, so nothing here can be wrong.
fn pieces(source: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut at = 0;
    let mut breaks = 0;
    while let Some(&first) = source.as_bytes().get(at) {
        let rest = &source[at..];
        let (part, length) = match first {
            b' ' | b'\t' | b'\r' | b'\n' => {
                breaks += usize::from(first == b'\n');
                at += 1;
                continue;
            }
            b'{' | b'[' => (Part::Open, 1),
            b'}' | b']' => (Part::Close, 1),
            b',' => (Part::Comma, 1),
            b':' => (Part::Colon, 1),
            b'"' => (Part::Value, end_of_text(rest)),
            b'/' if rest.starts_with("/*") => (
                Part::Comment,
                rest.find("*/").map_or(rest.len(), |end| end + 2),
            ),
            b'/' => (Part::LineComment, rest.find('\n').unwrap_or(rest.len())),
            _ => {
                let end = rest.find(|sign: char| " \t\r\n,:]}/".contains(sign));
                (Part::Value, end.unwrap_or(rest.len()).max(1))
            }
        };
        let text = rest[..length].trim_end();
        pieces.push(Piece { part, text, breaks });
        breaks = 0;
        at += length;
    }
    pieces
}

fn end_of_text(rest: &str) -> usize {
    let mut is_escaped = false;
    let end = rest.bytes().skip(1).position(|sign| {
        let is_end = sign == b'"' && !is_escaped;
        is_escaped = sign == b'\\' && !is_escaped;
        is_end
    });
    end.map_or(rest.len(), |end| end + 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relaxed(source: &str) -> String {
        let text = tidy(source, Style::Relaxed, "  ").unwrap();
        // Doing it again changes nothing.
        assert_eq!(tidy(&text, Style::Relaxed, "  ").unwrap(), text);
        text
    }

    #[test]
    fn puts_each_value_on_a_line() {
        let source = r#"{"a":[1,2.50,{}],"b\"}":"é, [x]: \\","c":[ ],"d":{"e":null}}"#;
        let wanted = r#"{
  "a": [
    1,
    2.50,
    {}
  ],
  "b\"}": "é, [x]: \\",
  "c": [],
  "d": {
    "e": null
  }
}"#;
        assert_eq!(tidy(source, Style::Strict, "  ").unwrap(), wanted);
        assert_eq!(relaxed(wanted), wanted);
        assert_eq!(tidy("[1]\n", Style::Strict, "\t").unwrap(), "[\n\t1\n]\n");
        assert_eq!(relaxed(" 12 "), "12");
    }

    #[test]
    fn keeps_comments_and_empty_lines() {
        let source = "// First\n{ // here\n\n\"a\":1, // one\n\n\n/* two\n lines */\n\"b\": /* c */ 2, \
                      \"c\": [1 // last\n, 2,],\n// end\n}\n// After\n";
        let wanted = "// First\n{ // here\n\n  \"a\": 1, // one\n\n  /* two\n lines */\n  \"b\": /* c */ 2,\n  \
                      \"c\": [\n    1 // last\n    ,\n    2,\n  ],\n  // end\n}\n// After\n";
        assert_eq!(relaxed(source), wanted);
    }

    #[test]
    fn refuses_what_is_not_right() {
        assert!(tidy("{\"a\" 1}", Style::Strict, "  ").is_err());
        assert!(tidy("[1] // no", Style::Strict, "  ").is_err());
    }
}
