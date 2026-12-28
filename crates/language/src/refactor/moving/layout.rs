//! The shape of a file without understanding all of it: its words outside of comments,
//! its conditions such as `#if`, and where something new can go.

use std::ops::Range;

use super::super::line_start;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    Word,
    Text,
    Sign(u8),
}

/// A `namespace` or an `extern "C"`.
#[derive(Debug)]
struct Block {
    /// The namespaces around what is inside, from the outermost.
    path: Vec<String>,
    is_linkage: bool,
    close: usize,
}

#[derive(Debug)]
pub struct Layout<'a> {
    text: &'a str,
    tokens: Vec<(Token, Range<usize>)>,
    /// Where each line starts, and in how many conditions it is.
    lines: Vec<(usize, usize)>,
    /// The lines that keep a header from being read twice.
    guard: Option<(Range<usize>, usize)>,
    blocks: Vec<Block>,
}

/// What clangd calls a namespace without a name.
pub const UNNAMED: &str = "unnamed namespace";

fn is_part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

impl<'a> Layout<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut layout = Self {
            text,
            tokens: Vec::new(),
            lines: Vec::new(),
            guard: None,
            blocks: Vec::new(),
        };
        let directives = layout.read_tokens();
        layout.read_conditions(&directives);
        layout.read_blocks();
        layout
    }

    /// Fills in the tokens and answers with the directives.
    fn read_tokens(&mut self) -> Vec<Range<usize>> {
        let text = self.text;
        let bytes = text.as_bytes();
        let find = |from: usize, end: &str| {
            let found = text.get(from..).and_then(|rest| rest.find(end));
            found.map_or(bytes.len(), |at| from + at)
        };
        let mut directives = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let start = at;
            match bytes[at] {
                b'/' if bytes.get(at + 1) == Some(&b'/') => at = find(at, "\n"),
                b'/' if bytes.get(at + 1) == Some(&b'*') => {
                    at = (find(at + 2, "*/") + 2).min(bytes.len());
                }
                b'#' if text[line_start(text, at)..at].trim().is_empty() => {
                    at = find(at, "\n");
                    while text[..at].trim_end_matches('\r').ends_with('\\') && at < bytes.len() {
                        at = find(at + 1, "\n");
                    }
                    directives.push(start..at);
                }
                b'R' if bytes.get(at + 1) == Some(&b'"') => {
                    let open = find(at, "(");
                    let end = format!("){}\"", &text[(at + 2).min(open)..open]);
                    at = (find(open, &end) + end.len()).min(bytes.len());
                    self.tokens.push((Token::Text, start..at));
                }
                quote @ (b'"' | b'\'') => {
                    at += 1;
                    while at < bytes.len() && bytes[at] != quote && bytes[at] != b'\n' {
                        at += if bytes[at] == b'\\' { 2 } else { 1 };
                    }
                    at = (at + 1).min(bytes.len());
                    self.tokens.push((Token::Text, start..at));
                }
                byte if is_part(byte) => {
                    let is_number = byte.is_ascii_digit();
                    while at < bytes.len()
                        && (is_part(bytes[at])
                            || is_number
                                && bytes[at] == b'\''
                                && bytes.get(at + 1).is_some_and(|next| is_part(*next)))
                    {
                        at += 1;
                    }
                    if !is_number {
                        self.tokens.push((Token::Word, start..at));
                    }
                }
                byte => {
                    if !byte.is_ascii_whitespace() {
                        self.tokens.push((Token::Sign(byte), start..at + 1));
                    }
                    at += 1;
                }
            }
        }
        directives
    }

    fn read_conditions(&mut self, directives: &[Range<usize>]) {
        let text = self.text;
        let words = |range: &Range<usize>| text[range.start + 1..range.end].trim_start();
        let mut depth = 0usize;
        let mut changes = Vec::new();
        let mut first_end = None;
        for (index, range) in directives.iter().enumerate() {
            if words(range).starts_with("if") {
                depth += 1;
                changes.push((range.start, depth));
            } else if words(range).starts_with("endif") {
                depth = depth.saturating_sub(1);
                changes.push((range.end, depth));
                if depth == 0 && first_end.is_none() {
                    first_end = Some(index);
                }
            }
        }
        let starts = text.match_indices('\n').map(|(at, _)| at + 1);
        let mut changes = changes.into_iter().peekable();
        let mut depth = 0;
        for start in std::iter::once(0).chain(starts) {
            let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
            while let Some((_, new)) = changes.next_if(|(at, _)| *at < end) {
                depth = new;
            }
            self.lines.push((start, depth));
        }
        let guard = |name: &str| {
            let define = words(directives.get(1)?).strip_prefix("define")?.trim();
            (define == name && first_end? + 1 == directives.len()).then_some(())
        };
        if let Some(first) = directives.first() {
            if words(first).starts_with("pragma") && words(first).ends_with("once") {
                self.guard = Some((first.clone(), text.len()));
            } else if let Some(name) = words(first).strip_prefix("ifndef")
                && guard(name.trim()).is_some()
            {
                let last = &directives[directives.len() - 1];
                self.guard = Some((first.start..directives[1].end, last.start));
            }
        }
    }

    fn read_blocks(&mut self) {
        let mut open: Vec<Option<(Vec<String>, bool)>> = Vec::new();
        let word = |range: &Range<usize>| &self.text[range.clone()];
        for (index, (token, range)) in self.tokens.iter().enumerate() {
            match token {
                Token::Sign(b'{') => {
                    let path = open.iter().rev().flatten().next();
                    let path = path.map(|(path, _)| path.clone()).unwrap_or_default();
                    let before = &self.tokens[..index];
                    let block = match before {
                        [.., (Token::Word, first), (Token::Text, _)] if word(first) == "extern" => {
                            Some((path, true))
                        }
                        _ => namespace(self.text, before).map(|names| {
                            let names = names.into_iter().map(str::to_owned);
                            (path.into_iter().chain(names).collect(), false)
                        }),
                    };
                    open.push(block);
                }
                Token::Sign(b'}') => {
                    if let Some(Some((path, is_linkage))) = open.pop() {
                        self.blocks.push(Block {
                            path,
                            is_linkage,
                            close: range.start,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    /// How many conditions there are around a line that has nothing to do with them.
    fn usual_depth(&self) -> usize {
        match &self.guard {
            Some((_, end)) if *end < self.text.len() => 1,
            _ => 0,
        }
    }

    fn line(&self, at: usize) -> usize {
        self.lines.partition_point(|(start, _)| *start <= at) - 1
    }

    pub fn is_conditional(&self, at: usize) -> bool {
        self.lines[self.line(at)].1 > self.usual_depth()
    }

    /// Whether the words at these places are all that the text has with this name.
    pub fn has_other(&self, name: &str, known: &[Range<usize>]) -> bool {
        let mut words = self
            .tokens
            .iter()
            .filter(|(token, range)| *token == Token::Word && &self.text[range.clone()] == name);
        words.any(|(_, range)| !known.contains(range))
    }

    /// The first place of a word before `end`.
    pub fn place_of(&self, word: &str, end: usize) -> Option<Range<usize>> {
        let mut words = self
            .tokens
            .iter()
            .filter(|(token, _)| *token == Token::Word);
        let found = words.find(|(_, range)| &self.text[range.clone()] == word);
        found
            .map(|(_, range)| range.clone())
            .filter(|range| range.end <= end)
    }

    /// The words of a part.
    pub fn words(&self, part: Range<usize>) -> impl Iterator<Item = &'a str> {
        let inside = move |range: &Range<usize>| part.start <= range.start && range.end <= part.end;
        let words = self
            .tokens
            .iter()
            .filter(|(token, _)| *token == Token::Word);
        words
            .filter(move |(_, range)| inside(range))
            .map(|(_, range)| &self.text[range.clone()])
    }

    /// Where the next sign is.
    pub fn sign(&self, sign: u8, from: usize) -> Option<usize> {
        let mut tokens = self.tokens.iter();
        let found =
            tokens.find(|(token, range)| range.start >= from && *token == Token::Sign(sign));
        found.map(|(_, range)| range.start)
    }

    /// Where the body of a function begins, whose name ends here.
    pub fn body(&self, from: usize) -> Option<usize> {
        let mut depth = 0;
        for (token, range) in &self.tokens {
            if range.start < from {
                continue;
            }
            match token {
                Token::Sign(b'(' | b'[') => depth += 1,
                Token::Sign(b')' | b']') => depth -= 1,
                Token::Sign(b';') if depth == 0 => return None,
                Token::Sign(b'{') if depth == 0 => return Some(range.start),
                _ => {}
            }
        }
        None
    }

    /// `using` lines that are about the whole file.
    pub fn usings(&self) -> Vec<&'a str> {
        let mut depth = 0;
        let mut found = Vec::new();
        let mut is_start = true;
        for (index, (token, range)) in self.tokens.iter().enumerate() {
            match token {
                Token::Sign(b'{') => depth += 1,
                Token::Sign(b'}') => depth -= 1,
                Token::Word if is_start && depth == 0 && &self.text[range.clone()] == "using" => {
                    let rest = &self.tokens[index..];
                    let end = rest
                        .iter()
                        .position(|(token, _)| *token == Token::Sign(b';'));
                    let rest = &rest[..end.unwrap_or(0)];
                    // `using Real = double;` is a type of its own, which can move.
                    if let Some((_, last)) = rest.last()
                        && !rest.iter().any(|(token, _)| *token == Token::Sign(b'='))
                    {
                        found.push(&self.text[range.start..=last.end]);
                    }
                }
                _ => {}
            }
            is_start = matches!(token, Token::Sign(b';' | b'}' | b'{'));
        }
        found
    }

    /// Where something new goes at the end of a namespace, or of the file. The names are
    /// those that it still has to be put in.
    pub fn end(&self, namespace: &[String], is_cpp: bool) -> (usize, Vec<String>) {
        let mut blocks = self.blocks.iter().rev();
        let block = blocks.find(|block| match namespace {
            [] => block.is_linkage && block.path.is_empty() && !is_cpp,
            _ => !block.is_linkage && block.path == namespace,
        });
        if let Some(block) = block {
            // The end of `extern "C"` is in a condition of its own.
            let mut line = self.line(block.close);
            while line > 0 && self.lines[line].1 > self.usual_depth() {
                line -= 1;
                if self.lines[line].1 <= self.usual_depth() {
                    line += 1;
                    break;
                }
            }
            return (self.lines[line].0, Vec::new());
        }
        let end = self.guard.as_ref().map_or(self.text.len(), |(_, end)| *end);
        (end, namespace.to_vec())
    }

    /// Below the last `#include` that always counts, or where the first one would be.
    pub fn top(&self) -> usize {
        let is_include = |start: usize| {
            let line = self.text[start..].trim_start_matches([' ', '\t']);
            let rest = line.strip_prefix('#').map(str::trim_start);
            rest.is_some_and(|rest| rest.starts_with("include"))
        };
        let mut lines = self.lines.iter().rev();
        let usual = self.usual_depth();
        let last = lines.find(|(start, depth)| *depth <= usual && is_include(*start));
        let last = last.map(|(start, _)| *start);
        let last = last.or(self.guard.as_ref().map(|(range, _)| range.end - 1));
        last.map_or(0, |last| {
            let end = self.text[last..].find('\n');
            end.map_or(self.text.len(), |end| last + end + 1)
        })
    }
}

/// The names in `namespace a::b` before a `{`.
fn namespace<'a>(text: &'a str, before: &[(Token, Range<usize>)]) -> Option<Vec<&'a str>> {
    let mut names = Vec::new();
    for (token, range) in before.iter().rev() {
        match (token, &text[range.clone()]) {
            (Token::Word, "namespace") => {
                if names.is_empty() {
                    names.push(UNNAMED);
                }
                names.reverse();
                return Some(names);
            }
            (Token::Word, "inline") => {}
            (Token::Word, name) => names.push(name),
            (Token::Sign(b':'), _) => {}
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(text: &str, namespace: &[&str], is_cpp: bool) -> (usize, usize) {
        let namespace: Vec<_> = namespace.iter().map(|name| (*name).to_owned()).collect();
        let (at, left) = Layout::new(text).end(&namespace, is_cpp);
        (text[..at].matches('\n').count(), left.len())
    }

    #[test]
    fn finds_the_end_of_a_header() {
        let guarded = "// A\n#ifndef A_H\n#define A_H\n\nint a(void);\n\n#endif // A_H\n";
        assert_eq!(end(guarded, &[], false), (6, 0));
        assert_eq!(end("#pragma once\nint a;\n", &[], false), (2, 0));
        let shared = "#ifndef A\n#define A\n#ifdef __cplusplus\nextern \"C\" {\n#endif\nint a(void);\n#ifdef __cplusplus\n}\n#endif\n#endif\n";
        assert_eq!(end(shared, &[], false), (6, 0));
        assert_eq!(end(shared, &[], true), (9, 0));
    }

    #[test]
    fn finds_namespaces() {
        let text = "namespace a::b {\nint x{1};\n}\nnamespace a {\nnamespace b {\nvoid f() {}\n}\n}\nnamespace {\n}\n";
        assert_eq!(end(text, &["a", "b"], true), (6, 0));
        assert_eq!(end(text, &["a"], true), (7, 0));
        assert_eq!(end(text, &[UNNAMED], true), (9, 0));
        assert_eq!(end(text, &["c"], true), (10, 1));
    }

    #[test]
    fn finds_the_top() {
        let line = |text: &str| text[..Layout::new(text).top()].matches('\n').count();
        assert_eq!(
            line("#include <a>\n#ifdef X\n#include <b>\n#endif\nint a;\n"),
            1
        );
        assert_eq!(line("#ifndef A\n#define A\nint a;\n#endif\n"), 2);
        assert_eq!(line("#pragma once\n\nint a;\n"), 1);
        assert_eq!(line("int a;\n"), 0);
    }

    #[test]
    fn knows_words_from_comments() {
        let text =
            "// boat\nint boat = 1'000; /* boat */ char *s = \"boat\";\n#if 0\nint b;\n#endif\n";
        let layout = Layout::new(text);
        assert!(!layout.has_other("boat", std::slice::from_ref(&(12..16))));
        assert!(layout.has_other("boat", &[]));
        assert!(layout.is_conditional(text.find("int b;").unwrap()));
        assert!(!layout.is_conditional(12));
    }

    #[test]
    fn finds_using_lines() {
        let text = "using namespace std;\nusing std::cout;\nusing Real = double;\nvoid f() { using std::cin; }\n";
        let found = Layout::new(text).usings();
        assert_eq!(found, ["using namespace std;", "using std::cout;"]);
    }
}
