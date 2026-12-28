//! Finds the words of a build file that can be paths.

use std::ops::Range;

use super::Kind;

#[derive(Debug, Default)]
pub(super) struct Word {
    /// Where it is in the text, without its quotes.
    pub range: Range<usize>,
    pub quoted: bool,
    /// Where its path starts, after an option such as `-I` and a variable.
    pub path_at: usize,
    /// The variable that it starts with.
    pub variable: Option<String>,
    /// The rest, as the build reads it.
    pub path: String,
    /// The variable that gets this value.
    pub assigned: Option<String>,
    /// Only a folder can be meant here.
    pub folder: bool,
    /// The name of a CMake file without its ending can be meant here.
    pub module: bool,
}

const FOLDER_OPTIONS: [&str; 6] = ["-isystem", "-iquote", "-I", "-L", "-C", "cd"];

struct Call {
    name: String,
    /// The variable that `set` changes.
    first: Option<String>,
    words: usize,
}

struct Reader<'a> {
    kind: Kind,
    source: &'a str,
    words: Vec<Word>,
    calls: Vec<Call>,
    /// The variable of the line in a Makefile.
    assigned: Option<String>,
    /// The last word before, on the same line.
    previous: String,
}

pub(super) fn words(kind: Kind, source: &str) -> Vec<Word> {
    let mut reader = Reader {
        kind,
        source,
        words: Vec::new(),
        calls: Vec::new(),
        assigned: None,
        previous: String::new(),
    };
    reader.read(0..source.len(), false);
    reader.words
}

