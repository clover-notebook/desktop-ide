//! Reads the few archives that `own.rs` downloads. They were compared with a fingerprint
//! before, so this only has to know the usual form and says no to everything else.

use std::io::{self, Read};

use flate2::read::DeflateDecoder;

const END: &[u8] = b"PK\x05\x06";
const ENTRY: &[u8] = b"PK\x01\x02";
const FILE: &[u8] = b"PK\x03\x04";
const STORED: usize = 0;
const DEFLATED: usize = 8;

/// The files for which `wanted` has an answer, with this answer.
pub fn unzip<T>(
    archive: &[u8],
    wanted: impl Fn(&str) -> Option<T>,
) -> io::Result<Vec<(T, Vec<u8>)>> {
    unpack(archive, wanted).ok_or_else(|| io::Error::other("the archive is damaged"))
}

fn unpack<T>(archive: &[u8], wanted: impl Fn(&str) -> Option<T>) -> Option<Vec<(T, Vec<u8>)>> {
    // The list of all files is at the end, and says where each of them starts.
    let end = archive.windows(4).rposition(|bytes| bytes == END)?;
    let end = &archive[end..];
    let count = number(end, 10, 2)?;
    let mut list = archive.get(number(end, 16, 4)?..)?;
    let mut found = Vec::new();
    for _ in 0..count {
        let entry = list.strip_prefix(ENTRY).map(|_| list)?;
        let name_end = 46 + number(entry, 28, 2)?;
        let name = std::str::from_utf8(entry.get(46..name_end)?).ok()?;
        if let Some(answer) = wanted(name).filter(|_| !name.ends_with('/')) {
            found.push((answer, contents(archive, entry)?));
        }
        list = entry.get(name_end + number(entry, 30, 2)? + number(entry, 32, 2)?..)?;
    }
    Some(found)
}

fn contents(archive: &[u8], entry: &[u8]) -> Option<Vec<u8>> {
    let (method, packed) = (number(entry, 10, 2)?, number(entry, 20, 4)?);
    let size = number(entry, 24, 4)?;
    let file = archive.get(number(entry, 42, 4)?..)?;
    file.strip_prefix(FILE)?;
    let start = 30 + number(file, 26, 2)? + number(file, 28, 2)?;
    let packed = file.get(start..start.checked_add(packed)?)?;
    let mut bytes = Vec::new();
    match method {
        STORED => bytes.extend(packed),
        DEFLATED => {
            let mut reader = DeflateDecoder::new(packed).take(size as u64 + 1);
            reader.read_to_end(&mut bytes).ok()?;
        }
        _ => return None,
    }
    (bytes.len() == size).then_some(bytes)
}

fn number(bytes: &[u8], at: usize, length: usize) -> Option<usize> {
    let bytes = bytes.get(at..at + length)?.iter().rev();
    Some(bytes.fold(0, |all, byte| all << 8 | usize::from(*byte)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;

    /// An archive of these files, packed as Python does it.
    pub fn zip(files: &[(&str, &str)]) -> Vec<u8> {
        let (mut all, mut list) = (Vec::new(), Vec::new());
        for (name, text) in files {
            let mut packer = DeflateEncoder::new(Vec::new(), Compression::default());
            packer.write_all(text.as_bytes()).unwrap();
            let packed = packer.finish().unwrap();
            let start = (all.len() as u32).to_le_bytes();
            let mut middle = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            middle.extend((packed.len() as u32).to_le_bytes());
            middle.extend((text.len() as u32).to_le_bytes());
            middle.extend((name.len() as u16).to_le_bytes());
            middle.extend([0, 0]);
            all.extend([FILE, &middle, name.as_bytes(), &packed].concat());
            list.extend([ENTRY, &[20, 3], &middle, &[0; 10], &start, name.as_bytes()].concat());
        }
        let count = (files.len() as u16).to_le_bytes();
        let (size, start) = (list.len() as u32, all.len() as u32);
        let places = [size.to_le_bytes(), start.to_le_bytes()].concat();
        [&all, &list, END, &[0; 4], &count, &count, &places, &[0; 2]].concat()
    }

    #[test]
    fn unpacks_only_what_is_wanted() {
        let long = "clover ".repeat(500);
        let archive = zip(&[("a/", ""), ("a/one.txt", "1"), ("two.txt", &long)]);
        let all = unzip(&archive, |name| Some(name.to_owned())).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], ("a/one.txt".to_owned(), b"1".to_vec()));
        let some = unzip(&archive, |name| name.strip_prefix("two").map(str::len));
        assert_eq!(some.unwrap(), [(4, long.into_bytes())]);
    }

    #[test]
    fn half_an_archive_is_an_error() {
        let archive = zip(&[("one.txt", "1"), ("two.txt", "2")]);
        for length in 0..archive.len() - 2 {
            assert!(unzip(&archive[..length], |_| Some(())).is_err(), "{length}");
        }
        assert!(unzip(b"PK\x05\x06", |_| Some(())).is_err());
    }
}
