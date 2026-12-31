//! Finds characters that aren't what they seem: those that nobody sees, spaces that aren't
//! the usual one, and letters and signs that only look like the ones that code needs. They
//! come along with text from web pages, and can make code look harmless that isn't.

use std::ops::Range;

use crate::words::{Kind as Word, split};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Turns the direction of the text after it, so code shows in another order than the
    /// compiler reads it.
    Turn,
    /// Can't be seen at all.
    Nothing,
    Space,
    /// Looks like this usual one.
    LooksLike(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hidden {
    pub range: Range<usize>,
    pub letter: char,
    pub kind: Kind,
}

/// What a text is, because a typographic space is a mistake only in some.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text {
    C,
    /// Data, or the file of a build tool.
    Strict,
    /// For people.
    Prose,
}

impl Hidden {
    /// Its number, such as `U+200B`.
    pub fn name(&self) -> String {
        format!("U+{:04X}", u32::from(self.letter))
    }

    /// What belongs in its place.
    pub fn usual(&self) -> String {
        match self.kind {
            Kind::Turn | Kind::Nothing => String::new(),
            Kind::Space => " ".to_owned(),
            Kind::LooksLike(usual) => usual.to_string(),
        }
    }
}

/// All of a text, in their order.
pub fn find(text: &str, about: Text) -> Vec<Hidden> {
    // Most code has nothing but ASCII, which this sees at once.
    if text.is_ascii() {
        return Vec::new();
    }
    let mut all = unseen(text);
    match about {
        Text::Prose => {}
        Text::Strict => all.extend(find_all(text, 0, |letter| {
            is_odd_space(letter).then_some(Kind::Space)
        })),
        Text::C => {
            for word in split(text) {
                if !matches!(word.kind, Word::Text | Word::Letter) {
                    all.extend(in_code(&text[word.range.clone()], word.range.start));
                }
            }
        }
    }
    all.sort_by_key(|found| found.range.start);
    all
}

fn find_all(
    text: &str,
    start: usize,
    kind: impl Fn(char) -> Option<Kind>,
) -> impl Iterator<Item = Hidden> {
    text.char_indices().filter_map(move |(at, letter)| {
        Some(Hidden {
            range: start + at..start + at + letter.len_utf8(),
            letter,
            kind: kind(letter)?,
        })
    })
}

/// Outside of comments and texts in quotes.
fn in_code(word: &str, start: usize) -> Vec<Hidden> {
    let mut all = Vec::new();
    // The splitter takes every letter outside of ASCII for one of a name, also spaces.
    let mut at = start;
    for name in word.split_inclusive(|letter: char| !letter.is_alphanumeric() && letter != '_') {
        // One in another alphabet is fine. One that mixes two is hard to tell from another.
        let is_mixed = name.bytes().any(|byte| byte.is_ascii_alphabetic());
        all.extend(find_all(name, at, |letter| {
            if is_odd_space(letter) {
                return Some(Kind::Space);
            }
            let twin = sign_like(letter).or_else(|| letter_like(letter).filter(|_| is_mixed));
            twin.map(Kind::LooksLike)
        }));
        at += name.len();
    }
    all
}

/// Those that can't be seen, except where a language or an emoji needs them.
fn unseen(text: &str) -> Vec<Hidden> {
    let mut found = Vec::new();
    let mut before = None;
    let mut letters = text.char_indices().peekable();
    // Tags spell the name of a region after a black flag, up to their own end.
    let mut is_in_flag = false;
    while let Some((at, letter)) = letters.next() {
        let after = letters.peek().map(|(_, letter)| *letter);
        let is_tag = matches!(letter, '\u{e0000}'..='\u{e007f}');
        is_in_flag = is_tag && (is_in_flag || before == Some('\u{1f3f4}'));
        let is_usual = |it: Option<char>| it.is_none_or(|it| it.is_ascii());
        let kind = match letter {
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => Some(Kind::Turn),
            // Texts in Arabic and Hebrew use these beside numbers and signs.
            '\u{61c}' | '\u{200e}' | '\u{200f}' => {
                let is_needed = [before, after].into_iter().flatten().any(goes_left);
                (!is_needed).then_some(Kind::Turn)
            }
            // The first character of a file can say how the file is encoded.
            '\u{feff}' => (at > 0).then_some(Kind::Nothing),
            '\u{ad}'
            | '\u{34f}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180e}'
            | '\u{200b}'
            | '\u{2060}'..='\u{2064}'
            | '\u{206a}'..='\u{206f}'
            | '\u{3164}'
            | '\u{ffa0}' => Some(Kind::Nothing),
            // They join or part the letters of Persian and Hindi, and the people of an emoji.
            '\u{200c}' | '\u{200d}' => {
                (is_usual(before) || is_usual(after)).then_some(Kind::Nothing)
            }
            // They choose how the character before them looks. `1️⃣` has one after a digit.
            '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}' => {
                (is_usual(before) && after != Some('\u{20e3}')).then_some(Kind::Nothing)
            }
            _ => (is_tag && !is_in_flag).then_some(Kind::Nothing),
        };
        found.extend(kind.map(|kind| Hidden {
            range: at..at + letter.len_utf8(),
            letter,
            kind,
        }));
        before = Some(letter);
    }
    found
}

