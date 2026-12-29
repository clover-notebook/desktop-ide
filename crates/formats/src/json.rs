//! JSON as a tree. Usual readers drop what a programmer needs to see: they round
//! large numbers, keep only the last of two equal names and don't say where a
//! value is. Here every value is exactly as in the file.

use clover_words::t;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MOST_VALUES: usize = 1_000_000;
const DEEPEST: u16 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Object,
    Array,
    Text,
    Number,
    Word,
}

/// A value. Its number is its place in the file, so that everything inside it
/// follows until `end`.
#[derive(Debug)]
pub struct Node {
    pub kind: Kind,
    /// The name in an object, with its quotes.
    pub key: Option<Range<usize>>,
    /// All of the value, with the quotes of a text.
    pub text: Range<usize>,
    pub depth: u16,
    /// Its place in the object or array around it.
    pub index: u32,
    /// The object or array around it. The first value has itself.
    pub parent: u32,
    /// How many values are directly inside.
    pub count: u32,
    /// The number of the first value after it.
    end: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    Wrong { message: String, at: usize },
    TooLarge(String),
}

/// How a program reads JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Strict,
    /// With comments, and commas after the last value, as in the files of VS Code.
    Relaxed,
}

#[derive(Debug)]
pub struct Tree {
    source: String,
    nodes: Vec<Node>,
}

impl Tree {
    pub fn read(source: String, style: Style) -> Result<Self, Problem> {
        let mut reader = Reader {
            source: &source,
            style,
            at: if source.starts_with('\u{feff}') { 3 } else { 0 },
            nodes: Vec::new(),
        };
        reader.document()?;
        let nodes = reader.nodes;
        Ok(Self { source, nodes })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn node(&self, number: u32) -> &Node {
        &self.nodes[number as usize]
    }

    pub fn text(&self, number: u32) -> &str {
        &self.source[self.node(number).text.clone()]
    }

    /// The name with its quotes, in an object.
    pub fn key(&self, number: u32) -> Option<&str> {
        let key = self.node(number).key.clone()?;
        Some(&self.source[key])
    }

    pub fn is_in_array(&self, number: u32) -> bool {
        number > 0 && self.node(self.node(number).parent).kind == Kind::Array
    }

    fn children(&self, number: u32) -> impl Iterator<Item = u32> {
        let end = self.node(number).end;
        let mut next = number + 1;
        std::iter::from_fn(move || {
            let child = (next < end).then_some(next)?;
            next = self.node(child).end;
            Some(child)
        })
    }

    /// Everything that can be seen while only the values in `open` are open.
    pub fn rows(&self, open: &HashSet<u32>) -> Vec<u32> {
        let mut rows = Vec::new();
        let mut next = 0;
        while let Some(node) = self.nodes.get(next as usize) {
            rows.push(next);
            next = if open.contains(&next) {
                next + 1
            } else {
                node.end
            };
        }
        rows
    }

    pub fn all_open(&self) -> HashSet<u32> {
        let numbers = 0..self.nodes.len() as u32;
        numbers
            .filter(|number| self.node(*number).count > 0)
            .collect()
    }

    /// Opens level after level while that shows at most `most` rows, and always
    /// the first value.
    pub fn first_open(&self, most: usize) -> HashSet<u32> {
        let mut open = HashSet::new();
        let mut rows = 1;
        let mut level = vec![0];
        while !level.is_empty() {
            let mut next = Vec::new();
            for number in level {
                let count = self.node(number).count as usize;
                if count == 0 {
                    continue;
                }
                rows += count;
                if rows > most && !open.is_empty() {
                    return open;
                }
                open.insert(number);
                next.extend(self.children(number));
            }
            level = next;
        }
        open
    }

    /// The numbers of the same values after the text changed.
    pub fn follow(&self, numbers: &HashSet<u32>, after: &Self) -> HashSet<u32> {
        let mut found = HashSet::new();
        let mut pairs = vec![(0, 0)];
        while let Some((old, new)) = pairs.pop() {
            if numbers.contains(&old) {
                found.insert(new);
            }
            // Only where something inside could be asked for.
            let end = self.node(old).end;
            if self.node(old).kind != after.node(new).kind || end == old + 1 {
                continue;
            }
            if self.node(old).kind == Kind::Array {
                pairs.extend(self.children(old).zip(after.children(new)));
                continue;
            }
            let mut names: HashMap<_, Vec<u32>> = HashMap::new();
            for child in after.children(new) {
                names.entry(after.key(child)).or_default().push(child);
            }
            // The first of several equal names stays the first.
            names.values_mut().for_each(|children| children.reverse());
            for child in self.children(old) {
                let same = names.get_mut(&self.key(child)).and_then(Vec::pop);
                pairs.extend(same.map(|same| (child, same)));
            }
        }
        found
    }

    /// How a program gets to the value, such as `users[2].name`.
    pub fn path(&self, number: u32) -> String {
        let mut parts = Vec::new();
        let mut at = number;
        while at > 0 {
            let node = self.node(at);
            parts.push(match self.key(at) {
                Some(key) => {
                    let name = &key[1..key.len() - 1];
                    let is_plain = !name.is_empty()
                        && !name.starts_with(|first: char| first.is_ascii_digit())
                        && name
                            .chars()
                            .all(|letter| letter == '_' || letter.is_alphanumeric());
                    if is_plain {
                        format!(".{name}")
                    } else {
                        format!("[{key}]")
                    }
                }
                None => format!("[{}]", node.index),
            });
            at = node.parent;
        }
        parts.reverse();
        let path = parts.concat();
        path.strip_prefix('.').unwrap_or(&path).to_owned()
    }

    /// The values whose name or own text has these words, in any case.
    pub fn find(&self, words: &str) -> Vec<u32> {
        let words = words.to_lowercase();
        if words.is_empty() {
            return Vec::new();
        }
        let has = |text: &str| text.to_lowercase().contains(&words);
        let numbers = 0..self.nodes.len() as u32;
        numbers
            .filter(|number| {
                let is_group = matches!(self.node(*number).kind, Kind::Object | Kind::Array);
                self.key(*number).is_some_and(has) || !is_group && has(self.text(*number))
            })
            .collect()
    }

    /// Everything around a value, which has to be open to see it.
    pub fn around(&self, number: u32) -> impl Iterator<Item = u32> {
        let mut at = number;
        std::iter::from_fn(move || {
            if at == 0 {
                return None;
            }
            at = self.node(at).parent;
            Some(at)
        })
    }
}

struct Reader<'a> {
    source: &'a str,
    style: Style,
    at: usize,
    nodes: Vec<Node>,
}

