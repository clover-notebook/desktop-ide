//! Adds source files to what a `meson.build` builds, the way its author would.

use std::ops::Range;

use clover_cmake::sources::Added;

const SOURCES: [&str; 5] = [".c", ".cpp", ".cc", ".cxx", ".c++"];
const HEADERS: [&str; 5] = [".h", ".hpp", ".hh", ".hxx", ".h++"];
const MAKERS: [&str; 5] = [
    "executable",
    "library",
    "static_library",
    "shared_library",
    "both_libraries",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    Name,
    Sign,
    /// Where a line ends outside of brackets.
    End,
}

/// A part of the file, and how many brackets are open around it.
#[derive(Clone, Debug)]
struct Part {
    kind: Kind,
    /// Without the quotes of a text.
    range: Range<usize>,
    depth: usize,
}

struct Script<'a> {
    source: &'a str,
    parts: Vec<Part>,
}

/// What a target is made from: the parts between its brackets.
struct Target<'a> {
    name: &'a str,
    inside: Range<usize>,
}

impl<'a> Script<'a> {
    fn read(source: &'a str) -> Self {
        let mut parts = Vec::new();
        let (mut at, mut depth) = (0, 0_usize);
        while let Some(letter) = source[at..].chars().next() {
            let rest = &source[at..];
            let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
            let (kind, range, length) = if letter == '#' {
                at += rest.find('\n').unwrap_or(rest.len());
                continue;
            } else if let Some(text) = rest.strip_prefix("'''") {
                let length = text.find("'''").unwrap_or(text.len());
                (Kind::Text, at + 3..at + 3 + length, length + 6)
            } else if letter == '\'' {
                let mut is_escaped = false;
                let length = rest[1..].find(|letter| {
                    let ends = letter == '\n' || letter == '\'' && !is_escaped;
                    is_escaped = letter == '\\' && !is_escaped;
                    ends
                });
                let length = length.unwrap_or(rest.len() - 1);
                (Kind::Text, at + 1..at + 1 + length, length + 2)
            } else if is_word(letter) {
                let length = rest.find(|letter| !is_word(letter)).unwrap_or(rest.len());
                (Kind::Name, at..at + length, length)
            } else if letter == '\n' && depth == 0 {
                (Kind::End, at..at + 1, 1)
            } else if letter.is_whitespace() {
                at += letter.len_utf8();
                continue;
            } else {
                let length = letter.len_utf8();
                (Kind::Sign, at..at + length, length)
            };
            if matches!(letter, ')' | ']' | '}') {
                depth = depth.saturating_sub(1);
            }
            parts.push(Part { kind, range, depth });
            if matches!(letter, '(' | '[' | '{') {
                depth += 1;
            }
            at = (at + length).min(source.len());
        }
        Self { source, parts }
    }

