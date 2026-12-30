//! Where a line starts and ends. Arabic is read from right to left, so its
//! window is arranged the other way around. Code, data and drawings stay as they
//! are in every language and use the left and the right side themselves.

use clover_words::language;
use gpui_kit::{prelude::*, *};

pub fn is_right_to_left() -> bool {
    language().is_right_to_left()
}

/// `s` is the side where a line starts and `e` the one where it ends.
pub trait Sides: Styled {
    fn ps(self, space: impl Into<DefiniteLength> + Clone) -> Self {
        match is_right_to_left() {
            true => self.pr(space),
            false => self.pl(space),
        }
    }

    fn pe(self, space: impl Into<DefiniteLength> + Clone) -> Self {
        match is_right_to_left() {
            true => self.pl(space),
            false => self.pr(space),
        }
    }

    fn me(self, space: impl Into<Length> + Clone) -> Self {
        match is_right_to_left() {
            true => self.ml(space),
            false => self.mr(space),
        }
    }

    fn start(self, space: impl Into<Length> + Clone) -> Self {
        match is_right_to_left() {
            true => self.right(space),
            false => self.left(space),
        }
    }

    fn end(self, space: impl Into<Length> + Clone) -> Self {
        match is_right_to_left() {
            true => self.left(space),
            false => self.right(space),
        }
    }

    fn border_start(self) -> Self {
        match is_right_to_left() {
            true => self.border_r_1(),
            false => self.border_l_1(),
        }
    }

    fn border_end(self) -> Self {
        match is_right_to_left() {
            true => self.border_l_1(),
            false => self.border_r_1(),
        }
    }

    /// Puts the parts of a row where it ends.
    fn at_end(mut self) -> Self {
        self.style().justify_content = Some(JustifyContent::FlexEnd);
        self
    }

    fn text_start(self) -> Self {
        match is_right_to_left() {
            true => self.text_right(),
            false => self.text_left(),
        }
    }

    fn text_end(self) -> Self {
        match is_right_to_left() {
            true => self.text_left(),
            false => self.text_right(),
        }
    }
}

impl<T: Styled> Sides for T {}

/// Words that may need several lines. The window toolkit breaks a text from right
/// to left at its wrong end, so there each word is a part of its own.
pub fn flowing(words: SharedString) -> AnyElement {
    if !is_right_to_left() || !words.contains(is_arabic) {
        return unbroken(words).into_any_element();
    }
    let lines = words.split('\n').map(|line| {
        let pieces = pieces(line).into_iter();
        div()
            .flex()
            .flex_row_reverse()
            .flex_wrap()
            .gap_x(relative_space())
            .min_h(relative(1.))
            .children(pieces.map(|piece| div().max_w_full().child(from_the_right(&piece))))
    });
    div().w_full().children(lines).into_any_element()
}

/// By the rules of Unicode, a line may end between the signs of "C++".
fn unbroken(words: SharedString) -> SharedString {
    if words.contains("C++") {
        // Has no width and keeps its neighbors together.
        words.replace("C++", "C+\u{2060}+").into()
    } else {
        words
    }
}

/// The same for parts of the toolkit that only take a text: with at most this many
/// letters in a line, it has nothing to break.
pub fn in_lines(words: &str, most: usize) -> String {
    if !is_right_to_left() || !words.contains(is_arabic) {
        return words.to_owned();
    }
    let mut lines = vec![String::new()];
    for piece in pieces(words) {
        let line = lines.last_mut().expect("there is always a line");
        let length = line.chars().count() + 1 + piece.chars().count();
        if line.is_empty() {
            *line = piece;
        } else if length <= most {
            *line = format!("{line} {piece}");
        } else {
            lines.push(piece);
        }
    }
    let lines: Vec<_> = lines.iter().map(|line| from_the_right(line)).collect();
    lines.join("\n")
}

pub fn has_arabic(words: &str) -> bool {
    words.contains(|letter: char| is_arabic(letter) && letter.is_alphabetic())
}

/// The same for Markdown, where a line ends with two spaces. Code stays as it is.
pub fn in_marked_lines(source: String, most: usize) -> String {
    if !has_arabic(&source) {
        return source;
    }
    let mut is_code = false;
    let lines = source.split('\n').map(|line| {
        is_code ^= line.trim_start().starts_with("```");
        let is_plain = !is_code && !line.starts_with(['#', '|', '`']);
        if !is_plain || !has_arabic(line) {
            return line.to_owned();
        }
        let mut broken = String::new();
        let (mut length, mut ticks) = (0, 0);
        for word in line.split_inclusive(' ') {
            let letters = word.chars().count();
            if length + letters > most && length > 0 && ticks % 2 == 0 {
                broken.push_str(" \n");
                length = 0;
            }
            broken.push_str(word);
            length += letters;
            ticks += word.matches('`').count();
        }
        broken
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Has a line begin at the right, also when its first word is Latin.
fn from_the_right(words: &str) -> String {
    const MARK: char = '\u{200f}';
    format!("{MARK}{words}{MARK}")
}

fn relative_space() -> Rems {
    rems(0.25)
}

fn is_arabic(letter: char) -> bool {
    matches!(letter, '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
}

/// The words of a line. Latin ones that follow each other stay together, because
/// they read from left to right.
fn pieces(line: &str) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    let mut last_is_latin = false;
    for word in line.split(' ').filter(|word| !word.is_empty()) {
        let is_latin = !has_arabic(word) && word.contains(char::is_alphanumeric);
        match pieces.last_mut() {
            Some(piece) if is_latin && last_is_latin => {
                piece.push(' ');
                piece.push_str(word);
            }
            _ => pieces.push(word.to_owned()),
        }
        last_is_latin = is_latin;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn latin_words_stay_together() {
        assert_eq!(
            pieces("افتح Open Anyway في النظام."),
            ["افتح", "Open Anyway", "في", "النظام."]
        );
        assert_eq!(
            pieces("مع Dear ImGui، جاهزة"),
            ["مع", "Dear ImGui،", "جاهزة"]
        );
        assert_eq!(pieces("يحتفظ Git بكل"), ["يحتفظ", "Git", "بكل"]);
    }

    #[test]
    fn markdown_gets_lines_without_touching_code() {
        let broken = in_marked_lines(
            "اكتب `int x = 1` في الخلية\n```c\nint a_long_line = 12345; // قيمة\n```".into(),
            12,
        );
        assert_eq!(
            broken,
            "اكتب `int x = 1`  \nفي الخلية\n```c\nint a_long_line = 12345; // قيمة\n```"
        );
        assert_eq!(in_marked_lines("One two three".into(), 5), "One two three");
    }

    #[test]
    fn other_languages_stay_as_they_are() {
        assert_eq!(in_lines("One two three", 5), "One two three");
    }
}