fn goes_left(letter: char) -> bool {
    matches!(letter, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
        && letter != '\u{61c}'
}

fn is_odd_space(letter: char) -> bool {
    matches!(
        letter,
        '\u{85}' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// C has none of these signs, so each stands for another one.
fn sign_like(letter: char) -> Option<char> {
    Some(match letter {
        '\u{37e}' => ';',
        '“' | '”' | '„' | '«' | '»' | '″' => '"',
        '‘' | '’' | '´' | '′' => '\'',
        '‚' => ',',
        '–' | '—' | '−' | '‐' | '‑' => '-',
        '∗' => '*',
        '⁄' | '∕' => '/',
        '∣' | 'ǀ' => '|',
        '！'..='～' => char::from_u32(u32::from(letter) - 0xfee0)?,
        _ => return None,
    })
}

/// Letters of other alphabets that look the same in most fonts.
fn letter_like(letter: char) -> Option<char> {
    const PAIRS: [(&str, &str); 2] = [
        (
            "аеорсухіјѕԁһԛԝӏАВЕКМНОРСТХІЈЅ",
            "aeopcyxijsdhqwlABEKMHOPCTXIJS",
        ),
        ("οΑΒΕΖΗΙΚΜΝΟΡΤΥΧ", "oABEZHIKMNOPTYX"),
    ];
    PAIRS.iter().find_map(|(others, usual)| {
        let at = others.chars().position(|other| other == letter)?;
        usual.chars().nth(at)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, about: Text) -> Vec<(String, Kind)> {
        let all = find(text, about).into_iter();
        all.map(|it| {
            assert!(text[it.range.clone()].starts_with(it.letter));
            (it.name(), it.kind)
        })
        .collect()
    }

    #[test]
    fn finds_what_nobody_sees() {
        let code = "if (is_admin) {\u{202e} // \u{2066}\u{200b}\nint a\u{200d}b = 1;\n";
        let names: Vec<_> = found(code, Text::C)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, ["U+202E", "U+2066", "U+200B", "U+200D"]);
        assert_eq!(
            found("puts(\"a\u{ad}\");", Text::C),
            [("U+00AD".into(), Kind::Nothing)]
        );
        assert_eq!(found("ab\u{feff}", Text::Prose).len(), 1);
        // A hidden message in tags.
        assert_eq!(
            found("hi\u{e0068}\u{e0069}", Text::Prose),
            [
                ("U+E0068".into(), Kind::Nothing),
                ("U+E0069".into(), Kind::Nothing)
            ]
        );
    }

    #[test]
    fn leaves_languages_and_emoji_alone() {
        let flag = "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
        for text in [
            "\u{feff}int x;",
            "// 👩\u{200d}💻 ❤\u{fe0f} 1\u{fe0f}\u{20e3}",
            "// می\u{200c}خواهم",
            "// العدد\u{200f} 5",
            flag,
            "// Attention\u{a0}! « Привет »",
            "printf(\"%s\u{a0}: “été”\");",
            "int größe = длина + 名前;",
            "double Δt = 2 * π;",
        ] {
            assert_eq!(found(text, Text::C), [], "{text}");
        }
        assert_eq!(found("Attention\u{a0}! “a”", Text::Prose), []);
    }

    #[test]
    fn finds_what_code_can_not_use() {
        let code = "int\u{a0}а1 = 2\u{37e} puts(“hi”);";
        let all: Vec<_> = found(code, Text::C).into_iter().map(|it| it.1).collect();
        // The first letter of a1 is Cyrillic, but alone it could be a word of that language.
        let quote = Kind::LooksLike('"');
        assert_eq!(all, [Kind::Space, Kind::LooksLike(';'), quote, quote]);
        let mixed = found("cоunt", Text::C);
        assert_eq!(mixed, [("U+043E".into(), Kind::LooksLike('o'))]);
        assert_eq!(found("（１）", Text::C)[1].1, Kind::LooksLike('1'));
        assert_eq!(found("{\u{a0}\"a\": 1}", Text::Strict)[0].1, Kind::Space);
    }

    #[test]
    fn puts_the_usual_ones_there() {
        let mut code = "x\u{200b} =\u{a0}“a”\u{37e}".to_owned();
        for it in find(&code, Text::C).into_iter().rev() {
            code.replace_range(it.range.clone(), &it.usual());
        }
        assert_eq!(code, "x = \"a\";");
    }
}