    fn word(&self, part: usize) -> &'a str {
        self.parts
            .get(part)
            .map_or("", |part| &self.source[part.range.clone()])
    }

    fn is(&self, part: usize, kind: Kind) -> bool {
        self.parts.get(part).is_some_and(|part| part.kind == kind)
    }

    fn is_sign(&self, part: usize, sign: &str) -> bool {
        self.is(part, Kind::Sign) && self.word(part) == sign
    }

    fn targets(&self) -> Vec<Target<'a>> {
        let mut found = Vec::new();
        for at in 0..self.parts.len() {
            let is_call = self.is(at, Kind::Name)
                && MAKERS.contains(&self.word(at))
                && self.is_sign(at + 1, "(")
                && !(at > 0 && self.is_sign(at - 1, "."))
                && self.is(at + 2, Kind::Text);
            if !is_call {
                continue;
            }
            let depth = self.parts[at + 1].depth;
            let end = (at + 2..self.parts.len())
                .find(|&part| self.is_sign(part, ")") && self.parts[part].depth == depth);
            if let Some(end) = end {
                found.push(Target {
                    name: self.word(at + 2),
                    inside: at + 2..end,
                });
            }
        }
        found
    }

    /// The parts of a target that say its sources. Its first one is its name.
    fn sources_of(&self, target: &Target) -> Vec<usize> {
        let depth = self.parts[target.inside.start].depth;
        let mut option = None;
        let mut found = Vec::new();
        for part in target.inside.clone().skip(1) {
            let is_outside = self.parts[part].depth == depth;
            if is_outside && self.is_sign(part, ",") {
                option = None;
            } else if is_outside && self.is(part, Kind::Name) && self.is_sign(part + 1, ":") {
                option = Some(self.word(part));
            } else if option.is_none_or(|option| option == "sources") {
                found.push(part);
            }
        }
        found
    }

    /// The parts of each value that a variable gets.
    fn values(&self, name: &str) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        for at in 0..self.parts.len() {
            let is_start = at == 0 || self.is(at - 1, Kind::End);
            if !is_start || !self.is(at, Kind::Name) || self.word(at) != name {
                continue;
            }
            let equals = at + 1 + usize::from(self.is_sign(at + 1, "+"));
            if self.is_sign(equals, "=") {
                let end = (equals..self.parts.len()).find(|&part| self.is(part, Kind::End));
                found.push(equals + 1..end.unwrap_or(self.parts.len()));
            }
        }
        found
    }

    fn is_file(&self, part: usize) -> bool {
        let word = self.word(part);
        let ends = |ending: &&str| word.ends_with(ending);
        self.is(part, Kind::Text)
            && !word.contains('@')
            && (SOURCES.iter().any(ends) || HEADERS.iter().any(ends))
    }

    /// The variables between these parts. A name before a bracket is a function.
    fn variables(&self, parts: &[usize]) -> Vec<&'a str> {
        let names = parts
            .iter()
            .filter(|&&part| self.is(part, Kind::Name) && !self.is_sign(part + 1, "("));
        names.map(|&part| self.word(part)).collect()
    }
}

