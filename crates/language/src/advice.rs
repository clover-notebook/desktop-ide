//! Advice about code that is right for the compiler, from Clang-Tidy, which is part of
//! clangd. A project chooses it in a file named `.clang-tidy`, which other editors read
//! too. Without one, clangd gives a few that are nearly never wrong.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::{fs, io};

use clover_words::t;
use lsp_types::{Diagnostic, NumberOrString, Position, TextEdit};

pub const FILE_NAME: &str = ".clang-tidy";

/// What a line can be at most before its rules get lines of their own.
const WIDEST: usize = 80;

/// A group of rules, in words for people.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Mistakes,
    Speed,
    Modern,
    Reading,
    Guidelines,
    Security,
}

impl Topic {
    pub const ALL: [Self; 6] = [
        Self::Mistakes,
        Self::Speed,
        Self::Modern,
        Self::Reading,
        Self::Guidelines,
        Self::Security,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mistakes => t("Likely mistakes"),
            Self::Speed => t("Slow code"),
            Self::Modern => t("Newer ways to write it"),
            Self::Reading => t("Easier to read"),
            Self::Guidelines => "C++ Core Guidelines",
            Self::Security => t("Secure coding by CERT"),
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Self::Mistakes => t("Such as a division that loses its rest"),
            Self::Speed => t("Such as a copy that nobody needs"),
            Self::Modern => t("Such as nullptr in place of NULL"),
            Self::Reading => t("Such as an else after a return"),
            Self::Guidelines => t("The strict rules of the makers of C++"),
            Self::Security => t("Such as a random number that can be guessed"),
        }
    }

    fn start(self) -> &'static str {
        match self {
            Self::Mistakes => "bugprone-",
            Self::Speed => "performance-",
            Self::Modern => "modernize-",
            Self::Reading => "readability-",
            Self::Guidelines => "cppcoreguidelines-",
            Self::Security => "cert-",
        }
    }

    /// Rules that complain about most code, however good it is.
    fn without(self) -> &'static [&'static str] {
        match self {
            Self::Mistakes => &["easily-swappable-parameters"],
            Self::Speed => &["enum-size"],
            Self::Modern => &["use-trailing-return-type"],
            Self::Reading => &[
                "braces-around-statements",
                "identifier-length",
                "implicit-bool-conversion",
                "magic-numbers",
                "uppercase-literal-suffix",
            ],
            Self::Guidelines => &["avoid-magic-numbers"],
            Self::Security => &[],
        }
    }
}

/// The file with the choices for this code, if there is one.
pub fn own_file(code: &Path) -> Option<PathBuf> {
    let folders = code.ancestors().skip(1);
    folders
        .map(|folder| folder.join(FILE_NAME))
        .find(|file| file.is_file())
}

/// clangd looks for the rules near a file. For code that it knows under another name,
/// this puts those of the real place there.
pub fn bring_rules(code: &Path, name: &Path) -> io::Result<()> {
    let folder = name.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let copy = folder.join(FILE_NAME);
    if let Some(own) = own_file(code) {
        fs::create_dir_all(folder)?;
        fs::write(copy, fs::read(own)?)
    } else if copy.exists() {
        fs::remove_file(copy)
    } else {
        Ok(())
    }
}

/// The rules in such a file. Later ones win, and `-` turns one off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    all: Vec<String>,
    /// Where they are in the text.
    place: Range<usize>,
}

impl Rules {
    /// `None` when changing them could lose something that a person wrote.
    pub fn read(text: &str) -> Option<Self> {
        let mut at = 0;
        let mut lines = Vec::new();
        for line in text.split_inclusive('\n') {
            lines.push((at, line));
            at += line.len();
        }
        let Some(first) = lines.iter().position(|(_, line)| is_key(line)) else {
            // Behind the line that can open such a file.
            let start = lines.first().filter(|(_, line)| line.trim_end() == "---");
            let start = start.map_or(0, |(_, line)| line.len());
            return Some(Self {
                all: Vec::new(),
                place: start..start,
            });
        };
        let start = lines[first].0;
        let more = lines[first + 1..].iter().take_while(|(_, line)| {
            // A list can start as far left as its name.
            line.starts_with([' ', '\t', '-']) && !line.starts_with("---") || line.trim().is_empty()
        });
        let count = 1 + more.count();
        let last = lines[first..first + count]
            .iter()
            .rfind(|(_, line)| !line.trim().is_empty())?;
        let end = last.0 + last.1.len();
        let value = &text[start..end];
        if value.contains('#') {
            return None;
        }
        let value = value.split_once(':')?.1.trim_start();
        let value = match value.strip_prefix(['>', '|']) {
            Some(block) => block.trim_start_matches(['-', '+']),
            None => value,
        };
        let all = value.split([',', '\n']).map(|rule| {
            let rule = rule.trim();
            let rule = rule.strip_prefix("- ").unwrap_or(rule);
            rule.trim().trim_matches(['"', '\'']).trim().to_owned()
        });
        // Anything else is more than a list of names.
        let all: Vec<String> = all.filter(|rule| !rule.is_empty()).collect();
        let is_name = |rule: &String| {
            rule.chars()
                .all(|char| char.is_ascii_alphanumeric() || "-_.*".contains(char))
        };
        all.iter().all(is_name).then_some(Self {
            all,
            place: start..end,
        })
    }

