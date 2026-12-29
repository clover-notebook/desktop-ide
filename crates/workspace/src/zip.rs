//! Reads and writes ZIP archives of the usual form: without passwords, up to 4 GB and
//! 65,535 files. It says no to everything else.

use clover_words::t;
use std::io::{self, Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use jiff::Timestamp;
use jiff::tz::TimeZone;

const END: &[u8] = b"PK\x05\x06";
const ENTRY: &[u8] = b"PK\x01\x02";
const FILE: &[u8] = b"PK\x03\x04";
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
const HAS_PASSWORD: usize = 1;
/// The name is in UTF-8.
const UNICODE: u16 = 1 << 11;
/// Archives that a system like Unix made also say who may do what with a file.
const UNIX: usize = 3;
const KIND: usize = 0o170_000;
const FILE_KIND: u32 = 0o100_000;
const LINK_KIND: usize = 0o120_000;
const RUNS: usize = 0o111;

/// What an archive says about one of its files or folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub size: usize,
    /// It can be started, such as a script.
    pub runs: bool,
    /// It only says where another file is.
    pub is_link: bool,
    pub has_password: bool,
    method: u16,
    packed: usize,
    start: usize,
    sum: u32,
}

impl Entry {
    pub fn is_folder(&self) -> bool {
        self.name.ends_with('/')
    }
}

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, t("the archive is damaged"))
}

/// Everything in an archive, in its order.
pub fn entries(archive: &[u8]) -> io::Result<Vec<Entry>> {
    read_entries(archive).ok_or_else(damaged)
}

fn read_entries(archive: &[u8]) -> Option<Vec<Entry>> {
    // The list of all files is at the end, and says where each of them starts.
    let end = archive.windows(4).rposition(|bytes| bytes == END)?;
    let end = &archive[end..];
    let count = number(end, 10, 2)?;
    let mut list = archive.get(number(end, 16, 4)?..)?;
    let mut found = Vec::new();
    for _ in 0..count {
        let entry = list.strip_prefix(ENTRY).map(|_| list)?;
        let name_end = 46 + number(entry, 28, 2)?;
        // Old programs write other letters in an alphabet that nobody notes down.
        let name = String::from_utf8_lossy(entry.get(46..name_end)?);
        let mode = match number(entry, 5, 1)? {
            UNIX => number(entry, 40, 2)?,
            _ => 0,
        };
        found.push(Entry {
            name: name.into_owned(),
            size: number(entry, 24, 4)?,
            runs: mode & RUNS != 0,
            is_link: mode & KIND == LINK_KIND,
            has_password: number(entry, 8, 2)? & HAS_PASSWORD != 0,
            method: number(entry, 10, 2)? as u16,
            packed: number(entry, 20, 4)?,
            start: number(entry, 42, 4)?,
            sum: number(entry, 16, 4)? as u32,
        });
        list = entry.get(name_end + number(entry, 30, 2)? + number(entry, 32, 2)?..)?;
    }
    Some(found)
}

/// The bytes of a file.
pub fn contents(archive: &[u8], entry: &Entry) -> io::Result<Vec<u8>> {
    if entry.has_password {
        return Err(io::Error::other(t("the archive has a password")));
    }
    read_contents(archive, entry).ok_or_else(damaged)
}

fn read_contents(archive: &[u8], entry: &Entry) -> Option<Vec<u8>> {
    let file = archive.get(entry.start..)?;
    file.strip_prefix(FILE)?;
    let start = 30 + number(file, 26, 2)? + number(file, 28, 2)?;
    let packed = file.get(start..start.checked_add(entry.packed)?)?;
    let mut bytes = Vec::new();
    match entry.method {
        STORED => bytes.extend(packed),
        DEFLATED => {
            let mut reader = DeflateDecoder::new(packed).take(entry.size as u64 + 1);
            reader.read_to_end(&mut bytes).ok()?;
        }
        _ => return None,
    }
    (bytes.len() == entry.size && sum(&bytes) == entry.sum).then_some(bytes)
}

fn number(bytes: &[u8], at: usize, length: usize) -> Option<usize> {
    let bytes = bytes.get(at..at + length)?.iter().rev();
    Some(bytes.fold(0, |all, byte| all << 8 | usize::from(*byte)))
}

fn sum(bytes: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(bytes);
    crc.sum()
}

/// The files for which `wanted` has an answer, with this answer.
pub fn unzip<T>(
    archive: &[u8],
    mut wanted: impl FnMut(&str) -> Option<T>,
) -> io::Result<Vec<(T, Vec<u8>)>> {
    let mut found = Vec::new();
    for entry in entries(archive)? {
        if let Some(answer) = wanted(&entry.name).filter(|_| !entry.is_folder()) {
            found.push((answer, contents(archive, &entry)?));
        }
    }
    Ok(found)
}

/// Writes an archive, one file after the other.
pub struct Writer<W> {
    target: W,
    written: usize,
    count: usize,
    list: Vec<u8>,
}

impl<W: Write> Writer<W> {
    pub fn new(target: W) -> Self {
        Self {
            target,
            written: 0,
            count: 0,
            list: Vec::new(),
        }
    }

