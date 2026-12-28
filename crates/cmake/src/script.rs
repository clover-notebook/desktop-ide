//! Reads the text of a CMake file as commands and what they get, without running it.
//! The text can be unfinished, because someone is writing it.

use std::ops::Range;

#[derive(Debug, PartialEq, Eq)]
pub struct Call {
    pub name: Range<usize>,
    /// Between its parentheses, or up to the end of the text while one is missing.
    pub inside: Range<usize>,
    pub arguments: Vec<Argument>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Argument {
    /// Without its quotes.
    pub range: Range<usize>,
    pub quoted: bool,
}

/// What someone points at, or is writing.
#[derive(Debug, PartialEq, Eq)]
pub enum Place<'a> {
    Command(Range<usize>),
    /// The name in `${NAME}`, up to where it ends.
    Variable(Range<usize>),
    /// The argument with this number, whose text can still be empty.
    Argument(&'a Call, usize, Range<usize>),
}

#[derive(Debug)]
pub struct Script<'a> {
    pub source: &'a str,
    pub calls: Vec<Call>,
    comments: Vec<Range<usize>>,
}

impl<'a> Script<'a> {
    pub fn read(source: &'a str) -> Self {
        let mut script = Self {
            source,
            calls: Vec::new(),
            comments: Vec::new(),
        };
        let mut at = 0;
        while let Some(char) = script.char(at) {
            if char == '#' {
                at = script.comment(at);
            } else if is_name(char) {
                let end = script.end_of(at, is_name);
                let open = script.end_of(end, |char| char == ' ' || char == '\t');
                if script.char(open) == Some('(') {
                    at = script.call(at..end, open + 1);
                } else {
                    at = end;
                }
            } else {
                at += char.len_utf8();
            }
        }
        script
    }

    pub fn text(&self, range: &Range<usize>) -> &'a str {
        &self.source[range.clone()]
    }

    /// The name of a command, which can be written in any case.
    pub fn name(&self, call: &Call) -> String {
        self.text(&call.name).to_lowercase()
    }

    pub fn argument(&self, call: &Call, index: usize) -> Option<&'a str> {
        Some(self.text(&call.arguments.get(index)?.range))
    }

    /// What is around this place in the text. A word also counts from right after it.
    pub fn place(&self, offset: usize) -> Option<Place<'_>> {
        let in_comment = |range: &Range<usize>| range.start < offset && offset <= range.end;
        if self.comments.iter().any(in_comment) {
            return None;
        }
        if let Some(name) = self.variable(offset) {
            return Some(Place::Variable(name));
        }
        let holds = |range: &Range<usize>| range.start <= offset && offset <= range.end;
        for call in &self.calls {
            if holds(&call.name) {
                return Some(Place::Command(call.name.clone()));
            }
            if !holds(&call.inside) {
                continue;
            }
            let arguments = &call.arguments;
            if let Some(at) = arguments.iter().position(|it| holds(&it.range)) {
                return Some(Place::Argument(call, at, arguments[at].range.clone()));
            }
            let before = arguments.iter().take_while(|it| it.range.end < offset);
            return Some(Place::Argument(call, before.count(), offset..offset));
        }
        // A command whose parenthesis isn't written yet.
        let before = &self.source[..offset];
        let start = before.trim_end_matches(is_name).len();
        let line = before.rfind('\n').map_or(0, |at| at + 1);
        before[line.min(start)..start]
            .trim()
            .is_empty()
            .then(|| Place::Command(start..self.end_of(offset, is_name)))
    }

    fn variable(&self, offset: usize) -> Option<Range<usize>> {
        let in_name = |char: char| is_name(char) || "-+./".contains(char);
        let start = self.source[..offset].trim_end_matches(in_name).len();
        self.source[..start]
            .ends_with("${")
            .then(|| start..self.end_of(offset, in_name))
    }

    fn char(&self, at: usize) -> Option<char> {
        self.source[at..].chars().next()
    }

    fn end_of(&self, at: usize, belongs: impl Fn(char) -> bool) -> usize {
        let rest = &self.source[at..];
        at + rest.find(|char| !belongs(char)).unwrap_or(rest.len())
    }

    /// Where a comment ends, which starts here.
    fn comment(&mut self, at: usize) -> usize {
        let end = match self.bracket(at + 1) {
            Some((_, end)) => end,
            None => self.end_of(at, |char| char != '\n'),
        };
        self.comments.push(at..end);
        end
    }

    /// The inside and the end of a text such as `[=[ … ]=]`.
    fn bracket(&self, at: usize) -> Option<(Range<usize>, usize)> {
        let rest = self.source[at..].strip_prefix('[')?;
        let signs = rest.len() - rest.trim_start_matches('=').len();
        rest[signs..].strip_prefix('[')?;
        let start = at + signs + 2;
        let close = format!("]{}]", "=".repeat(signs));
        let length = self.source[start..].find(&close);
        let end = length.map_or(self.source.len(), |length| start + length);
        Some((start..end, (end + close.len()).min(self.source.len())))
    }

    /// Reads one call after its parenthesis, and says where it ends.
    fn call(&mut self, name: Range<usize>, start: usize) -> usize {
        let mut arguments = Vec::new();
        let (mut at, mut depth) = (start, 0);
        let mut end = None;
        while let Some(char) = self.char(at) {
            match char {
                '#' => at = self.comment(at),
                '(' => {
                    depth += 1;
                    at += 1;
                }
                ')' if depth == 0 => {
                    end = Some(at);
                    break;
                }
                ')' => {
                    depth -= 1;
                    at += 1;
                }
                '"' => {
                    let close = self.unescaped(at + 1, |char| char == '"');
                    arguments.push(Argument {
                        range: at + 1..close,
                        quoted: true,
                    });
                    at = (close + 1).min(self.source.len());
                }
                char if char.is_whitespace() || char == ';' => at += char.len_utf8(),
                _ => {
                    if let Some((range, after)) = self.bracket(at) {
                        arguments.push(Argument {
                            range,
                            quoted: true,
                        });
                        at = after;
                        continue;
                    }
                    let ends = |char: char| char.is_whitespace() || "()#\";".contains(char);
                    // Always goes on, also after a \ at the end.
                    let close = self.unescaped(at, ends).max(at + char.len_utf8());
                    arguments.push(Argument {
                        range: at..close,
                        quoted: false,
                    });
                    at = close;
                }
            }
        }
        let close = end.unwrap_or(self.source.len());
        self.calls.push(Call {
            name,
            inside: start..close,
            arguments,
        });
        end.map_or(close, |end| end + 1)
    }

    fn unescaped(&self, at: usize, ends: impl Fn(char) -> bool) -> usize {
        let mut escaped = false;
        let rest = &self.source[at..];
        let end = rest.char_indices().find(|&(_, char)| {
            let is_end = !escaped && ends(char);
            escaped = !escaped && char == '\\';
            is_end
        });
        at + end.map_or(rest.len(), |(at, _)| at)
    }
}