    pub fn has(&self, topic: Topic) -> bool {
        let rule = format!("{}*", topic.start());
        self.all.contains(&rule)
    }

    pub fn choose(&mut self, topic: Topic, on: bool) {
        if self.has(topic) == on {
            return;
        }
        let start = topic.start();
        // Single rules that someone turned off before stay off.
        let off: Vec<String> = match on {
            true => {
                let usual = topic.without().iter();
                let mut off: Vec<_> = usual.map(|rule| format!("-{start}{rule}")).collect();
                let own = self.all.iter().filter(|rule| {
                    rule.strip_prefix('-')
                        .is_some_and(|rule| rule.starts_with(start))
                });
                off.extend(
                    own.filter(|rule| !off.contains(rule))
                        .cloned()
                        .collect::<Vec<_>>(),
                );
                off
            }
            false => Vec::new(),
        };
        self.all
            .retain(|rule| !rule.trim_start_matches('-').starts_with(start));
        if on {
            self.all.push(format!("{start}*"));
            self.all.extend(off);
        }
    }

    /// Turns a single rule off, whatever turned it on.
    pub fn turn_off(&mut self, rule: &str) {
        self.all.retain(|known| known != rule);
        if self.all.is_empty() {
            // Any choice replaces the usual ones, which should stay.
            self.all.extend(USUAL.iter().map(|&rule| rule.to_owned()));
            self.all.retain(|known| known != rule);
        }
        let off = format!("-{rule}");
        if self.all.last() != Some(&off) {
            self.all.retain(|known| *known != off);
            self.all.push(off);
        }
    }

    /// The file with these rules in place of its own.
    pub fn put(&self, text: &str) -> String {
        let line = format!("Checks: '{}'\n", self.all.join(","));
        let mut words = line;
        if words.len() > WIDEST {
            // Clang-Tidy skips the spaces that this form puts in place of line ends.
            words = format!("Checks: >-\n  {}\n", self.all.join(",\n  "));
        }
        if text.contains("\r\n") {
            words = words.replace('\n', "\r\n");
        }
        format!(
            "{}{words}{}",
            &text[..self.place.start],
            &text[self.place.end..]
        )
    }
}

fn is_key(line: &str) -> bool {
    line.strip_prefix("Checks")
        .is_some_and(|rest| rest.trim_start().starts_with(':'))
}

/// What clangd checks when nobody chose anything.
const USUAL: &[&str] = &[
    "readability-misleading-indentation",
    "readability-deleted-default",
    "bugprone-integer-division",
    "bugprone-sizeof-expression",
    "bugprone-suspicious-missing-comma",
    "bugprone-unused-raii",
    "bugprone-unused-return-value",
    "misc-unused-using-decls",
    "misc-unused-alias-decls",
    "misc-definitions-in-headers",
];

/// The name of the rule behind a piece of advice.
pub fn rule(problem: &Diagnostic) -> Option<&str> {
    match &problem.code {
        Some(NumberOrString::String(code)) if problem.source.as_deref() == Some("clang-tidy") => {
            Some(code)
        }
        _ => None,
    }
}

/// The page that explains a rule.
pub fn page(rule: &str) -> Option<String> {
    let known = Topic::ALL.map(Topic::start).into_iter();
    let known = known.chain([
        "misc-",
        "concurrency-",
        "google-",
        "llvm-",
        "hicpp-",
        "clang-analyzer-",
    ]);
    let start = { known }.find(|start| rule.starts_with(start))?;
    let (group, name) = rule.split_at(start.len());
    let group = group.trim_end_matches('-');
    Some(format!(
        "https://clang.llvm.org/extra/clang-tidy/checks/{group}/{name}.html"
    ))
}

