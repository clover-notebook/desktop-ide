//! Any file byte by byte. It is read in parts, so it can be larger than the memory.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

/// How much is read at once for a search.
const PART: u64 = 1024 * 1024;

/// A file on the disk. It isn't kept open: on Windows that could stop a compiler
/// from writing the same file again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bytes {
    path: PathBuf,
    length: u64,
    changed: Option<SystemTime>,
}

impl Bytes {
    pub fn open(path: &Path) -> io::Result<Self> {
        let facts = fs::metadata(path)?;
        Ok(Self {
            path: path.to_owned(),
            length: facts.len(),
            changed: facts.modified().ok(),
        })
    }

    pub fn len(&self) -> u64 {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Fewer than `count` at the end of the file.
    pub fn read(&self, at: u64, count: usize) -> io::Result<Vec<u8>> {
        read(&mut File::open(&self.path)?, at, count)
    }

    /// The place of these bytes that is next after `from`, or before it. After the
    /// end of the file comes its start. `stop` ends a search that nobody waits for.
    pub fn find(
        &self,
        wanted: &[u8],
        from: u64,
        is_back: bool,
        stop: &AtomicBool,
    ) -> io::Result<Option<u64>> {
        let count = wanted.len() as u64;
        let Some(last) = self.length.checked_sub(count).filter(|_| count > 0) else {
            return Ok(None);
        };
        let mut file = File::open(&self.path)?;
        let mut look = |places: std::ops::Range<u64>| -> io::Result<Option<u64>> {
            let mut left = places;
            while !left.is_empty() && !stop.load(Ordering::Relaxed) {
                let part = if is_back {
                    left.end.saturating_sub(PART).max(left.start)..left.end
                } else {
                    left.start..(left.start + PART).min(left.end)
                };
                let size = part.end - part.start + count - 1;
                let bytes = read(&mut file, part.start, size as usize)?;
                let found = if is_back {
                    bytes.windows(wanted.len()).rposition(|some| some == wanted)
                } else {
                    position(&bytes, wanted)
                };
                if let Some(found) = found {
                    return Ok(Some(part.start + found as u64));
                }
                if is_back {
                    left.end = part.start;
                } else {
                    left.start = part.end;
                }
            }
            Ok(None)
        };
        let from = from.min(last + 1);
        let (first, second) = if is_back {
            (0..from, from..last + 1)
        } else {
            (from..last + 1, 0..from)
        };
        Ok(match look(first)? {
            None => look(second)?,
            found => found,
        })
    }
}

fn read(file: &mut File, at: u64, count: usize) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::with_capacity(count);
    file.take(count as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Looks for the first byte alone, which is much faster in a long file.
fn position(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    let last = bytes.len().checked_sub(wanted.len())?;
    let mut from = 0;
    while from <= last {
        let next = bytes[from..=last]
            .iter()
            .position(|byte| *byte == wanted[0])?;
        from += next;
        if bytes[from..].starts_with(wanted) {
            return Some(from);
        }
        from += 1;
    }
    None
}

/// Bytes as people write them: `7F 45`, `7f45` or `0x7F, 0x45`.
pub fn bytes_of(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    for word in text.split([' ', ',', '\t']).filter(|word| !word.is_empty()) {
        let digits = without_start(word);
        if digits.is_empty() || digits.len() % 2 == 1 {
            return None;
        }
        for pair in digits.as_bytes().chunks(2) {
            let digit = |letter: u8| char::from(letter).to_digit(16);
            bytes.push((digit(pair[0])? * 16 + digit(pair[1])?) as u8);
        }
    }
    (!bytes.is_empty()).then_some(bytes)
}

/// A place in a file. Places are shown in hexadecimal, so they are read like that,
/// with or without `0x`.
pub fn place_of(text: &str) -> Option<u64> {
    let digits = without_start(text.trim());
    let is_plain = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    is_plain
        .then(|| u64::from_str_radix(digits, 16).ok())
        .flatten()
}

fn without_start(word: &str) -> &str {
    let digits = word.strip_prefix("0x").or(word.strip_prefix("0X"));
    digits.unwrap_or(word)
}

/// What a C program would read from these bytes, for each type. Nothing where they
/// are too few.
pub fn values(bytes: &[u8], is_little: bool) -> Vec<(&'static str, Option<String>)> {
    macro_rules! list {
        ($($name:literal $type:ty, $form:literal;)*) => {
            vec![$(($name, bytes.first_chunk().map(|bytes| {
                let value = if is_little {
                    <$type>::from_le_bytes(*bytes)
                } else {
                    <$type>::from_be_bytes(*bytes)
                };
                format!($form, value)
            }))),*]
        };
    }
    // `{:?}` writes a very large number with an exponent instead of its zeros.
    list! {
        "int8_t" i8, "{}";
        "uint8_t" u8, "{}";
        "int16_t" i16, "{}";
        "uint16_t" u16, "{}";
        "int32_t" i32, "{}";
        "uint32_t" u32, "{}";
        "int64_t" i64, "{}";
        "uint64_t" u64, "{}";
        "float" f32, "{:?}";
        "double" f64, "{:?}";
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(bytes: &[u8]) -> (tempfile::TempDir, Bytes) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("été 1.bin");
        fs::write(&path, bytes).unwrap();
        let bytes = Bytes::open(&path).unwrap();
        (folder, bytes)
    }

    fn find(file: &Bytes, wanted: &[u8], from: u64, is_back: bool) -> Option<u64> {
        let stop = AtomicBool::new(false);
        file.find(wanted, from, is_back, &stop).unwrap()
    }

    #[test]
    fn reads_parts_and_stops_at_the_end() {
        let (_folder, file) = file(b"0123456789");
        assert_eq!(file.len(), 10);
        assert_eq!(file.read(3, 4).unwrap(), b"3456");
        assert_eq!(file.read(8, 9).unwrap(), b"89");
        assert_eq!(file.read(20, 5).unwrap(), b"");
    }

    #[test]
    fn finds_both_ways_and_starts_again() {
        let (_folder, file) = file(b"ab..aab..ab");
        assert_eq!(find(&file, b"ab", 0, false), Some(0));
        assert_eq!(find(&file, b"ab", 1, false), Some(5));
        assert_eq!(find(&file, b"ab", 6, false), Some(9));
        assert_eq!(find(&file, b"ab", 10, false), Some(0));
        assert_eq!(find(&file, b"ab", 9, true), Some(5));
        assert_eq!(find(&file, b"ab", 0, true), Some(9));
        assert_eq!(find(&file, b"ac", 4, false), None);
        assert_eq!(find(&file, b"", 0, false), None);
        assert_eq!(find(&file, b"ab..aab..ab.", 0, false), None);
    }

    #[test]
    fn finds_what_lies_between_two_parts() {
        let mut bytes = vec![0; 3 * PART as usize];
        let at = PART as usize - 2;
        bytes[at..at + 4].copy_from_slice(b"here");
        let (_folder, file) = file(&bytes);
        assert_eq!(find(&file, b"here", 0, false), Some(at as u64));
        assert_eq!(find(&file, b"here", 2 * PART, false), Some(at as u64));
        assert_eq!(find(&file, b"here", file.len(), true), Some(at as u64));
        assert_eq!(find(&file, b"here", 5, true), Some(at as u64));
        let stop = AtomicBool::new(true);
        assert_eq!(file.find(b"here", 0, false, &stop).unwrap(), None);
    }

    #[test]
    fn reads_what_people_write() {
        assert_eq!(bytes_of("7F 45"), Some(vec![0x7f, 0x45]));
        assert_eq!(bytes_of("7f45"), Some(vec![0x7f, 0x45]));
        assert_eq!(bytes_of("0x7F, 0x45"), Some(vec![0x7f, 0x45]));
        for wrong in ["", " ", "7", "7G", "0x", "é1", "+1"] {
            assert_eq!(bytes_of(wrong), None, "{wrong}");
        }
        assert_eq!(place_of(" 0x1F "), Some(31));
        assert_eq!(place_of("1f"), Some(31));
        for wrong in ["", "0x", "+1", "-1", "12345678901234567"] {
            assert_eq!(place_of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn says_what_a_program_would_read() {
        let value = |bytes: &[u8], is_little, name| {
            let values = values(bytes, is_little);
            let found = values.into_iter().find(|(known, _)| *known == name);
            found.unwrap().1
        };
        let text = |text: &str| Some(text.to_owned());
        assert_eq!(value(&[0xff, 0xfe], true, "int8_t"), text("-1"));
        assert_eq!(value(&[0xff, 0xfe], true, "uint16_t"), text("65279"));
        assert_eq!(value(&[0xff, 0xfe], false, "uint16_t"), text("65534"));
        assert_eq!(value(&[0xff, 0xfe], true, "int32_t"), None);
        assert_eq!(value(&0.1f32.to_le_bytes(), true, "float"), text("0.1"));
        assert_eq!(
            value(&1e300f64.to_be_bytes(), false, "double"),
            text("1e300")
        );
        assert_eq!(value(&(-0f64).to_le_bytes(), true, "double"), text("-0.0"));
    }
}