type Step<T> = Result<T, Problem>;

impl Reader<'_> {
    fn wrong<T>(&self, message: impl Into<String>, at: usize) -> Step<T> {
        Err(Problem::Wrong {
            message: message.into(),
            at,
        })
    }

    fn here(&self) -> Option<u8> {
        self.source.as_bytes().get(self.at).copied()
    }

    /// Goes to the next thing that means something, and returns how it starts.
    fn next(&mut self) -> Step<Option<u8>> {
        loop {
            while matches!(self.here(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
                self.at += 1;
            }
            let rest = &self.source[self.at..];
            let is_long = rest.starts_with("/*");
            if !is_long && !rest.starts_with("//") {
                return Ok(self.here());
            }
            if self.style == Style::Strict {
                return self.wrong(t("JSON does not allow comments"), self.at);
            }
            let end = if is_long {
                match rest[2..].find("*/") {
                    Some(end) => end + 4,
                    None => return self.wrong(t("This comment has no end"), self.at),
                }
            } else {
                rest.find('\n').unwrap_or(rest.len())
            };
            self.at += end;
        }
    }

    fn document(&mut self) -> Step<()> {
        if self.next()?.is_none() {
            return self.wrong(t("The file is empty"), self.at);
        }
        self.value(None, 0, 0, 0)?;
        if self.next()?.is_some() {
            return self.wrong(t("There is more text after the end of the value"), self.at);
        }
        Ok(())
    }

    fn value(
        &mut self,
        key: Option<Range<usize>>,
        depth: u16,
        index: u32,
        parent: u32,
    ) -> Step<()> {
        if self.nodes.len() == MOST_VALUES {
            return Err(Problem::TooLarge(
                t("It has more than a million values.").into(),
            ));
        }
        if depth > DEEPEST {
            return Err(Problem::TooLarge(t!(
                "It has values inside each other for more than {DEEPEST} levels.",
                DEEPEST
            )));
        }
        let first = self.next()?;
        let start = self.at;
        let kind = match first {
            None => return self.wrong(t("A value is missing at the end"), start),
            Some(b'{') => Kind::Object,
            Some(b'[') => Kind::Array,
            Some(b'"') => Kind::Text,
            Some(b'\'') => return self.wrong(t("Use double quotes around text"), start),
            Some(_) => self.word()?,
        };
        let number = self.nodes.len() as u32;
        self.nodes.push(Node {
            kind,
            key,
            text: start..self.at,
            depth,
            index,
            parent,
            count: 0,
            end: number + 1,
        });
        match kind {
            Kind::Object | Kind::Array => {
                let count = self.inside(kind, depth, number)?;
                let end = self.nodes.len() as u32;
                let node = &mut self.nodes[number as usize];
                (node.count, node.end) = (count, end);
            }
            Kind::Text => self.string()?,
            Kind::Number | Kind::Word => {}
        }
        self.nodes[number as usize].text.end = self.at;
        Ok(())
    }

    /// A number, or one of the words that JSON has.
    fn word(&mut self) -> Step<Kind> {
        let start = self.at;
        let rest = &self.source[start..];
        let end = rest
            .find(|letter: char| {
                !(letter.is_ascii_alphanumeric() || matches!(letter, '-' | '+' | '.' | '_'))
            })
            .unwrap_or(rest.len());
        let word = &rest[..end];
        self.at += end;
        if matches!(word, "true" | "false" | "null") {
            return Ok(Kind::Word);
        }
        if is_number(word) {
            return Ok(Kind::Number);
        }
        let short: String = word.chars().take(30).collect();
        let short = if short.len() < word.len() {
            short + "…"
        } else {
            short
        };
        let digits = word.strip_prefix(['-', '+', '.']).unwrap_or(word);
        let message = if digits.starts_with(|first: char| first.is_ascii_digit()) {
            t!("“{short}” is not a valid JSON number", short)
        } else if word.is_empty() {
            let letter = rest.chars().next().unwrap_or_default();
            t!("A value should be here, not “{letter}”", letter)
        } else {
            t!(
                "“{short}” is not a JSON value. Put text in double quotes",
                short
            )
        };
        self.wrong(message, start)
    }

    fn inside(&mut self, kind: Kind, depth: u16, parent: u32) -> Step<u32> {
        let end = if kind == Kind::Object { b'}' } else { b']' };
        let mut count = 0;
        self.at += 1;
        if self.next()? == Some(end) {
            self.at += 1;
            return Ok(count);
        }
        loop {
            let mut key = None;
            if kind == Kind::Object {
                if self.next()? != Some(b'"') {
                    return self.wrong(t("A name in double quotes should be here"), self.at);
                }
                let start = self.at;
                self.string()?;
                key = Some(start..self.at);
                if self.next()? != Some(b':') {
                    return self.wrong(t("“:” is missing after the name"), self.at);
                }
                self.at += 1;
            }
            self.value(key, depth + 1, count, parent)?;
            count += 1;
            match self.next()? {
                Some(sign) if sign == end => {
                    self.at += 1;
                    return Ok(count);
                }
                Some(b',') => {}
                _ => {
                    let message = t!("“,” or “{from}” is missing", from = char::from(end));
                    return self.wrong(message, self.at);
                }
            }
            let comma = self.at;
            self.at += 1;
            if self.next()? == Some(end) {
                if self.style == Style::Relaxed {
                    self.at += 1;
                    return Ok(count);
                }
                let message = t!("Remove the comma before “{sign}”", sign = char::from(end));
                return self.wrong(message, comma);
            }
        }
    }

    fn string(&mut self) -> Step<()> {
        let start = self.at;
        self.at += 1;
        while let Some(letter) = self.here() {
            match letter {
                b'"' => {
                    self.at += 1;
                    return Ok(());
                }
                b'\n' => break,
                b'\\' => {
                    let rest = &self.source.as_bytes()[self.at + 1..];
                    self.at += match rest {
                        [b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't', ..] => 2,
                        [b'u', a, b, c, d, ..]
                            if [a, b, c, d].iter().all(|digit| digit.is_ascii_hexdigit()) =>
                        {
                            6
                        }
                        _ => {
                            return self.wrong(t("This \\ does not start a valid escape"), self.at);
                        }
                    };
                }
                0..b' ' => {
                    let message = t("Write tabs and control characters as escapes, such as \\t");
                    return self.wrong(message, self.at);
                }
                _ => self.at += 1,
            }
        }
        self.wrong(t("This text has no closing quote"), start)
    }
}

