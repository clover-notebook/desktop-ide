//! Cuts C and C++ into the same pieces as the preprocessor.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Name,
    /// Numbers, signs, and everything else that a macro can't be.
    Other,
    /// Text in quotes, also a single letter.
    Quoted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub text: String,
    /// Whether something separates it from the one before.
    pub has_space: bool,
    /// Where it is in the text.
    pub range: Range<usize>,
}

const SIGNS: [&str; 26] = [
    "%:%:", "<<=", ">>=", "...", "->*", "<=>", "##", "->", "++", "--", "<<", ">>", "<=", ">=",
    "==", "!=", "&&", "||", "*=", "/=", "%=", "+=", "-=", "&=", "|=", "^=",
];

pub fn read(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let is_word = |at: usize| {
        bytes
            .get(at)
            .is_some_and(|it| it.is_ascii_alphanumeric() || matches!(it, b'_' | b'$' | 0x80..))
    };
    let mut tokens = Vec::new();
    let (mut at, mut has_space) = (0, false);
    while let Some(&byte) = bytes.get(at) {
        let rest = &text[at..];
        if byte.is_ascii_whitespace() {
            (at, has_space) = (at + 1, true);
            continue;
        }
        // A line that goes on in the next one.
        if let Some(end) = ["\\\r\n", "\\\n"].iter().find(|it| rest.starts_with(**it)) {
            (at, has_space) = (at + end.len(), true);
            continue;
        }
        if rest.starts_with("//") {
            (at, has_space) = (at + rest.find('\n').unwrap_or(rest.len()), true);
            continue;
        }
        if let Some(comment) = rest.strip_prefix("/*") {
            let length = comment.find("*/").map_or(rest.len(), |end| end + 4);
            (at, has_space) = (at + length, true);
            continue;
        }
        let start = at;
        let kind;
        if let Some(length) = quoted(rest) {
            (at, kind) = (at + length, Kind::Quoted);
        } else if byte.is_ascii_digit()
            || byte == b'.' && bytes.get(at + 1).is_some_and(u8::is_ascii_digit)
        {
            kind = Kind::Other;
            at += 1;
            loop {
                let is_sign = matches!(bytes.get(at), Some(b'+' | b'-'))
                    && matches!(bytes[at - 1], b'e' | b'E' | b'p' | b'P');
                let is_gap = bytes.get(at) == Some(&b'\'') && is_word(at + 1);
                if !(is_word(at) || is_sign || is_gap || bytes.get(at) == Some(&b'.')) {
                    break;
                }
                at += 1;
            }
        } else if is_word(at) {
            kind = Kind::Name;
            while is_word(at) {
                at += 1;
            }
        } else {
            kind = Kind::Other;
            let sign = SIGNS.iter().find(|sign| rest.starts_with(**sign));
            at += sign.map_or(1, |sign| sign.len());
        }
        tokens.push(Token {
            kind,
            text: text[start..at].to_owned(),
            has_space,
            range: start..at,
        });
        has_space = false;
    }
    tokens
}

/// How long the text in quotes is that starts here, with what can come before it.
fn quoted(text: &str) -> Option<usize> {
    let before = ["u8R", "uR", "UR", "LR", "R", "u8", "u", "U", "L", ""]
        .into_iter()
        .find(|before| {
            text.strip_prefix(before)
                .is_some_and(|rest| rest.starts_with(['"', '\'']))
        })?;
    let rest = &text[before.len()..];
    if before.ends_with('R') && rest.starts_with('"') {
        let open = rest.find('(')?;
        let end = format!("){}\"", &rest[1..open]);
        let length = rest.find(&end).map_or(rest.len(), |at| at + end.len());
        return Some(before.len() + length);
    }
    let quote = rest.chars().next()?;
    let mut is_escaped = false;
    for (at, letter) in rest.char_indices().skip(1) {
        match letter {
            // Not closed. It ends with the line.
            '\n' if !is_escaped => return Some(before.len() + at),
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            _ if letter == quote => return Some(before.len() + at + 1),
            _ => {}
        }
    }
    Some(text.len())
}

/// The bracket that closes the one at `open`.
pub fn closing(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token.text.as_str() {
            "(" => depth += 1,
            ")" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_like_the_preprocessor() {
        let words = |text| {
            let tokens = read(text).into_iter();
            tokens.map(|it| it.text).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(
            words("a+++b->c<<=1.5e-3f /* x */ 0x1'000"),
            "a ++ + b -> c <<= 1.5e-3f 0x1'000"
        );
        assert_eq!(
            words(r#"L"a\"b" 'c' u8R"x(")")x" d"#),
            r#"L"a\"b" 'c' u8R"x(")")x" d"#
        );
        assert_eq!(words("été \\\n + \"open\nb"), "été + \"open b");
        let call = read("f((a), b) )");
        assert_eq!(closing(&call, 1), Some(7));
    }
}
