//! What CMake says about its own commands, variables, properties and modules. It comes
//! from the CMake of the computer, so it always fits the version that builds.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use clover_toolchain::process;
use clover_words::t;

use crate::tools::Tools;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Command,
    Variable,
    Property,
    Module,
}

impl Kind {
    const ALL: [Self; 4] = [Self::Command, Self::Variable, Self::Property, Self::Module];

    fn options(self) -> (&'static str, &'static str) {
        match self {
            Self::Command => ("--help-command-list", "--help-commands"),
            Self::Variable => ("--help-variable-list", "--help-variables"),
            Self::Property => ("--help-property-list", "--help-properties"),
            Self::Module => ("--help-module-list", "--help-modules"),
        }
    }
}

#[derive(Debug, Default)]
pub struct Help {
    /// Such as "3.28", for links.
    version: String,
    topics: BTreeMap<(Kind, String), String>,
}

impl Help {
    #[cfg(test)]
    pub(crate) fn of(topics: &[(Kind, &str, &str)]) -> Self {
        let topics = topics.iter();
        Self {
            version: "3.28".into(),
            topics: topics
                .map(|(kind, name, text)| ((*kind, (*name).to_owned()), (*text).to_owned()))
                .collect(),
        }
    }

    /// Starts CMake a few times, so call it away from the window. It reads nothing of
    /// a project.
    pub fn read(tools: &Tools) -> Self {
        let (major, minor) = tools.number;
        let mut topics = BTreeMap::new();
        for kind in Kind::ALL {
            let (list, texts) = kind.options();
            let (list, texts) = (ask(&tools.cmake, list), ask(&tools.cmake, texts));
            for (name, text) in divide(&list, &texts) {
                topics.insert((kind, name), text);
            }
        }
        Self {
            version: format!("{major}.{minor}"),
            topics,
        }
    }

    /// `CMAKE_<LANG>_FLAGS` counts as its names for C and C++. Other names with a part
    /// that stands for something are left out.
    pub fn names(&self, kind: Kind) -> Vec<String> {
        let topics = self.topics.keys().filter(|(of, _)| *of == kind);
        topics
            .flat_map(|(_, name)| {
                let languages = if name.contains("<LANG>") {
                    &["C", "CXX"][..]
                } else {
                    &[""]
                };
                languages
                    .iter()
                    .map(|language| name.replace("<LANG>", language))
            })
            .filter(|name| !name.contains(['<', '[']))
            .collect()
    }

    /// The topic for a name. `CMAKE_CXX_FLAGS` is described as `CMAKE_<LANG>_FLAGS`.
    fn topic(&self, kind: Kind, name: &str) -> Option<(&str, &str)> {
        if let Some(((_, name), text)) = self.topics.get_key_value(&(kind, name.to_owned())) {
            return Some((name, text));
        }
        let mut topics = self.topics.iter();
        topics.find_map(|((of, pattern), text)| {
            (*of == kind && pattern.contains('<') && fits(pattern, name))
                .then_some((&**pattern, &**text))
        })
    }

    /// A short explanation in Markdown: how it is written, what it does, and a link to
    /// everything else.
    pub fn explain(&self, kind: Kind, name: &str, first: Option<&str>) -> Option<String> {
        let (topic, text) = self.topic(kind, name)?;
        let mut parts = Vec::new();
        if kind == Kind::Command {
            let usage = usage(topic, text, first);
            let short: Vec<_> = usage.iter().take(MOST_USAGES).map(String::as_str).collect();
            if !short.is_empty() {
                parts.push(format!("```cmake\n{}\n```", short.join("\n")));
            }
        } else {
            parts.push(format!("```cmake\n{name}\n```"));
        }
        parts.push(summary(text));
        let page = match kind {
            Kind::Command => format!("command/{topic}"),
            Kind::Variable => format!("variable/{}", topic.replace(['<', '>'], "")),
            Kind::Module => format!("module/{topic}"),
            // They are in one folder for each thing that has properties.
            Kind::Property => "manual/cmake-properties.7".to_owned(),
        };
        let version = &self.version;
        parts.push(format!(
            "[CMake {version} documentation](https://cmake.org/cmake/help/v{version}/{page}.html)"
        ));
        parts.retain(|part| !part.is_empty());
        Some(parts.join("\n\n"))
    }

