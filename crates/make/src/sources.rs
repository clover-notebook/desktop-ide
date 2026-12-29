//! Adds source files to what a Makefile builds, the way its author would.
//!
//! Only what the file itself says counts. Where a new file would also need a rule of
//! its own, or someone wrote the files into a command, nothing changes.

use std::collections::HashSet;
use std::ops::Range;

use clover_cmake::sources::Added;

const SOURCES: [&str; 5] = [".c", ".cpp", ".cc", ".cxx", ".c++"];

struct Variable<'a> {
    name: &'a str,
    value: Range<usize>,
}

struct Rule {
    /// As written, such as `$(APP)`.
    target: String,
    needs: Range<usize>,
    commands: String,
}

#[derive(Default)]
struct Makefile<'a> {
    source: &'a str,
    variables: Vec<Variable<'a>>,
    rules: Vec<Rule>,
}

impl<'a> Makefile<'a> {
    fn read(source: &'a str) -> Self {
        let mut file = Self {
            source,
            ..Default::default()
        };
        let mut at = 0;
        while at < source.len() {
            let start = at;
            // A line goes on after a backslash.
            loop {
                let line = source[at..]
                    .split_inclusive('\n')
                    .next()
                    .unwrap_or_default();
                at += line.len();
                if line.is_empty() || !line.trim_end_matches(['\n', '\r']).ends_with('\\') {
                    break;
                }
            }
            let line = &source[start..at];
            if line.starts_with('\t') {
                if let Some(rule) = file.rules.last_mut() {
                    rule.commands += line;
                }
                continue;
            }
            file.line(start, code(line));
        }
        file
    }

    fn line(&mut self, start: usize, line: &'a str) {
        let Some(sign) = outside(line, |rest| rest.starts_with(['=', ':'])) else {
            return;
        };
        let is_assignment = line[sign..].trim_start_matches(':').starts_with('=');
        if is_assignment {
            let equals = sign + line[sign..].find('=').unwrap_or(0) + 1;
            let name = line[..sign].trim_end_matches(['+', '?', '!', ':']).trim();
            let name = name.rsplit(char::is_whitespace).next().unwrap_or(name);
            self.variables.push(Variable {
                name,
                value: start + equals..start + line.len(),
            });
            return;
        }
        let needs = sign + 1 + usize::from(line[sign + 1..].starts_with(':'));
        // A rule with a pattern for some files, or a variable for one target.
        let rest = &line[needs..];
        let is_plain = outside(rest, |rest| rest.starts_with(['=', ':'])).is_none();
        let end = outside(rest, |rest| rest.starts_with(['|', ';'])).unwrap_or(rest.len());
        self.rules.push(Rule {
            target: match is_plain {
                true => line[..sign].trim().to_owned(),
                false => String::new(),
            },
            needs: start + needs..start + needs + end,
            commands: rest[end..].strip_prefix(';').unwrap_or_default().to_owned(),
        });
    }