fn is_name(char: char) -> bool {
    char.is_ascii_alphanumeric() || char == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(marked: &str) -> String {
        let offset = marked.find('|').unwrap();
        let source = marked.replacen('|', "", 1);
        let script = Script::read(&source);
        match script.place(offset) {
            None => "nothing".into(),
            Some(Place::Command(range)) => format!("command {}", script.text(&range)),
            Some(Place::Variable(range)) => format!("variable {}", script.text(&range)),
            Some(Place::Argument(call, index, range)) => {
                format!("{} {index} {}", script.name(call), script.text(&range))
            }
        }
    }

    #[test]
    fn reads_commands() {
        let source = "# a(b)\nProject(x C) #[[ no(\n) ]]\nset(A \"b c;\\\"d\" [=[ ]] ]=] e\\ f;g)\nif((A) AND B)\n";
        let script = Script::read(source);
        let calls: Vec<_> = script
            .calls
            .iter()
            .map(|call| {
                let arguments = call.arguments.iter().map(|it| script.text(&it.range));
                (script.name(call), arguments.collect::<Vec<_>>())
            })
            .collect();
        assert_eq!(
            calls,
            [
                ("project".into(), vec!["x", "C"]),
                ("set".into(), vec!["A", "b c;\\\"d", " ]] ", "e\\ f", "g"]),
                ("if".into(), vec!["A", "AND", "B"]),
            ]
        );
    }

    #[test]
    fn knows_what_someone_points_at() {
        assert_eq!(at("add_|exe"), "command add_exe");
        assert_eq!(
            at("  add_exe|cutable(app main.c)"),
            "command add_executable"
        );
        assert_eq!(at("add_executable(app ma|in.c)"), "add_executable 1 main.c");
        assert_eq!(at("add_executable(app |)"), "add_executable 1 ");
        assert_eq!(at("add_executable(app main.c\n  |\n"), "add_executable 2 ");
        assert_eq!(at("set(A ${B|} c)"), "variable B");
        assert_eq!(at("set(A \"${|"), "variable ");
        assert_eq!(at("set(A b) # set(|)"), "nothing");
        assert_eq!(at("|"), "command ");
        assert_eq!(at("set(A \"x|"), "set 1 x");
    }

    #[test]
    fn reads_anything() {
        let source = "é(\"é\\\" ${é} [=[é]] #é\n[[é]] \\é)#[[é\\";
        for (at, _) in source.char_indices() {
            for part in [&source[at..], &source[..at]] {
                let script = Script::read(part);
                for (at, _) in part.char_indices() {
                    script.place(at);
                }
            }
        }
    }
}