    /// What a list beside the text has room for: a line that says what it does, then how
    /// a command is written.
    pub fn brief(&self, kind: Kind, name: &str) -> Option<String> {
        let (topic, text) = self.topic(kind, name)?;
        let summary = summary(text);
        let first = summary.split("\n\n").next().unwrap_or_default();
        let mut words = first.split_whitespace().collect::<Vec<_>>().join(" ");
        if kind == Kind::Command {
            let usage = usage(topic, text, None);
            if let Some(usage) = usage.first() {
                words.push_str(&format!("\n\n```cmake\n{usage}\n```"));
            }
        }
        Some(words)
    }

    /// The words in capitals that a command knows, such as `PRIVATE`. `first` is its
    /// first argument, because `file(GLOB …)` knows others than `file(COPY …)`.
    pub fn keywords(&self, command: &str, first: Option<&str>) -> Vec<String> {
        let Some((_, text)) = self.topic(Kind::Command, command) else {
            return Vec::new();
        };
        let mut words: Vec<String> = usage(command, text, first)
            .iter()
            .flat_map(|usage| capitals(&usage[command.len()..]))
            .map(str::to_owned)
            .collect();
        words.extend(described(command, text, first));
        words.sort();
        words.dedup();
        words
    }
}

/// More would hide the explanation below them.
const MOST_USAGES: usize = 3;
const LONGEST_USAGE: usize = 40;
const LONGEST_SUMMARY: usize = 700;

fn ask(cmake: &Path, option: &str) -> String {
    let mut command = process::command(cmake);
    command.arg(option);
    match process::run(command, &AtomicBool::new(false)) {
        Ok(Some(answer)) if answer.status.success() => answer.output.replace("\r\n", "\n"),
        _ => String::new(),
    }
}

/// The text of each name in the list. A text starts with its name, underlined.
fn divide(list: &str, texts: &str) -> Vec<(String, String)> {
    let names: std::collections::HashSet<&str> = list.lines().map(str::trim).collect();
    let mut topics: Vec<(String, String)> = Vec::new();
    let mut lines = texts.lines().peekable();
    while let Some(line) = lines.next() {
        let is_title = names.contains(line)
            && lines.peek().is_some_and(|under| {
                under.len() >= line.len() && under.chars().all(|char| char == '-')
            });
        if is_title && !line.is_empty() {
            lines.next();
            topics.push((line.to_owned(), String::new()));
        } else if let Some((_, text)) = topics.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    topics
}

/// Whether a name can be written for a pattern such as `<LANG>_STANDARD`.
fn fits(pattern: &str, name: &str) -> bool {
    let Some((before, rest)) = pattern.split_once('<') else {
        return pattern == name;
    };
    let (Some(name), Some((_, after))) = (name.strip_prefix(before), rest.split_once('>')) else {
        return false;
    };
    let ends = name.char_indices().map(|(at, char)| at + char.len_utf8());
    ends.into_iter().any(|end| fits(after, &name[end..]))
}

/// The forms of a command that CMake shows, without examples if it has others.
fn usage(command: &str, text: &str, first: Option<&str>) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut lines = text.lines();
    let start = format!("{command}(");
    while let Some(line) = lines.next() {
        let words = line.trim_start();
        let words = words.strip_prefix(".. signature::").unwrap_or(words);
        let words = words.trim_start();
        // A sentence can start with the name too, but it isn't indented.
        if !words.starts_with(&start) || line.starts_with(&start) {
            continue;
        }
        let indent = line.len() - words.len();
        let mut whole = words.trim_end().to_owned();
        for _ in 0..LONGEST_USAGE {
            if depth(&whole) == 0 {
                break;
            }
            let Some(line) = lines.next() else { break };
            let spaces = line.len() - line.trim_start().len();
            whole.push('\n');
            whole.push_str(&line[indent.min(spaces)..]);
        }
        let whole = without_roles(whole);
        if depth(&whole) == 0 && !found.contains(&whole) {
            found.push(whole);
        }
    }
    let is_form = |usage: &String| usage.contains(['<', '[']);
    if found.iter().any(is_form) {
        found.retain(is_form);
    }
    if let Some(first) = first {
        let with: Vec<String> = found
            .iter()
            .filter(|usage| begins_with(&usage[start.len()..], first))
            .cloned()
            .collect();
        if !with.is_empty() {
            return with;
        }
    }
    found
}

