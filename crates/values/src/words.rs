//! Splits code into the few kinds of pieces that values are found by.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Name,
    Number,
    /// With its quotes.
    Text,
    Letter,
    Sign,
}

#[derive(Clone, Debug)]
pub struct Word {
    pub kind: Kind,
    pub range: Range<usize>,
}

/// Everything except spaces and comments.
pub fn split(code: &str) -> Vec<Word> {
    let bytes = code.as_bytes();
    let mut words: Vec<Word> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let rest = &code[at..];
        let byte = bytes[at];
        if byte.is_ascii_whitespace() {
            at += 1;
            continue;
        }
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
            continue;
        }
        if let Some(comment) = rest.strip_prefix("/*") {
            at += comment.find("*/").map_or(rest.len(), |end| end + 4);
            continue;
        }
        let kind = if is_start(byte) {
            at += rest.bytes().take_while(|&it| is_part(it)).count();
            // The `R` of `R"(…)"` and the `L` of `L"…"` belong to the text.
            let has_text = bytes.get(at) == Some(&b'"');
            let name = &code[start..at];
            let is_raw = has_text && matches!(name, "R" | "u8R" | "uR" | "UR" | "LR");
            if let Some(end) = is_raw.then(|| raw(&code[at..])).flatten() {
                at += end;
                Kind::Text
            } else if has_text && matches!(name, "u8" | "u" | "U" | "L") {
                at += quoted(&code[at..], b'"');
                Kind::Text
            } else {
                Kind::Name
            }
        } else if byte.is_ascii_digit()
            || (byte == b'.' && bytes.get(at + 1).is_some_and(u8::is_ascii_digit))
        {
            at += number(rest);
            Kind::Number
        } else if byte == b'"' || byte == b'\'' {
            at += quoted(rest, byte);
            if byte == b'"' {
                Kind::Text
            } else {
                Kind::Letter
            }
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
            Kind::Sign
        };
        words.push(Word {
            kind,
            range: start..at,
        });
    }
    words
}

fn is_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn is_part(byte: u8) -> bool {
    is_start(byte) || byte.is_ascii_digit()
}

/// How long the number at the start is, with its ending. The standard is just as generous.
fn number(code: &str) -> usize {
    let bytes = code.as_bytes();
    let is_hex = code.starts_with("0x") || code.starts_with("0X");
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let before = at.checked_sub(1).map(|at| bytes[at].to_ascii_lowercase());
        let is_power = match before {
            Some(b'e') => !is_hex,
            Some(b'p') => is_hex,
            _ => false,
        };
        let goes_on = is_part(byte)
            || byte == b'.'
            || (byte == b'\'' && bytes.get(at + 1).is_some_and(|&next| is_part(next)))
            || (is_power && matches!(byte, b'+' | b'-'));
        if !goes_on {
            break;
        }
        at += 1;
    }
    at
}

/// Up to the same sign again, or to the end of the line when it is missing.
fn quoted(code: &str, sign: u8) -> usize {
    let bytes = code.as_bytes();
    let mut at = 1;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 1,
            b'\n' => return at,
            _ if byte == sign => return at + 1,
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// `"name(…)name"`
fn raw(code: &str) -> Option<usize> {
    let open = code.find('(')?;
    let end = format!("){}\"", code.get(1..open)?);
    code.find(&end).map(|at| at + end.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_code() {
        let code = "x = 1'000u + 1.5e-3f; // 7\n/* 8 */ puts(\"a \\\" 9\"); 'b' .5 0xEp1 0xE+1";
        let words = split(code);
        let numbers: Vec<_> = words
            .iter()
            .filter(|word| word.kind == Kind::Number)
            .map(|word| &code[word.range.clone()])
            .collect();
        assert_eq!(numbers, ["1'000u", "1.5e-3f", ".5", "0xEp1", "0xE", "1"]);
        let texts: Vec<_> = words
            .iter()
            .filter(|word| matches!(word.kind, Kind::Text | Kind::Letter))
            .map(|word| &code[word.range.clone()])
            .collect();
        assert_eq!(texts, ["\"a \\\" 9\"", "'b'"]);
        let raw = "R\"x(a \" b)x\" + é \"never closed\n1";
        let words: Vec<_> = split(raw)
            .into_iter()
            .map(|word| &raw[word.range])
            .collect();
        assert_eq!(words, ["R\"x(a \" b)x\"", "+", "é", "\"never closed", "1"]);
    }

    #[test]
    fn reads_everything_without_a_panic() {
        for text in ["\"\\", "'", "/*", "R\"(", "é'", "0x", "1'", "\"é\\é"] {
            let words = split(text);
            assert!(
                words
                    .iter()
                    .all(|word| text.get(word.range.clone()).is_some()),
                "{text}"
            );
        }
    }
}
