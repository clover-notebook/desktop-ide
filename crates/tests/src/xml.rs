//! Reads the XML of Catch2 and doctest while it comes. It isn't always complete or right:
//! a program can crash, and what it writes itself lands in between.

use std::collections::HashMap;

/// Everything that they write. Other tags belong to the program.
const TAGS: &[&str] = &[
    "BenchmarkResults",
    "Catch",
    "Catch2TestRun",
    "Exception",
    "Expanded",
    "Expression",
    "Failure",
    "FatalErrorCondition",
    "Filters",
    "Generators",
    "Group",
    "Info",
    "Message",
    "Options",
    "Original",
    "OverallResult",
    "OverallResults",
    "OverallResultsAsserts",
    "OverallResultsCases",
    "OverallResultsTestCases",
    "Randomness",
    "Section",
    "Skip",
    "StdErr",
    "StdOut",
    "SubCase",
    "TestCase",
    "TestSuite",
    "Text",
    "Warning",
    "doctest",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// A tag and its values.
    Open(String, HashMap<String, String>),
    Close(String),
    Text(String),
}

#[derive(Default)]
pub struct Reader {
    rest: String,
}

impl Reader {
    /// What is complete with this new part.
    pub fn read(&mut self, part: &str) -> Vec<Piece> {
        self.rest.push_str(part);
        let mut pieces = Vec::new();
        let mut start = 0;
        let mut from = 0;
        while let Some(at) = self.rest[from..].find('<').map(|at| from + at) {
            let tag = &self.rest[at + 1..];
            if tag.starts_with("?xml") {
                let Some(end) = tag.find("?>") else { break };
                push_text(&mut pieces, &self.rest[start..at]);
                (start, from) = (at + end + 3, at + end + 3);
                continue;
            }
            let is_end = tag.starts_with('/');
            let name_start = usize::from(is_end);
            let name = &tag[name_start..];
            let length = name.find(|letter: char| !letter.is_ascii_alphanumeric());
            let Some(length) = length else {
                // The rest of its name can still come, if it can be a name of ours.
                if TAGS.iter().any(|known| known.starts_with(name)) {
                    break;
                }
                from = at + 1;
                continue;
            };
            let name = &name[..length];
            if !TAGS.contains(&name) {
                from = at + 1;
                continue;
            }
            let inside = &tag[name_start + length..];
            let Some(end) = end_of_tag(inside) else { break };
            push_text(&mut pieces, &self.rest[start..at]);
            let inside_end = at + 1 + name_start + length + end;
            if is_end {
                pieces.push(Piece::Close(name.to_owned()));
            } else {
                pieces.push(Piece::Open(name.to_owned(), values(&inside[..end])));
                if inside[..end].ends_with('/') {
                    pieces.push(Piece::Close(name.to_owned()));
                }
            }
            (start, from) = (inside_end + 1, inside_end + 1);
        }
        // Text before something unfinished waits with it, so that it stays in order.
        self.rest.drain(..start);
        pieces
    }

    /// What was left when the program ended.
    pub fn rest(&mut self) -> String {
        std::mem::take(&mut self.rest)
    }
}

fn push_text(pieces: &mut Vec<Piece>, text: &str) {
    if !text.is_empty() {
        pieces.push(Piece::Text(plain(text)));
    }
}

/// Where `>` is that isn't part of a value.
fn end_of_tag(text: &str) -> Option<usize> {
    let mut is_value = false;
    text.bytes().position(|letter| {
        is_value ^= letter == b'"';
        letter == b'>' && !is_value
    })
}

fn values(text: &str) -> HashMap<String, String> {
    let mut parts = text.split('"');
    let mut values = HashMap::new();
    while let (Some(name), Some(value)) = (parts.next(), parts.next()) {
        let name = name.trim().trim_end_matches('=').trim();
        values.insert(name.to_owned(), plain(value));
    }
    values
}

/// Text as it was before it was put into XML.
fn plain(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let text = text.replace("&lt;", "<").replace("&gt;", ">");
    let text = text.replace("&quot;", "\"").replace("&apos;", "'");
    text.replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_in_any_parts_and_keeps_what_a_program_wrote() {
        let text = "<?xml version=\"1.0\"?>\n<TestCase name=\"a &lt; b > c\" line=\"3\">1 < 2 <vector>\n<Info/></TestCase>";
        let whole = Reader::default().read(text);
        let open = |name: &str| matches!(&whole[1], Piece::Open(it, _) if it == name);
        assert!(open("TestCase"), "{whole:?}");
        let Piece::Open(_, values) = &whole[1] else {
            panic!()
        };
        assert_eq!(values["name"], "a < b > c");
        assert_eq!(whole[2], Piece::Text("1 < 2 <vector>\n".into()));
        assert_eq!(whole.len(), 6);
        for size in 1..9 {
            let mut reader = Reader::default();
            let bytes = text.as_bytes().chunks(size);
            let parts = bytes.map(|part| std::str::from_utf8(part).unwrap());
            let pieces: Vec<_> = parts.flat_map(|part| reader.read(part)).collect();
            assert_eq!(pieces, whole, "{size}");
        }
        let mut reader = Reader::default();
        assert!(reader.read("half <Test").is_empty());
        assert_eq!(reader.rest(), "half <Test");
    }
}
