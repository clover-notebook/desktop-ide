//! Finds words that no chosen dictionary knows, and what they could be instead.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::OnceLock;

use spellbook::Dictionary;

use crate::words::{Word, of_comment, of_markdown};

/// More suggestions than this don't help anyone.
const MOST: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    British,
    French,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::British, Self::French];

    /// What the settings file says.
    pub fn id(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::British => "en-GB",
            Self::French => "fr",
        }
    }

    pub fn find(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.id() == id)
    }

    fn files(self) -> (&'static str, &'static str) {
        match self {
            Self::English => (
                include_str!("../data/en.aff"),
                include_str!("../data/en.dic"),
            ),
            Self::British => (
                include_str!("../data/en-GB.aff"),
                include_str!("../data/en-GB.dic"),
            ),
            Self::French => (
                include_str!("../data/fr.aff"),
                include_str!("../data/fr.dic"),
            ),
        }
    }
}

/// Words that programmers write and dictionaries lack.
fn programming() -> &'static HashSet<&'static str> {
    static ALL: OnceLock<HashSet<&str>> = OnceLock::new();
    ALL.get_or_init(|| {
        include_str!("../data/programming.txt")
            .split_whitespace()
            .collect()
    })
}

/// The dictionaries of the chosen languages. Making one takes a moment.
pub struct Speller {
    dictionaries: Vec<Dictionary>,
}

impl Speller {
    pub fn new(languages: &[Language]) -> Self {
        let made = languages.iter().filter_map(|language| {
            let (rules, words) = language.files();
            let made = Dictionary::new(rules, words);
            debug_assert!(made.is_ok(), "{language:?}");
            made.ok()
        });
        Self {
            dictionaries: made.collect(),
        }
    }

    /// Whether a language has the word, so that comments can be in several.
    pub fn knows(&self, word: &str) -> bool {
        let word = word.replace('’', "'");
        self.has(&word)
            // Names of things get an s, and French joins words, as in "l'appel".
            || word.split_once('\'').is_some_and(|(first, second)| {
                (second == "s" && self.has(first))
                    || (matches!(first.to_lowercase().as_str(),
                            "l" | "d" | "n" | "s" | "c" | "j" | "m" | "t" | "qu" | "lorsqu"
                            | "puisqu" | "jusqu" | "quoiqu") && self.has(second))
            })
    }

    fn has(&self, word: &str) -> bool {
        self.dictionaries.iter().any(|it| it.check(word))
            || programming().contains(word.to_lowercase().as_str())
    }

    /// What someone may have meant, the best first.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let word = word.replace('’', "'");
        let mut lists: Vec<_> = self
            .dictionaries
            .iter()
            .map(|dictionary| {
                let mut found = Vec::new();
                dictionary.suggest(&word, &mut found);
                found.into_iter()
            })
            .collect();
        // One of each language after the other, because nobody knows which was meant.
        let mut all: Vec<String> = Vec::new();
        loop {
            let round: Vec<_> = lists.iter_mut().filter_map(Iterator::next).collect();
            if round.is_empty() || all.len() >= MOST {
                break;
            }
            for word in round {
                if !all.contains(&word) {
                    all.push(word);
                }
            }
        }
        all.truncate(MOST);
        all
    }

    /// The unknown words in the comments of some code. `accepted` are the person's own.
    pub fn in_comments(
        &self,
        text: &str,
        comments: &[Range<usize>],
        accepted: &HashSet<String>,
    ) -> Vec<Range<usize>> {
        let names = names_outside(text, comments);
        let mut found = Vec::new();
        for comment in joined(text, comments) {
            let mut words = Vec::new();
            of_comment(&text[comment.clone()], comment.start, &mut words);
            self.unknown(text, &words, accepted, &names, &mut found);
        }
        found
    }

    pub fn in_markdown(&self, text: &str, accepted: &HashSet<String>) -> Vec<Range<usize>> {
        let mut words = Vec::new();
        of_markdown(text, &mut words);
        let mut found = Vec::new();
        // Each paragraph can be in another language.
        let is_same = |first: &Word, second: &Word| {
            !text[first.range.end..second.range.start].contains("\n\n")
        };
        for paragraph in words.chunk_by(is_same) {
            self.unknown(text, paragraph, accepted, &HashSet::new(), &mut found);
        }
        found
    }

    fn unknown(
        &self,
        text: &str,
        words: &[Word],
        accepted: &HashSet<String>,
        names: &HashSet<&str>,
        found: &mut Vec<Range<usize>>,
    ) {
        let count = words.len();
        let unknown: Vec<_> = words
            .iter()
            .filter(|it| {
                let word = &text[it.range.clone()];
                let has_capital = word.starts_with(char::is_uppercase);
                // In the middle of a sentence, a capital letter means a name.
                !(has_capital && !it.starts_sentence)
                    && !names.contains(word)
                    && !accepted.contains(&word.to_lowercase())
                    && !self.knows(word)
            })
            .collect();
        // Mostly unknown words mean another language, not that many mistakes.
        if unknown.len() > 2 && unknown.len() * 2 > count {
            return;
        }
        found.extend(unknown.into_iter().map(|it| it.range.clone()));
    }
}