    /// The plain words of a list, and the variables that it uses.
    fn words(&self, range: &Range<usize>) -> (Vec<Range<usize>>, Vec<&'a str>) {
        let text = &self.source[range.clone()];
        let (mut words, mut names) = (Vec::new(), Vec::new());
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            let length = outside(rest, |rest| rest.starts_with([' ', '\t', '\r', '\n']))
                .unwrap_or(rest.len());
            let word = &rest[..length];
            if word.contains('$') {
                names.extend(names_in(word));
            } else if !word.is_empty() && word != "\\" {
                words.push(range.start + at..range.start + at + length);
            }
            at += length.max(1);
        }
        (words, names)
    }

    /// The lists that a rule needs, its own first, and whatever Make looks for itself,
    /// such as `src/*.c`.
    fn lists(&self, rule: &Rule) -> (Vec<Vec<Range<usize>>>, Vec<String>) {
        let mut patterns = Vec::new();
        let mut seen = HashSet::new();
        let mut next = vec![rule.needs.clone()];
        let mut lists = Vec::new();
        while !next.is_empty() {
            let mut names = Vec::new();
            for range in std::mem::take(&mut next) {
                let text = &self.source[range.clone()];
                patterns.extend(self.patterns(text));
                let (words, used) = self.words(&range);
                lists.push(words);
                names.extend(used);
            }
            for name in names.into_iter().filter(|name| seen.insert(*name)) {
                let values = self.variables.iter().filter(|it| it.name == name);
                next.extend(values.map(|variable| variable.value.clone()));
            }
        }
        (lists, patterns)
    }

    /// What `$(wildcard …)` looks for. What a program finds gives an empty pattern.
    fn patterns(&self, text: &str) -> Vec<String> {
        let mut found = Vec::new();
        for (at, start) in text.match_indices("$(wildcard ") {
            let rest = &text[at + start.len()..];
            let end = outside(rest, |rest| rest.starts_with(')')).unwrap_or(rest.len());
            let words = self.expanded(&rest[..end]).unwrap_or_default();
            found.extend(words.split_whitespace().map(str::to_owned));
        }
        if text.contains("$(shell ") {
            found.push(String::new());
        }
        found
    }

    /// A text with the values of its variables, if each only gets one.
    fn expanded(&self, text: &str) -> Option<String> {
        let mut text = text.to_owned();
        for _ in 0..8 {
            let Some(start) = text.find("$(").or_else(|| text.find("${")) else {
                break;
            };
            let end = start + text[start..].find([')', '}'])?;
            let name = &text[start + 2..end];
            let mut values = self.variables.iter().filter(|it| it.name == name);
            let (value, None) = (values.next()?, values.next()) else {
                return None;
            };
            text.replace_range(start..=end, self.source[value.value.clone()].trim());
        }
        (!text.contains('$')).then_some(text)
    }

    /// What a rule makes, if that is one file with a clear name.
    fn name_of(&self, rule: &Rule) -> Option<String> {
        let name = self.expanded(&rule.target)?;
        let is_one = !name.is_empty() && !name.contains(['%', ' ', '\t', '\n']);
        let is_step = name.starts_with('.') && !name.contains('/') || object(&name).is_some();
        (is_one && !is_step).then_some(name)
    }

    fn targets(&self) -> Vec<(String, &Rule)> {
        let rules = self.rules.iter().filter_map(|rule| {
            let name = self.name_of(rule)?;
            // `clean` and `run` have commands too, but don't make a file.
            let makes = rule.commands.contains("$@")
                || rule.commands.contains(&rule.target) && rule.commands.contains(" -o");
            let (lists, patterns) = self.lists(rule);
            let has_code = lists.iter().flatten().any(|word| {
                let word = &self.source[word.clone()];
                is_source(word) || object(word).is_some()
            });
            (makes && (has_code || !patterns.is_empty())).then_some((name, rule))
        });
        rules.collect()
    }

    /// Whether the commands take whatever the rule needs.
    fn takes_all(&self, rule: &Rule) -> bool {
        let names_files = rule
            .commands
            .split_whitespace()
            .any(|word| !word.contains('$') && (is_source(word) || object(word).is_some()));
        let needs = &self.source[rule.needs.clone()];
        let is_same = names_in(needs).any(|name| {
            rule.commands.contains(&format!("$({name})"))
                || rule.commands.contains(&format!("${{{name}}}"))
        });
        let takes = rule.commands.contains("$^") || rule.commands.contains("$+");
        // Words beside a variable would be left out of a command with only that one.
        let is_all = is_same
            && self.words(&rule.needs).0.iter().all(|word| {
                let word = &self.source[word.clone()];
                !is_source(word) && object(word).is_none()
            });
        !names_files && (takes || is_all)
    }

    /// The object file of a source, beside those that a list already has.
    fn object_of(&self, file: &str, list: &[&str]) -> Option<String> {
        let (stem, extension) = file.rsplit_once('.')?;
        let mut known = list.iter().filter_map(|word| object(word));
        let ending = known.next_back()?.1;
        for rule in &self.rules {
            let needs = self.source[rule.needs.clone()].split_whitespace().next();
            let (Some((before, end)), Some(needs)) = (rule.target.split_once('%'), needs) else {
                continue;
            };
            let Some((front, back)) = needs.split_once('%') else {
                continue;
            };
            if end != ending || before.contains('$') || front.contains('$') {
                continue;
            }
            let inner = file
                .strip_prefix(front)
                .and_then(|it| it.strip_suffix(back));
            if let Some(inner) = inner {
                return Some(format!("{before}{inner}{end}"));
            }
        }
        // Make knows by itself how to build an object beside its source.
        let folder = |path: &str| path.rsplit_once('/').map(|(folder, _)| folder.to_owned());
        let is_beside = list.iter().any(|word| folder(word) == folder(file));
        let has_pattern = self
            .rules
            .iter()
            .any(|rule| rule.target.contains('%') && rule.target.ends_with(ending));
        (is_beside && !has_pattern && ending == ".o" && extension != "c++")
            .then(|| format!("{stem}.o"))
    }
}

/// A line without its comment and its end.
fn code(line: &str) -> &str {
    let end = outside(line, |rest| rest.starts_with('#')).unwrap_or(line.len());
    line[..end].trim_end()
}