/// Whether this is the first word inside of a form, or one of several in `{A | B}`.
fn begins_with(inside: &str, first: &str) -> bool {
    let end = match inside.starts_with('{') {
        true => inside.find('}'),
        false => inside.find([' ', ')', '\n']),
    };
    capitals(&inside[..end.unwrap_or(inside.len())]).any(|word| word == first)
}

/// Words that a form only calls `<options>` or `<type>`, as CMake does more and more
/// since version 4. They are in the list of explanations below it.
fn described(command: &str, text: &str, first: Option<&str>) -> Vec<String> {
    let mut found = Vec::new();
    for part in text.split("\n.. signature::").skip(1) {
        let is_inside = |line: &&str| line.is_empty() || line.starts_with(' ');
        let (form, below) = part.split_once('\n').unwrap_or((part, ""));
        let lines: Vec<&str> = below.lines().take_while(is_inside).collect();
        let forms = usage(command, &format!(" {form}\n{}", lines.join("\n")), None);
        let is_asked = forms.iter().any(|form| {
            let inside = &form[command.len() + 1..];
            (form.contains("<options>") || form.contains("<type>"))
                && first.is_none_or(|first| begins_with(inside, first))
        });
        if !is_asked {
            continue;
        }
        let depth = |line: &str| line.len() - line.trim_start().len();
        for lines in lines.windows(2) {
            let [name, below] = lines else { continue };
            let word = name
                .trim()
                .strip_prefix("``")
                .and_then(|name| name.strip_suffix("``"));
            if let Some(word) = word
                && depth(below) > depth(name)
            {
                found.extend(capitals(word).map(str::to_owned));
            }
        }
    }
    found
}

fn depth(text: &str) -> usize {
    text.chars().fold(0, |depth: usize, char| match char {
        '(' => depth + 1,
        ')' => depth.saturating_sub(1),
        _ => depth,
    })
}

/// Words in capitals. Those in `<…>` stand for something else, unless they are several
/// to choose from.
fn capitals(text: &str) -> impl Iterator<Item = &str> {
    let mut inside = false;
    let is_name = |char: char| char.is_ascii_alphanumeric() || char == '_';
    let mut words = Vec::new();
    let mut start = None;
    for (at, char) in text.char_indices().chain([(text.len(), ' ')]) {
        if is_name(char) {
            start = start.or(Some(at));
            continue;
        }
        if let Some(start) = start.take()
            && !inside
        {
            words.push(&text[start..at]);
        }
        inside = match char {
            '<' => {
                let rest = &text[at + 1..];
                !rest[..rest.find('>').unwrap_or(rest.len())].contains('|')
            }
            '>' => false,
            _ => inside,
        };
    }
    words.into_iter().filter(|word| {
        word.len() > 1
            && word.starts_with(|char: char| char.is_ascii_uppercase())
            && !word.contains(|char: char| char.is_ascii_lowercase())
    })
}