impl Reader<'_> {
    fn read(&mut self, range: Range<usize>, quoted: bool) {
        let mut at = range.start;
        let mut line = at;
        while at < range.end {
            let rest = &self.source[at..range.end];
            let char = rest.chars().next().unwrap_or_default();
            let next = at + char.len_utf8();
            let length = self.length(rest);
            if length > 0 {
                self.word(at..at + length, quoted);
                at += length;
                continue;
            }
            match char {
                '#' if !quoted => at += rest.find('\n').unwrap_or(rest.len()),
                '"' | '\'' if !quoted && (char == '"' || self.kind != Kind::CMake) => {
                    let line = rest[1..].split('\n').next().unwrap_or_default();
                    let Some(end) = end_of_quote(line, char) else {
                        at = next;
                        continue;
                    };
                    let inside = next..next + end;
                    // A path with spaces, unless only its parts mean something.
                    if line[..end].contains(' ') {
                        self.whole(inside.clone());
                    }
                    self.read(inside, true);
                    at = next + end + 1;
                }
                '\\' => {
                    // The line goes on, so its variable stays.
                    at = next;
                    for ending in ["\r\n", "\n"] {
                        if self.source[at..].starts_with(ending) {
                            at += ending.len();
                            break;
                        }
                    }
                }
                '$' => {
                    // $(wildcard …) is a call, and $@ a name of one letter.
                    let one = self.source[next..range.end].chars().next();
                    at = next
                        + one.map_or(0, |one| {
                            if "({<".contains(one) {
                                0
                            } else {
                                one.len_utf8()
                            }
                        });
                }
                _ => {
                    match char {
                        '\n' if !quoted => {
                            self.assigned = None;
                            self.previous.clear();
                            line = next;
                        }
                        '=' if self.kind == Kind::Make && !quoted && self.assigned.is_none() => {
                            self.assigned = variable_before(&self.source[line..at]);
                        }
                        '(' if self.kind != Kind::Make && !quoted => self.calls.push(Call {
                            name: self.previous.to_lowercase(),
                            first: None,
                            words: 0,
                        }),
                        ')' if self.kind != Kind::Make && !quoted => drop(self.calls.pop()),
                        _ => {}
                    }
                    at = next;
                }
            }
        }
    }

    /// How long the word is that starts here.
    fn length(&self, text: &str) -> usize {
        let mut at = 0;
        while let Some(char) = text[at..].chars().next() {
            let rest = &text[at..];
            at += match char {
                '$' => match reference(rest) {
                    Some(name) => name.len() + 3,
                    None => break,
                },
                '\\' => match rest[1..].chars().next() {
                    None | Some('\n' | '\r') => break,
                    Some(next) if escapes(next) => 1 + next.len_utf8(),
                    Some(_) => 1,
                },
                '#' if at > 0 => 1,
                '[' | ']' if self.kind == Kind::Meson => break,
                char if char.is_whitespace() || "#\"'`()<>{};,:=|&!".contains(char) => break,
                char => char.len_utf8(),
            };
        }
        at
    }

    fn word(&mut self, range: Range<usize>, quoted: bool) {
        let source = self.source;
        let raw = &source[range.clone()];
        let folder = self.expects_folder();
        let assigned = match self.calls.last_mut() {
            Some(call) => {
                call.words += 1;
                match (&call.first, call.words) {
                    (_, 1) => {
                        call.first = Some(raw.to_owned());
                        None
                    }
                    (Some(first), _) if call.name == "set" => Some(first.clone()),
                    _ => None,
                }
            }
            None => self.assigned.clone(),
        };
        let module = self
            .calls
            .last()
            .is_some_and(|call| call.name == "include" && call.words == 1);
        self.previous = raw.to_owned();
        // Only texts are names of files in Meson.
        if self.kind == Kind::Meson && !quoted {
            return;
        }
        let option = FOLDER_OPTIONS[..5]
            .iter()
            .find(|option| raw.starts_with(**option) && raw.len() > option.len());
        let mut path_at = option.map_or(0, |option| option.len());
        let mut variable = None;
        if let Some(name) = reference(&raw[path_at..]) {
            path_at += name.len() + 3;
            variable = Some(name.to_owned());
            let rest = &raw[path_at..];
            if rest.starts_with(['/', '\\']) {
                path_at += 1;
            } else if !rest.is_empty() {
                // $(NAME).c can be anything.
                return;
            }
        }
        self.words.push(Word {
            range,
            quoted,
            path_at,
            variable,
            path: unescaped(&raw[path_at..]),
            assigned,
            folder: folder || option.is_some(),
            module,
        });
    }

    fn whole(&mut self, range: Range<usize>) {
        self.words.push(Word {
            path: unescaped(&self.source[range.clone()]),
            range,
            quoted: true,
            ..Word::default()
        });
    }

    fn expects_folder(&self) -> bool {
        let Some(call) = self.calls.last() else {
            return self.kind == Kind::Make && FOLDER_OPTIONS.contains(&self.previous.as_str());
        };
        match call.name.as_str() {
            "add_subdirectory" | "aux_source_directory" | "subdir" => call.words == 0,
            "include_directories" | "link_directories" => true,
            // The first is the program, which can be called like its folder.
            "target_include_directories" | "target_link_directories" => call.words > 0,
            _ => false,
        }
    }
}

/// The name in `$(NAME)` or `${NAME}` at the start of a text.
fn reference(text: &str) -> Option<&str> {
    let close = match text.get(..2)? {
        "$(" => ')',
        "${" => '}',
        _ => return None,
    };
    let name = &text[2..text.find(close)?];
    let simple = |char: char| char.is_alphanumeric() || "_-.".contains(char);
    (!name.is_empty() && name.chars().all(simple)).then_some(name)
}

/// The variable that a line of a Makefile changes, from its text before the `=`.
fn variable_before(line: &str) -> Option<String> {
    if line.starts_with('\t') {
        return None;
    }
    let name = line.trim_end_matches([':', '+', '?', '!']).trim();
    let name = name.split_whitespace().next_back()?;
    let simple = |char: char| char.is_alphanumeric() || "_-.".contains(char);
    name.chars().all(simple).then(|| name.to_owned())
}

fn end_of_quote(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    text.char_indices().find_map(|(at, char)| {
        let end = char == quote && !escaped;
        escaped = char == '\\' && !escaped;
        end.then_some(at)
    })
}

fn escapes(char: char) -> bool {
    " #()\"';$".contains(char)
}

fn unescaped(text: &str) -> String {
    let mut plain = String::new();
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        if char == '\\'
            && let Some(next) = chars.next_if(|next| escapes(*next))
        {
            plain.push(next);
        } else {
            plain.push(char);
        }
    }
    plain
}