/// The first place that fits and isn't inside of `$( )`.
fn outside(text: &str, fits: impl Fn(&str) -> bool) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, letter) in text.char_indices() {
        if depth == 0 && fits(&text[at..]) {
            return Some(at);
        }
        match letter {
            '(' | '{' => depth += 1,
            ')' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// The variables in `$(OBJS)`, `$(SRCS:.c=.o)` or `$(patsubst %.c,%.o,$(SRCS))`.
fn names_in(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices(['(', '{']).filter_map(|(at, _)| {
        let rest = &text[at + 1..];
        let is_name = |letter: char| letter.is_alphanumeric() || "_-.".contains(letter);
        let end = rest.find(|letter| !is_name(letter))?;
        (text[..at].ends_with('$') && end > 0 && rest[end..].starts_with([')', '}', ':']))
            .then_some(&rest[..end])
    })
}

fn is_source(word: &str) -> bool {
    !word.contains(['%', '*']) && SOURCES.iter().any(|ending| word.ends_with(ending))
}

/// `src/list` and `.o` for `src/list.o`.
fn object(word: &str) -> Option<(&str, &'static str)> {
    let endings = [".o", ".obj"].into_iter();
    let mut found = endings.filter_map(|ending| Some((word.strip_suffix(ending)?, ending)));
    found.next().filter(|_| !word.contains(['%', '*']))
}

/// Whether a pattern such as `src/*.c` finds a file.
fn fits(pattern: &str, file: &str) -> bool {
    let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
    pattern.split_once('*').is_some_and(|(front, back)| {
        let inner = file
            .strip_prefix(front)
            .and_then(|rest| rest.strip_suffix(back));
        inner.is_some_and(|inner| !inner.contains('/')) && !back.contains('*')
    })
}

/// The programs and libraries that a file makes from sources.
pub fn targets(source: &str) -> Vec<String> {
    let file = Makefile::read(source);
    file.targets().into_iter().map(|(name, _)| name).collect()
}

/// The files of a target that are written out. An object counts as a C file.
pub fn files(source: &str, target: &str) -> Vec<String> {
    let file = Makefile::read(source);
    let targets = file.targets();
    let rules = targets.iter().filter(|(name, _)| name == target);
    let mut found = Vec::new();
    for word in rules.flat_map(|(_, rule)| file.lists(rule).0).flatten() {
        let word = &source[word];
        match object(word) {
            Some((stem, _)) => {
                found.extend([".c", ".cpp", ".cc"].map(|ending| format!("{stem}{ending}")));
            }
            None if is_source(word) => found.push(word.to_owned()),
            None => {}
        }
    }
    found
}

/// `files` are seen from the folder of the Makefile, with `/`. Headers are left out.
pub fn add(source: &str, target: &str, files: &[String]) -> Added {
    let file = Makefile::read(source);
    let targets = file.targets();
    let mut rules = targets.iter().filter(|(name, _)| name == target);
    let (Some((_, rule)), None) = (rules.next(), rules.next()) else {
        return Added::Unclear;
    };
    let new: Vec<_> = files.iter().filter(|file| is_source(file)).collect();
    if new.is_empty() {
        return Added::Automatic;
    }
    let is_odd = |file: &&String| file.contains([' ', '#', '$', '%', ':', '(', ')', '\\']);
    if new.iter().any(is_odd) || !file.takes_all(rule) {
        return Added::Unclear;
    }
    let (lists, patterns) = file.lists(rule);
    if !patterns.is_empty() {
        let fits = |file: &&String| patterns.iter().any(|pattern| fits(pattern, file));
        return match new.iter().all(fits) {
            true => Added::Automatic,
            false => Added::Unclear,
        };
    }
    let of_kind = |is_wanted: fn(&str) -> bool| {
        lists.iter().find_map(|list| {
            let mut words = list
                .iter()
                .filter(|word| is_wanted(&source[(*word).clone()]));
            words.next_back().map(|last| (list, last))
        })
    };
    let (list, last, is_objects) = match of_kind(is_source) {
        Some((list, last)) => (list, last, false),
        None => match of_kind(|word| object(word).is_some()) {
            Some((list, last)) => (list, last, true),
            None => return Added::Unclear,
        },
    };
    // C and C++ often have lists and rules of their own.
    let ending = |path: &str| path.rsplit_once('.').map(|(_, ending)| ending.to_owned());
    let known = &source[last.clone()];
    if !is_objects && new.iter().any(|file| ending(file) != ending(known)) {
        return Added::Unclear;
    }
    let list: Vec<_> = list.iter().map(|word| &source[word.clone()]).collect();
    let mut names = Vec::new();
    for path in new {
        let name = match is_objects {
            true => file.object_of(path, &list),
            false => Some(path.clone()),
        };
        let Some(name) = name else {
            return Added::Unclear;
        };
        if !list.contains(&name.as_str()) {
            names.push(name);
        }
    }
    if names.is_empty() {
        return Added::Automatic;
    }
    // One file on each line stays so.
    let line = source[..last.start].rfind('\n').map_or(0, |at| at + 1);
    let indent = &source[line..last.start];
    let between = match !indent.is_empty() && indent.trim().is_empty() {
        true if source.contains("\r\n") => format!(" \\\r\n{indent}"),
        true => format!(" \\\n{indent}"),
        false => " ".to_owned(),
    };
    let new: String = names
        .iter()
        .map(|name| format!("{between}{name}"))
        .collect();
    Added::Text(format!(
        "{}{new}{}",
        &source[..last.end],
        &source[last.end..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(source: &str, target: &str, file: &str) -> String {
        match add(source, target, &[file.to_owned(), "src/new.h".to_owned()]) {
            Added::Text(text) => text,
            other => panic!("{other:?}\n{source}"),
        }
    }

    #[test]
    fn keeps_the_way_that_a_list_is_written() {
        assert_eq!(
            added("app: main.c a.c a.h\n\tcc -o $@ $^\n", "app", "new.c"),
            "app: main.c a.c new.c a.h\n\tcc -o $@ $^\n"
        );
        let rules = "OBJS = $(SRCS:.c=.o)\nAPP := tool\n$(APP): $(OBJS)\n\t$(CC) -o $@ $(OBJS)\nclean:\n\trm -f $(OBJS)\n";
        assert_eq!(
            added(
                &format!("SRCS = main.c \\\n       a.c # all\n{rules}"),
                "tool",
                "new.c"
            ),
            format!("SRCS = main.c \\\n       a.c \\\n       new.c # all\n{rules}")
        );
        assert_eq!(
            added(
                &format!("SRCS = \\\n\tmain.c \\\n\n{rules}"),
                "tool",
                "new.c"
            ),
            format!("SRCS = \\\n\tmain.c \\\n\tnew.c \\\n\n{rules}")
        );
    }

    #[test]
    fn names_objects_as_their_rule_does() {
        let source = "OBJS=build/main.o build/a.o\nbuild/%.o: src/%.c\n\tcc -c $< -o $@\nlib.a: $(OBJS)\n\tar rcs $@ $^\n";
        let new = added(source, "lib.a", "src/new.c");
        assert!(
            new.starts_with("OBJS=build/main.o build/a.o build/new.o\n"),
            "{new}"
        );
        assert_eq!(
            add(source, "lib.a", &["other/new.c".into()]),
            Added::Unclear
        );
        let source = "app: main.o a.o\n\tcc $^ -o app\n";
        assert_eq!(
            added(source, "app", "new.c"),
            "app: main.o a.o new.o\n\tcc $^ -o app\n"
        );
        assert_eq!(add(source, "app", &["src/new.c".into()]), Added::Unclear);
    }

    #[test]
    fn refuses_what_is_not_clear() {
        for source in [
            "app: main.c\n\tcc -o $@ main.c\n",
            "app: main.c\n\tcc -o $@ $<\n",
            "app: main.cpp\n\tc++ -o $@ $^\n",
            "SRCS = $(wildcard src/*.c)\napp: $(SRCS)\n\tcc -o $@ $^\n",
            "OBJS = a.o\napp: main.o $(OBJS)\n\tcc -o $@ main.o $(OBJS)\n",
        ] {
            assert_eq!(targets(source), ["app"], "{source}");
            assert_eq!(
                add(source, "app", &["new.c".into()]),
                Added::Unclear,
                "{source}"
            );
        }
    }

    #[test]
    fn leaves_what_make_finds_itself() {
        let source = "DIR = src\nSRCS = $(wildcard $(DIR)/*.c)\nOBJS = $(patsubst $(DIR)/%.c,build/%.o,$(SRCS))\napp: $(OBJS)\n\tcc -o $@ $^\n";
        assert_eq!(targets(source), ["app"]);
        assert_eq!(add(source, "app", &["src/new.c".into()]), Added::Automatic);
        assert_eq!(add(source, "app", &["src/a/new.c".into()]), Added::Unclear);
        let source = "app: $(shell find . -name '*.c')\n\tcc -o $@ $^\n";
        assert_eq!(add(source, "app", &["new.c".into()]), Added::Unclear);
    }

    #[test]
    fn finds_targets_and_their_files() {
        let source = "CC ?= cc\n.PHONY: all clean\nall: app\napp: main.c part.o\n\t$(CC) -o $@ $^\npart.o: part.c part.h\n\t$(CC) -c part.c\nrun: app\n\t./app\ntest: t.c\n\t$(CC) t.c -o test && ./test\ncount: main.c\n\twc main.c\n";
        assert_eq!(targets(source), ["app", "test"]);
        assert_eq!(
            files(source, "app"),
            ["main.c", "part.c", "part.cpp", "part.cc"]
        );
    }
}