/// The first paragraphs, as Markdown.
fn summary(text: &str) -> String {
    let mut words = String::new();
    let mut since = None;
    for paragraph in text.split("\n\n") {
        let paragraph = paragraph.trim_matches('\n');
        if let Some(version) = paragraph.strip_prefix(".. versionadded:: ") {
            if words.is_empty() {
                since = since.or(version.lines().next());
            }
            continue;
        }
        let underlined = paragraph.lines().nth(1).is_some_and(|line| {
            !line.is_empty() && line.chars().all(|char| "^-\"'~=".contains(char))
        });
        if paragraph.is_empty() || paragraph.starts_with([' ', '.', '|', '+']) {
            continue;
        }
        // It announces a list or an example, which are left out.
        if paragraph.ends_with(':') && !words.is_empty() {
            break;
        }
        if underlined || words.len() + paragraph.len() > LONGEST_SUMMARY {
            if !words.is_empty() {
                break;
            }
            if underlined {
                continue;
            }
        }
        if !words.is_empty() {
            words.push_str("\n\n");
        }
        words.push_str(&plain(paragraph));
    }
    if let Some(version) = since {
        words.push_str(&t!("\n\nSince CMake {version}.", version = version.trim()));
    }
    words
}

/// Paragraphs of reStructuredText as Markdown.
fn plain(paragraph: &str) -> String {
    without_roles(paragraph.to_owned())
        .replace("``", "`")
        .replace("::", ":")
}