fn is_number(word: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|digit| digit.is_ascii_digit());
    let word = word.strip_prefix('-').unwrap_or(word);
    let (word, power) = match word.split_once(['e', 'E']) {
        Some((word, power)) => (word, Some(power)),
        None => (word, None),
    };
    let (whole, part) = match word.split_once('.') {
        Some((whole, part)) => (whole, Some(part)),
        None => (word, None),
    };
    digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && part.is_none_or(digits)
        && power.is_none_or(|power| digits(power.strip_prefix(['-', '+']).unwrap_or(power)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position;

    fn tree(source: &str) -> Tree {
        Tree::read(source.to_owned(), Style::Strict).unwrap()
    }

    fn plain(tree: &Tree) -> Vec<String> {
        let rows = tree.rows(&tree.all_open());
        rows.iter()
            .map(|number| {
                let node = tree.node(*number);
                let text = match node.kind {
                    Kind::Object => "{}",
                    Kind::Array => "[]",
                    _ => tree.text(*number),
                };
                format!("{} {} {text}", node.depth, tree.key(*number).unwrap_or("-"))
            })
            .collect()
    }

    #[test]
    fn keeps_values_as_written() {
        let source = r#"{
  "id": 9007199254740993, "ratio": 1.50e+3, "2": "a\n\u00e9", "1": [true, null, -0],
  "id": {}, "list": []
}"#;
        let tree = tree(source);
        assert_eq!(
            plain(&tree),
            [
                "0 - {}",
                "1 \"id\" 9007199254740993",
                "1 \"ratio\" 1.50e+3",
                "1 \"2\" \"a\\n\\u00e9\"",
                "1 \"1\" []",
                "2 - true",
                "2 - null",
                "2 - -0",
                "1 \"id\" {}",
                "1 \"list\" []",
            ]
        );
        assert_eq!(tree.text(4), "[true, null, -0]");
        assert_eq!(tree.node(4).count, 3);
        assert!(tree.is_in_array(5) && !tree.is_in_array(4) && !tree.is_in_array(0));
    }

    #[test]
    fn says_what_is_wrong_and_where() {
        let cases = [
            ("", "empty", 1, 1),
            (" \n", "empty", 2, 1),
            ("{\n  \"a\": 1,\n}", "Remove the comma", 2, 9),
            ("[1, 2,]", "Remove the comma", 1, 6),
            ("{\"a\" 1}", "“:” is missing", 1, 6),
            ("{\"é\": 1 \"b\": 2}", "“,” or “}” is missing", 1, 9),
            ("{a: 1}", "name in double quotes", 1, 2),
            ("[1", "“,” or “]” is missing", 1, 3),
            ("{\"a\":", "value is missing", 1, 6),
            ("[,]", "not “,”", 1, 2),
            ("[é]", "not “é”", 1, 2),
            ("['a']", "double quotes", 1, 2),
            ("[hello]", "“hello” is not a JSON value", 1, 2),
            ("[01]", "not a valid JSON number", 1, 2),
            ("[.5]", "not a valid JSON number", 1, 2),
            ("[\"a\nb\"]", "no closing quote", 1, 2),
            ("[\"a\tb\"]", "escapes", 1, 4),
            ("[\"a\\x\"]", "valid escape", 1, 4),
            ("// note\n1", "comments", 1, 1),
            ("[1, /* two */ 2]", "comments", 1, 5),
            ("1 2", "after the end", 1, 3),
        ];
        for (source, words, line, column) in cases {
            match Tree::read(source.to_owned(), Style::Strict) {
                Err(Problem::Wrong { message, at }) => {
                    assert!(message.contains(words), "{source}: {message}");
                    assert_eq!(position(source, at), (line, column), "{source}");
                }
                other => panic!("{source}: {other:?}"),
            }
        }
    }

    #[test]
    fn accepts_what_other_readers_accept() {
        let samples = [
            "0",
            "-0.0",
            "1e5",
            "1E-5",
            "1.",
            "-",
            "+1",
            "00",
            "1e",
            "\"\"",
            "\"\\u12\"",
            "\"\\u12",
            "\"\\",
            "\"\\/\"",
            "tru",
            "nul",
            "{}",
            "[ ]",
            "[[],{}]",
            "{\"\":\"\"}",
            "[1 2]",
            "}",
            "{\"a\":}",
            "NaN",
            "Infinity",
            "\u{a0}1",
            "\"\u{2028}\"",
            "\"\x7f\"",
            "[1]]",
            "\"é",
        ];
        for source in samples {
            let theirs = serde_json::from_str::<serde_json::Value>(source).is_ok();
            let ours = Tree::read(source.to_owned(), Style::Strict).is_ok();
            assert_eq!(ours, theirs, "{source}");
        }
    }

    #[test]
    fn reads_comments_where_programs_allow_them() {
        let source = "// one\n{ /* two */ \"a\": [1, 2, ], // three\n}\n// four";
        let tree = Tree::read(source.to_owned(), Style::Relaxed).unwrap();
        assert_eq!(plain(&tree), ["0 - {}", "1 \"a\" []", "2 - 1", "2 - 2"]);
        for wrong in ["/* a", "[,]", "[1,,]"] {
            assert!(Tree::read(wrong.to_owned(), Style::Relaxed).is_err());
        }
    }

    #[test]
    fn refuses_too_much() {
        let nested = |depth: usize| "[".repeat(depth) + &"]".repeat(depth);
        tree(&nested(usize::from(DEEPEST) + 1));
        for source in [nested(100_000), format!("[{}1]", "1,".repeat(MOST_VALUES))] {
            let read = Tree::read(source, Style::Strict);
            assert!(matches!(read, Err(Problem::TooLarge(_))));
        }
    }

    #[test]
    fn shows_only_what_is_open() {
        let tree = tree(r#"{"a": [1, {"b": 2}], "a": {}, "c": 3}"#);
        let rows = |open: &[u32]| tree.rows(&open.iter().copied().collect());
        assert_eq!(rows(&[]), [0]);
        assert_eq!(rows(&[0]), [0, 1, 5, 6]);
        // What is open inside something closed isn't seen.
        assert_eq!(rows(&[1]), [0]);
        assert_eq!(tree.rows(&tree.all_open()), [0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn opens_as_much_as_fits() {
        let tree = tree("[[1, 2], [3, 4], [5, 6]]");
        assert_eq!(tree.first_open(8), HashSet::from([0, 1, 4]));
        assert_eq!(tree.first_open(2), HashSet::from([0]));
        assert_eq!(tree.first_open(100), tree.all_open());
    }

    #[test]
    fn finds_the_same_values_after_a_change() {
        let before = tree(r#"{"a": {"x": [1]}, "b": [[1], [2]], "b": [3]}"#);
        let after = tree(r#"{"new": [0], "b": [[1, 5], [2]], "a": {"x": [1], "y": 2}, "b": [3]}"#);
        let texts = |tree: &Tree, numbers: HashSet<u32>| {
            let mut texts: Vec<_> = numbers.iter().map(|n| tree.text(*n).to_owned()).collect();
            texts.sort();
            texts[..].join("; ")
        };
        let open = HashSet::from([2, 5, 9]);
        assert_eq!(texts(&before, open.clone()), "[1]; [1]; [3]");
        let same = before.follow(&open, &after);
        assert_eq!(texts(&after, same), "[1, 5]; [1]; [3]");
    }

    #[test]
    fn names_the_way_to_a_value() {
        let tree = tree(r#"{"users": [{"first name": "é", "2": 0, "ok": true}]}"#);
        let paths: Vec<_> = (0..6).map(|number| tree.path(number)).collect();
        assert_eq!(
            paths,
            [
                "",
                "users",
                "users[0]",
                "users[0][\"first name\"]",
                "users[0][\"2\"]",
                "users[0].ok"
            ]
        );
        assert_eq!(tree.around(3).collect::<Vec<_>>(), [2, 1, 0]);
        assert_eq!(tree.find("É"), [3]);
        assert_eq!(tree.find("users"), [1]);
        assert_eq!(tree.find(""), [] as [u32; 0]);
    }
}
