//! How long a text in quotes is.

use std::ops::Range;

use crate::words::{Kind, split};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub range: Range<usize>,
    /// Without the 0 at the end.
    pub bytes: usize,
    pub letters: usize,
}

/// The text at this place, unless its letters aren't plain bytes.
pub fn at(code: &str, place: usize) -> Option<Text> {
    let word = split(code)
        .into_iter()
        .find(|word| word.kind == Kind::Text && word.range.contains(&place))?;
    let text = &code[word.range.clone()];
    let start = text.find('"')?;
    let (before, quoted) = text.split_at(start);
    let content = match before {
        "" | "u8" => unescaped(quoted.strip_prefix('"')?.strip_suffix('"')?)?,
        "R" | "u8R" => {
            let open = quoted.find('(')?;
            quoted
                .get(open + 1..quoted.rfind(')')?)?
                .as_bytes()
                .to_vec()
        }
        _ => return None,
    };
    let letters = match std::str::from_utf8(&content) {
        Ok(text) => text.chars().count(),
        Err(_) => content.len(),
    };
    Some(Text {
        range: word.range,
        bytes: content.len(),
        letters,
    })
}

fn unescaped(text: &str) -> Option<Vec<u8>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(letter) = rest.chars().next() {
        rest = &rest[letter.len_utf8()..];
        if letter != '\\' {
            found.extend(letter.encode_utf8(&mut [0; 4]).bytes());
            continue;
        }
        let kind = rest.chars().next()?;
        rest = &rest[kind.len_utf8()..];
        let digits = |most: usize, base: u32| {
            let all = rest.chars().take(most);
            all.take_while(|digit| digit.is_digit(base)).count()
        };
        match kind {
            'x' => {
                let count = digits(usize::MAX, 16);
                found.push(u8::from_str_radix(rest.get(..count)?, 16).ok()?);
                rest = &rest[count..];
            }
            'u' | 'U' => {
                let count = if kind == 'u' { 4 } else { 8 };
                let number = u32::from_str_radix(rest.get(..count)?, 16).ok()?;
                found.extend(char::from_u32(number)?.encode_utf8(&mut [0; 4]).bytes());
                rest = &rest[count..];
            }
            '0'..='7' => {
                let count = digits(2, 8);
                let number = format!("{kind}{}", rest.get(..count)?);
                found.push(u8::from_str_radix(&number, 8).ok()?);
                rest = &rest[count..];
            }
            '\n' => {}
            _ => found.push(b'?'),
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(code: &str) -> Option<(usize, usize)> {
        at(code, 3).map(|text| (text.letters, text.bytes))
    }

    #[test]
    fn counts_letters_and_bytes() {
        assert_eq!(count("\"hello\\n\""), Some((6, 6)));
        assert_eq!(count("\"été\""), Some((3, 5)));
        assert_eq!(count("\"\\x41\\101\\0\""), Some((3, 3)));
        assert_eq!(count("\"\\u20ac\""), Some((1, 3)));
        assert_eq!(count("R\"(a\\n)\""), Some((3, 3)));
        assert_eq!(count("L\"wide\""), None);
        assert_eq!(count("\"open"), None);
        assert_eq!(count("\"\\\""), None);
    }
}