    /// `name` has `/` between folders. A name with one at its end is an empty folder.
    pub fn add(
        &mut self,
        name: &str,
        bytes: &[u8],
        changed: SystemTime,
        runs: bool,
    ) -> io::Result<()> {
        let mut packer = DeflateEncoder::new(Vec::new(), Compression::default());
        packer.write_all(bytes)?;
        let mut packed = packer.finish()?;
        let mut method = DEFLATED;
        // Pictures and the like are packed already.
        if packed.len() >= bytes.len() {
            (packed, method) = (bytes.to_vec(), STORED);
        }
        let too_large = |_| io::Error::other(t("it is too large for a ZIP file"));
        let start = u32::try_from(self.written).map_err(too_large)?;
        let size = u32::try_from(bytes.len()).map_err(too_large)?;
        let packed_size = u32::try_from(packed.len()).map_err(too_large)?;
        let name_length = u16::try_from(name.len()).map_err(too_large)?;
        let since = changed.duration_since(UNIX_EPOCH).unwrap_or_default();
        // The old field has no time zone and only even seconds. This one is exact.
        let exact = u32::try_from(since.as_secs())
            .map(|seconds| [b"UT\x05\0\x01".as_slice(), &seconds.to_le_bytes()].concat());
        let exact = exact.unwrap_or_default();
        let middle = [
            20u16.to_le_bytes().as_slice(),
            &UNICODE.to_le_bytes(),
            &method.to_le_bytes(),
            &old_time(changed),
            &sum(bytes).to_le_bytes(),
            &packed_size.to_le_bytes(),
            &size.to_le_bytes(),
            &name_length.to_le_bytes(),
            &(exact.len() as u16).to_le_bytes(),
        ]
        .concat();
        let mode = match runs {
            true => 0o755,
            false => 0o644,
        };
        let mode = (FILE_KIND | mode) << 16;
        let mode = if name.ends_with('/') {
            0o40_755 << 16
        } else {
            mode
        };
        for part in [FILE, &middle, name.as_bytes(), &exact, &packed] {
            self.target.write_all(part)?;
            self.written += part.len();
        }
        for part in [
            ENTRY,
            &[20, UNIX as u8],
            &middle,
            // No comment, the first disk, and nothing special.
            &[0; 6],
            &mode.to_le_bytes(),
            &start.to_le_bytes(),
            name.as_bytes(),
            &exact,
        ] {
            self.list.extend(part);
        }
        self.count += 1;
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        let too_many = |_| io::Error::other(t("there are too many files for a ZIP file"));
        let too_large = |_| io::Error::other(t("it is too large for a ZIP file"));
        let count = u16::try_from(self.count).map_err(too_many)?.to_le_bytes();
        let size = u32::try_from(self.list.len()).map_err(too_large)?;
        let start = u32::try_from(self.written).map_err(too_large)?;
        self.target.write_all(&self.list)?;
        let places = [size.to_le_bytes(), start.to_le_bytes()].concat();
        let end = [END, &[0; 4], &count, &count, &places, &[0; 2]].concat();
        self.target.write_all(&end)?;
        Ok(self.target)
    }
}

/// The time on the clock of this computer, as MS-DOS wrote it. It starts in 1980.
fn old_time(time: SystemTime) -> [u8; 4] {
    let mut packed = 1 << 21 | 1 << 16;
    let time = Timestamp::try_from(time).map(|time| time.to_zoned_datetime(TimeZone::system()));
    if let Ok(time) = time
        && let Ok(year) = u32::try_from(time.year() - 1980)
        && year < 128
    {
        let day = year << 25 | (time.month() as u32) << 21 | (time.day() as u32) << 16;
        let hour = (time.hour() as u32) << 11 | (time.minute() as u32) << 5;
        packed = day | hour | (time.second() as u32 / 2);
    }
    packed.to_le_bytes()
}

/// An archive of these files, for tests.
pub fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = Writer::new(Vec::new());
    for (name, text) in files {
        let added = writer.add(name, text.as_bytes(), UNIX_EPOCH, false);
        added.expect("memory takes all");
    }
    writer.finish().expect("memory takes all")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_only_what_is_wanted() {
        let long = "clover ".repeat(500);
        let archive = zip(&[("a/", ""), ("a/one.txt", "1"), ("two.txt", &long)]);
        assert!(archive.len() < long.len());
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

    #[test]
    fn notices_changed_bytes() {
        let mut archive = zip(&[("one.txt", "clover")]);
        let at = archive
            .windows(6)
            .position(|part| part == b"clover")
            .unwrap();
        archive[at] = b'g';
        assert!(unzip(&archive, |_| Some(())).is_err());
    }

    #[test]
    fn says_what_can_be_started() {
        let mut writer = Writer::new(Vec::new());
        writer
            .add("été.sh", b"ls", SystemTime::now(), true)
            .unwrap();
        writer.add("a.c", b"", UNIX_EPOCH, false).unwrap();
        let all = entries(&writer.finish().unwrap()).unwrap();
        assert_eq!((all[0].name.as_str(), all[0].runs), ("été.sh", true));
        assert!(!all[1].runs && !all[1].is_link);
    }
}