/// The programs and libraries that a file makes from sources.
pub fn targets(source: &str) -> Vec<String> {
    let script = Script::read(source);
    let names = script.targets().into_iter().map(|target| target.name);
    names
        .filter(|name| !name.contains('@') && !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The files of a target that are written out, also those from its variables.
pub fn files(source: &str, target: &str) -> Vec<String> {
    let script = Script::read(source);
    let mut found = Vec::new();
    for target in script.targets().iter().filter(|it| it.name == target) {
        let mut parts = script.sources_of(target);
        for name in script.variables(&parts) {
            parts.extend(script.values(name).into_iter().flatten());
        }
        let files = parts.into_iter().filter(|&part| script.is_file(part));
        found.extend(files.map(|part| script.word(part).to_owned()));
    }
    found
}

/// `files` are seen from the folder of the file, with `/`. Headers only join a list
/// that has some.
pub fn add(source: &str, target: &str, files: &[String]) -> Added {
    let script = Script::read(source);
    let targets = script.targets();
    let mut targets = targets.iter().filter(|it| it.name == target);
    let (Some(target), None) = (targets.next(), targets.next()) else {
        return Added::Unclear;
    };
    let parts = script.sources_of(target);
    let own: Vec<_> = parts
        .iter()
        .copied()
        .filter(|&part| script.is_file(part))
        .collect();
    if !own.is_empty() {
        return insert(&script, &own, files);
    }
    let variables = script.variables(&parts);
    for name in &variables {
        for value in script.values(name) {
            // A text alone would need brackets first.
            let is_inside = |part: &usize| script.parts[*part].depth > 0;
            let own: Vec<_> = value
                .filter(|&part| script.is_file(part))
                .filter(is_inside)
                .collect();
            if !own.is_empty() {
                return insert(&script, &own, files);
            }
        }
    }
    match parts.iter().all(|&part| script.is(part, Kind::Sign)) {
        true => insert(&script, &[target.inside.start], files),
        false => Added::Unclear,
    }
}

/// Puts the files after the last of those in a list.
fn insert(script: &Script, list: &[usize], files: &[String]) -> Added {
    let source = script.source;
    let is_header = |file: &str| HEADERS.iter().any(|ending| file.ends_with(ending));
    let has_headers = list.iter().any(|&part| is_header(script.word(part)));
    let new: Vec<_> = files
        .iter()
        .filter(|file| has_headers || !is_header(file))
        .filter(|file| !list.iter().any(|&part| script.word(part) == *file))
        .map(|file| format!("'{}'", file.replace('\\', "\\\\").replace('\'', "\\'")))
        .collect();
    let Some(&last) = list.last().filter(|_| !new.is_empty()) else {
        return Added::Automatic;
    };
    let range = &script.parts[last].range;
    let line = source[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let indent = &source[line..range.start - 1];
    let end = range.end + 1;
    // One file on each line stays so.
    if indent.is_empty() || !indent.trim().is_empty() {
        let text = format!("{}, {}{}", &source[..end], new.join(", "), &source[end..]);
        return Added::Text(text);
    }
    let ending = match source.contains("\r\n") {
        true => "\r\n",
        false => "\n",
    };
    let between = format!(",{ending}{indent}");
    let new = new.join(&between);
    let text = if script.is_sign(last + 1, ",") {
        let comma = script.parts[last + 1].range.end;
        let rest = source[comma..].lines().next().unwrap_or_default();
        // What someone wrote about the last file stays beside it.
        let at = match rest.trim().is_empty() || rest.trim_start().starts_with('#') {
            true => comma + rest.len(),
            false => comma,
        };
        format!("{}{ending}{indent}{new},{}", &source[..at], &source[at..])
    } else {
        let rest = source[end..].lines().next().unwrap_or_default();
        let comment = match rest.trim_start().starts_with('#') {
            true => rest,
            false => "",
        };
        format!(
            "{},{comment}{ending}{indent}{new}{}",
            &source[..end],
            &source[end + comment.len()..]
        )
    };
    Added::Text(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(source: &str, target: &str) -> String {
        let new = ["new.c".to_owned(), "new.h".to_owned()];
        match add(source, target, &new) {
            Added::Text(text) => text,
            other => panic!("{other:?}\n{source}"),
        }
    }

    #[test]
    fn keeps_the_way_that_a_list_is_written() {
        assert_eq!(
            added(
                "project('a', 'c')\nexecutable('app', 'main.c', c_args: ['-DX=a.c'])\n",
                "app"
            ),
            "project('a', 'c')\nexecutable('app', 'main.c', 'new.c', c_args: ['-DX=a.c'])\n"
        );
        assert_eq!(
            added(
                "executable(\n  'app',\n  'main.c', # first\n  install: true,\n)\n",
                "app"
            ),
            "executable(\n  'app',\n  'main.c', # first\n  'new.c',\n  install: true,\n)\n"
        );
        assert_eq!(
            added(
                "s = [\n  'a.c',\n  'a.h' # both\n]\napp = executable('app', s)\n",
                "app"
            ),
            "s = [\n  'a.c',\n  'a.h', # both\n  'new.c',\n  'new.h'\n]\napp = executable('app', s)\n"
        );
        assert_eq!(
            added(
                "s = files('a.c')\nif x\n  s += files('b.c')\nendif\nlibrary('l', sources: s)\n",
                "l"
            ),
            "s = files('a.c', 'new.c')\nif x\n  s += files('b.c')\nendif\nlibrary('l', sources: s)\n"
        );
        assert_eq!(
            added("executable('app', dependencies: d)", "app"),
            "executable('app', 'new.c', dependencies: d)"
        );
    }

    #[test]
    fn refuses_what_is_not_clear() {
        let new = ["new.c".to_owned()];
        for source in [
            "s = 'a.c'\nexecutable('app', s)\n",
            "executable('app', made_elsewhere)\n",
            "executable('app', find.process())\n",
            "executable('other', 'a.c')\n",
        ] {
            assert_eq!(add(source, "app", &new), Added::Unclear, "{source}");
        }
        let source = "executable('app', 'new.c')\n";
        assert_eq!(add(source, "app", &new), Added::Automatic);
    }

    #[test]
    fn finds_targets_and_their_files() {
        let source = "# executable('no', 'no.c')\ns = ['a.c', 'it''s']\nexecutable('app', s, 'main.c', link_with: static_library('part', 'p.c'))\nexecutable('@0@'.format(x), 'b.c')\n";
        assert_eq!(targets(source), ["app", "part"]);
        assert_eq!(files(source, "app"), ["main.c", "a.c"]);
        assert_eq!(files(source, "part"), ["p.c"]);
    }
}
