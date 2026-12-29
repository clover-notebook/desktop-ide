//! How a text file is stored outside the editor. Inside the app its text always
//! uses `\n` and has no byte order mark, so that positions are the same
//! everywhere. This follows `textFormat.ts` of the web IDE.

use clover_words::t;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineEnding {
    #[default]
    Unix,
    Windows,
}

impl LineEnding {
    /// What editors usually call it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Unix => "LF",
            Self::Windows => "CRLF",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoding {
    #[default]
    Utf8,
    /// UTF-8 that starts with a byte order mark.
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Older C sources often hold accents in this single-byte encoding.
    Windows1252,
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1252 => t("Windows-1252"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    pub encoding: Encoding,
    pub line_ending: LineEnding,
    /// The exact text of a file with mixed line endings. It is written back as
    /// long as nobody edited the file.
    original: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub source: String,
    pub format: Format,
}

/// Bytes 0x80 to 0x9F. The five unassigned ones keep their value.
const WINDOWS_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// `None` means that the bytes are not text.
pub fn decode(bytes: &[u8]) -> Option<Text> {
    match bytes {
        [0xef, 0xbb, 0xbf, rest @ ..] => {
            let text = std::str::from_utf8(rest).ok()?;
            return (!text.contains('\0')).then(|| split(text, Encoding::Utf8Bom));
        }
        [0xff, 0xfe, rest @ ..] => return decode_utf16(rest, Encoding::Utf16Le),
        [0xfe, 0xff, rest @ ..] => return decode_utf16(rest, Encoding::Utf16Be),
        _ => {}
    }
    if bytes.contains(&0) {
        return None;
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some(split(text, Encoding::Utf8));
    }
    // Control characters that no text file uses mean that this is not text.
    let unusual = |byte: &u8| matches!(byte, 0x01..=0x08 | 0x0b | 0x0e..=0x19 | 0x1c..=0x1f | 0x7f);
    if bytes.iter().any(unusual) {
        return None;
    }
    let text: String = bytes
        .iter()
        .map(|&byte| match byte {
            0x80..=0x9f => WINDOWS_1252[usize::from(byte - 0x80)],
            _ => char::from(byte),
        })
        .collect();
    Some(split(&text, Encoding::Windows1252))
}

fn decode_utf16(bytes: &[u8], encoding: Encoding) -> Option<Text> {
    let (pairs, []) = bytes.as_chunks::<2>() else {
        return None;
    };
    let units = pairs.iter().map(|&pair| match encoding {
        Encoding::Utf16Be => u16::from_be_bytes(pair),
        _ => u16::from_le_bytes(pair),
    });
    let text: String = char::decode_utf16(units).collect::<Result<_, _>>().ok()?;
    (!text.contains('\0')).then(|| split(&text, encoding))
}

fn unix_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn split(text: &str, encoding: Encoding) -> Text {
    let mut format = Format {
        encoding,
        ..Format::default()
    };
    if !text.contains('\r') {
        return Text {
            source: text.to_owned(),
            format,
        };
    }
    let source = unix_lines(text);
    let windows = text.matches("\r\n").count();
    if windows * 2 >= source.matches('\n').count() {
        format.line_ending = LineEnding::Windows;
    }
    if with_line_ending(&source, format.line_ending) != text {
        format.original = Some(text.to_owned());
    }
    Text { source, format }
}

fn with_line_ending(source: &str, line_ending: LineEnding) -> String {
    match line_ending {
        LineEnding::Unix => source.to_owned(),
        LineEnding::Windows => source.replace('\n', "\r\n"),
    }
}

/// The bytes to store. A character that the encoding lacks turns the file into
/// UTF-8 instead of being lost.
pub fn encode(source: &str, format: &Format) -> Vec<u8> {
    let text = match &format.original {
        Some(original) if unix_lines(original) == source => original.clone(),
        _ => with_line_ending(source, format.line_ending),
    };
    match format.encoding {
        Encoding::Utf8 => text.into_bytes(),
        Encoding::Utf8Bom => [&[0xef, 0xbb, 0xbf], text.as_bytes()].concat(),
        Encoding::Utf16Le => std::iter::once(0xfeff)
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect(),
        Encoding::Utf16Be => std::iter::once(0xfeff)
            .chain(text.encode_utf16())
            .flat_map(u16::to_be_bytes)
            .collect(),
        Encoding::Windows1252 => encode_windows_1252(&text).unwrap_or_else(|| text.into_bytes()),
    }
}

fn encode_windows_1252(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|char| match u32::from(char) {
            code @ (0..0x80 | 0xa0..=0xff) => u8::try_from(code).ok(),
            _ => {
                let index = WINDOWS_1252.iter().position(|&known| known == char)?;
                u8::try_from(0x80 + index).ok()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unchanged(bytes: &[u8]) -> Text {
        let text = decode(bytes).expect("text");
        assert_eq!(encode(&text.source, &text.format), bytes);
        text
    }

    #[test]
    fn keeps_every_format() {
        assert_eq!(unchanged(b"int a;\n").format, Format::default());
        let windows = unchanged(b"a\r\nb\r\n");
        assert_eq!(windows.source, "a\nb\n");
        assert_eq!(windows.format.line_ending, LineEnding::Windows);
        assert_eq!(unchanged(b"\xef\xbb\xbfa\n").source, "a\n");
        assert_eq!(unchanged(b"\xff\xfea\0\r\0\n\0").source, "a\n");
        assert_eq!(unchanged(b"\xfe\xff\0a\0\n").source, "a\n");
        assert_eq!(unchanged(b"// caf\xe9 \x80\n").source, "// café €\n");
        unchanged(b"");
    }

    #[test]
    fn keeps_mixed_line_endings_until_an_edit() {
        let text = unchanged(b"a\r\nb\nc\rd\r\n");
        assert_eq!(text.source, "a\nb\nc\nd\n");
        assert_eq!(encode("a\nb\n", &text.format), b"a\r\nb\r\n");
    }

    #[test]
    fn refuses_what_is_not_text() {
        assert!(decode(b"\x7fELF\x02\x01\x01\0").is_none());
        assert!(decode(b"\x89PNG\r\n\x1a\n\x01\x02").is_none());
        assert!(decode(b"\xff\xfe\x00").is_none());
    }

    #[test]
    fn never_loses_a_character() {
        let text = unchanged(b"\xe9");
        assert_eq!(encode("é 日", &text.format), "é 日".as_bytes());
    }
}