/// Turns a rule off for one line, with the comment that Clang-Tidy looks for. `line` is
/// the text of the line with this number.
pub fn accept(rule: &str, number: u32, line: &str, old_comments: bool) -> Option<TextEdit> {
    let line = line.trim_end_matches(['\r', '\n']);
    // A comment would end the macro here.
    if line.ends_with('\\') {
        return None;
    }
    let letters = |bytes: usize| line[..bytes].chars().count() as u32;
    let (at, text) = match line.find("NOLINT(") {
        Some(known) => {
            let end = known + line[known..].find(')')?;
            (letters(end), format!(",{rule}"))
        }
        None if old_comments => (letters(line.len()), format!(" /* NOLINT({rule}) */")),
        None => (letters(line.len()), format!(" // NOLINT({rule})")),
    };
    let place = Position::new(number, at);
    Some(TextEdit::new(lsp_types::Range::new(place, place), text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str) -> Vec<String> {
        Rules::read(text).unwrap().all
    }

    #[test]
    fn reads_every_form_of_the_list() {
        for text in [
            "Checks: '-*,bugprone-*'\nWarningsAsErrors: ''\n",
            "---\nChecks:   \"-*,bugprone-*\"\n",
            "User: me\nChecks: -*,bugprone-*",
            "Checks: >-\n  -*,\n  bugprone-*\n\nHeaderFilterRegex: '.*'\n",
            "Checks: |\n    -*,\n    bugprone-*,\n",
            "Checks:\n  - '-*'\n  - 'bugprone-*'\nUser: me\n",
            "Checks:\n- '-*'\n- bugprone-*\n",
            "Checks: '-*,\r\n  bugprone-*'\r\n",
        ] {
            assert_eq!(rules(text), ["-*", "bugprone-*"], "{text}");
        }
        assert_eq!(rules("User: me\n"), [""; 0]);
        // Rewriting these would lose the comment.
        assert_eq!(Rules::read("Checks:\n  - a-* # why\n"), None);
        assert_eq!(Rules::read("Checks: [a, b]\n"), None);
    }

    #[test]
    fn changes_only_the_rules() {
        let text = "---\nUser: me\nChecks: '-*,cert-*,-bugprone-branch-clone'\n# mine\nCheckOptions:\n  a: b\n";
        let mut rules = Rules::read(text).unwrap();
        assert!(rules.has(Topic::Security) && !rules.has(Topic::Mistakes));
        rules.choose(Topic::Mistakes, true);
        rules.choose(Topic::Security, false);
        assert_eq!(
            rules.put(text),
            "---\nUser: me\nChecks: >-\n  -*,\n  bugprone-*,\n  -bugprone-easily-swappable-parameters,\n  -bugprone-branch-clone\n# mine\nCheckOptions:\n  a: b\n"
        );
        let again = Rules::read(&rules.put(text)).unwrap();
        assert_eq!(again.all, rules.all);

        let mut rules = Rules::read("---\nUser: me\n").unwrap();
        rules.choose(Topic::Security, true);
        assert_eq!(
            rules.put("---\nUser: me\n"),
            "---\nChecks: 'cert-*'\nUser: me\n"
        );
        let mut rules = Rules::read("").unwrap();
        rules.choose(Topic::Security, true);
        assert_eq!(rules.put(""), "Checks: 'cert-*'\n");
    }

    #[test]
    fn turning_one_off_keeps_the_others() {
        let mut rules = Rules::read("").unwrap();
        rules.turn_off("bugprone-integer-division");
        assert_eq!(rules.all.len(), USUAL.len());
        assert!(!rules.all.contains(&"bugprone-integer-division".to_owned()));
        let mut rules = Rules::read("Checks: 'bugprone-*,-cert-a'").unwrap();
        rules.turn_off("bugprone-x");
        rules.turn_off("bugprone-x");
        assert_eq!(rules.all, ["bugprone-*", "-cert-a", "-bugprone-x"]);
    }

    #[test]
    fn accepts_one_line() {
        let accept = |line: &str, old| {
            let edit = accept("a-b", 3, line, old)?;
            Some((edit.range.start.character, edit.new_text))
        };
        assert_eq!(accept("é = 1;", false), Some((6, " // NOLINT(a-b)".into())));
        assert_eq!(accept("x;", true), Some((2, " /* NOLINT(a-b) */".into())));
        assert_eq!(accept("x; // NOLINT(c)", false), Some((14, ",a-b".into())));
        assert_eq!(accept("#define X 1 \\", false), None);
        assert_eq!(
            page("bugprone-integer-division").as_deref(),
            Some("https://clang.llvm.org/extra/clang-tidy/checks/bugprone/integer-division.html")
        );
        assert_eq!(page("clang-diagnostic-x"), None);
    }

    #[test]
    fn code_under_another_name_has_the_rules_of_its_place() {
        let place = tempfile::tempdir().unwrap();
        let notebook = place.path().join("project/notes/a.ccnb");
        let name = place.path().join("cache/cells/notebook.c");
        fs::create_dir_all(notebook.parent().unwrap()).unwrap();
        let own = place.path().join("project").join(FILE_NAME);
        fs::write(&own, "Checks: 'bugprone-*'\n").unwrap();

        bring_rules(&notebook, &name).unwrap();
        assert_eq!(
            fs::read(own_file(&name).unwrap()).unwrap(),
            fs::read(&own).unwrap()
        );

        fs::remove_file(&own).unwrap();
        bring_rules(&notebook, &name).unwrap();
        bring_rules(&notebook, &name).unwrap();
        assert_eq!(own_file(&name), None);
    }
}