/// Comments with `//` in lines below each other are one text.
fn joined(text: &str, comments: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut all: Vec<Range<usize>> = Vec::new();
    for comment in comments {
        match all.last_mut() {
            Some(last)
                if text[last.end..comment.start].trim().is_empty()
                    && text[last.end..comment.start].matches('\n').count() < 2 =>
            {
                last.end = comment.end;
            }
            _ => all.push(comment.clone()),
        }
    }
    all
}

/// Every name in the code: people write about them without marking them.
fn names_outside<'a>(text: &'a str, comments: &[Range<usize>]) -> HashSet<&'a str> {
    let mut names = HashSet::new();
    let mut at = 0;
    let ends = comments.iter().map(|it| (it.start, it.end));
    for (start, end) in ends.chain([(text.len(), text.len())]) {
        let code = &text[at..start.max(at)];
        let parts = code.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'));
        names.extend(parts.filter(|name| !name.is_empty()));
        at = end;
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked<'a>(speller: &Speller, code: &'a str) -> Vec<&'a str> {
        let comments = clover_project::todos::Comments::C.ranges(code);
        let found = speller.in_comments(code, &comments, &HashSet::from(["zorp".to_owned()]));
        found.into_iter().map(|range| &code[range]).collect()
    }

    #[test]
    fn marks_mistakes_and_not_code() {
        let speller = Speller::new(&[Language::English]);
        for (code, expected) in [
            ("// Adds teh numbers", vec!["teh"]),
            ("/* The recieved\n * mesage. */", vec!["recieved", "mesage"]),
            ("int speeed; // Wrnog in quotes: \"speeed\"", vec!["Wrnog"]),
            // Code, names, options, addresses, people.
            (
                "// uses strncpy_s, fooBar, `blorp`, blorp(), a.blorp and -fblorp",
                vec![],
            ),
            (
                "// int blorp = 3;\n// see https://blorp.net or src/blorp",
                vec![],
            ),
            (
                "/** @param blorp the value\n * @ref blorp\n * @author Blorp Zimb */",
                vec![],
            ),
            (
                "/** @code\n * blorp zimb\n * @endcode\n * blorp */",
                vec!["blorp"],
            ),
            ("// Thanks to Blorp. Zimbly done", vec!["Zimbly"]),
            (
                "// It doesn’t, the malloc's zorp, well-known mutexes",
                vec![],
            ),
            // Another language.
            ("// Diese Funktion berechnet alle Werte", vec![]),
            ("char *a = \"teh\";", vec![]),
        ] {
            assert_eq!(marked(&speller, code), expected, "{code}");
        }
    }

    #[test]
    fn knows_several_languages() {
        let both = Speller::new(&[Language::British, Language::French]);
        let french = "// Calcule l'énergie qu’il reste après chaque étape, sinon s'arrete";
        assert_eq!(marked(&both, french), ["s'arrete"]);
        assert!(both.knows("colour") && !both.knows("naïvetr"));
        assert!(Speller::new(&[Language::English]).knows("color"));
        assert!(both.suggest("arrete").contains(&"arrête".to_owned()));
        assert!(both.suggest("recieve").contains(&"receive".to_owned()));
        assert!(Speller::new(&[]).suggest("teh").is_empty());
    }

    #[test]
    fn reads_markdown() {
        let speller = Speller::new(&[Language::English]);
        let text = "# Teh title\n\nA [lnik](http://blorp.net) and `blorp`, <kbd>x</kbd> $blorp$.\n\n```c\nblorp\n```\n\n    blorp\n\n| Tabel | b |\n";
        let found = speller.in_markdown(text, &HashSet::new());
        let found: Vec<_> = found.into_iter().map(|range| &text[range]).collect();
        assert_eq!(found, ["Teh", "lnik", "Tabel"]);
    }
}