/// `:ref:`text <place>`` is only text here.
fn without_roles(mut text: String) -> String {
    let mut from = 0;
    while let Some(middle) = text[from..].find(":`").map(|at| from + at) {
        from = middle + 2;
        let is_role = |char: char| char.is_ascii_lowercase() || "_-:".contains(char);
        let start = text[..middle].trim_end_matches(is_role).len();
        let Some(length) = text[from..].find('`') else {
            break;
        };
        if !text[start..middle].starts_with(':') {
            continue;
        }
        let inside = &text[from..from + length];
        let shown = match inside.split_once('<') {
            Some((shown, _)) if !shown.trim().is_empty() => shown.trim(),
            _ => inside,
        };
        let end = from + length + 1;
        from = start + shown.len();
        text = format!("{}{shown}{}", &text[..start], &text[end..]);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "add_x\nfile\nset\n";
    const TEXTS: &str = "cmake-commands(7)\n*****\n\n* ``add_x()``\n\nadd_x\n-----\n\n.. versionadded:: 3.1\n\nAdd an ``x`` to the :ref:`target <Some Target>`.\n\n add_x(<name> [WIN32]\n       {PUBLIC | PRIVATE} [<item>...])\n\nMore about it.\n\nExamples\n^^^^^^^^\n\n add_x(app OLD)\n\nfile\n----\n\nWork with files.\n\n.. signature::\n  file(READ <filename> [OFFSET <offset>])\n\n  Read it.\n\n.. signature:: file({GLOB | GLOB_RECURSE} <out-var> [CONFIGURE_DEPENDS])\n\nset\n---\n\nSet it.\n";

    fn help() -> Help {
        let topics = divide(LIST, TEXTS).into_iter();
        let mut topics: BTreeMap<_, _> = topics
            .map(|(name, text)| ((Kind::Command, name), text))
            .collect();
        topics.insert(
            (Kind::Variable, "CMAKE_<LANG>_FLAGS".into()),
            "\nFlags for all.\n".into(),
        );
        Help {
            version: "3.28".into(),
            topics,
        }
    }

    #[test]
    fn explains_a_command() {
        assert_eq!(
            help().explain(Kind::Command, "add_x", None).unwrap(),
            "```cmake\nadd_x(<name> [WIN32]\n      {PUBLIC | PRIVATE} [<item>...])\n```\n\n\
             Add an `x` to the target.\n\nMore about it.\n\nSince CMake 3.1.\n\n\
             [CMake 3.28 documentation](https://cmake.org/cmake/help/v3.28/command/add_x.html)"
        );
        let glob = help().explain(Kind::Command, "file", Some("GLOB")).unwrap();
        assert!(
            glob.contains("GLOB_RECURSE") && !glob.contains("READ"),
            "{glob}"
        );
        assert!(help().explain(Kind::Command, "nothing", None).is_none());
        let brief = help().brief(Kind::Command, "add_x").unwrap();
        assert_eq!(brief.lines().next(), Some("Add an `x` to the target."));
    }

    #[test]
    fn finds_names_with_a_part_that_changes() {
        let text = help().explain(Kind::Variable, "CMAKE_CXX_FLAGS", None);
        assert!(text.unwrap().contains("Flags for all."));
        assert!(
            help()
                .explain(Kind::Variable, "CMAKE_CXX_FLAG", None)
                .is_none()
        );
        assert_eq!(
            help().names(Kind::Variable),
            ["CMAKE_C_FLAGS", "CMAKE_CXX_FLAGS"]
        );
        assert!(fits("<A>_X_<B>", "é_X_ü") && !fits("<A>_X_<B>", "_X_ü"));
    }

    #[test]
    fn knows_the_words_of_a_command() {
        assert!(capitals("(<t> <A1|B1> <C1> D1").eq(["A1", "B1", "D1"]));
        let help = help();
        assert_eq!(help.keywords("add_x", None), ["PRIVATE", "PUBLIC", "WIN32"]);
        assert_eq!(help.keywords("file", Some("READ")), ["OFFSET", "READ"]);
        let all = [
            "CONFIGURE_DEPENDS",
            "GLOB",
            "GLOB_RECURSE",
            "OFFSET",
            "READ",
        ];
        assert_eq!(help.keywords("file", None), all);
    }

    #[test]
    fn finds_words_that_are_only_in_the_explanations() {
        let text = "\nAdd one.\n\n.. signature::\n  add_y(<name> <options>... <sources>...)\n  \
                    :target: normal\n\n  Add ``y``.\n\n  ``WIN32``\n    A window. ``TRUE``\n\n  \
                    ``DEPENDS <file>``\n    First this.\n\n``OTHER``\n  Not of it.\n\n\
                    .. signature::\n  add_y(ALIAS <target>)\n\n  ``NEVER``\n    An example.\n";
        let help = Help::of(&[(Kind::Command, "add_y", text)]);
        assert_eq!(help.keywords("add_y", None), ["ALIAS", "DEPENDS", "WIN32"]);
        assert_eq!(help.keywords("add_y", Some("ALIAS")), ["ALIAS"]);
    }

    #[test]
    fn reads_the_cmake_of_this_computer() {
        let Some(tools) = crate::tools::find(&[], None) else {
            assert!(
                std::env::var_os("CI").is_none(),
                "GitHub's machines have CMake"
            );
            return;
        };
        let help = Help::read(&tools);
        for kind in Kind::ALL {
            assert!(help.names(kind).len() > 50, "{kind:?}");
        }
        for (kind, name) in [
            (Kind::Command, "target_link_libraries"),
            (Kind::Variable, "CMAKE_CXX_STANDARD"),
            (Kind::Property, "CXX_STANDARD"),
            (Kind::Module, "FindThreads"),
        ] {
            println!("{}\n", help.explain(kind, name, None).unwrap());
        }
        for name in help.names(Kind::Command) {
            assert!(
                !help
                    .explain(Kind::Command, &name, None)
                    .unwrap()
                    .contains(":ref:"),
                "{name}"
            );
        }
        let words = help.keywords("target_link_libraries", None);
        assert!(words.contains(&"PRIVATE".to_owned()), "{words:?}");
        let words = help.keywords("add_executable", None);
        assert!(words.contains(&"WIN32".to_owned()), "{words:?}");
    }
}
