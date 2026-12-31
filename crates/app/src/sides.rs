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
        let is_plain = !is_code && !line.starts_with(['|', '`']);
        if !is_plain || !has_arabic(line) {
            return line.to_owned();
        }
        let (sign, line) = line.split_at(sign_length(line));
        if sign.starts_with('#') {
            return format!("{sign}{}", marked_from_the_right(line));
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
        let parts = broken.split(" \n").map(marked_from_the_right);
        format!("{sign}{}", parts.collect::<Vec<_>>().join(" \n"))
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Up to where a line of Markdown says what it is, such as a heading, a task or the
/// second point of a list. That has to stay the first in it.
fn sign_length(line: &str) -> usize {
    let after = line.trim_start_matches(['#', '-', '>', '+', ' ']);
    let numbered = after.trim_start_matches(|it: char| it.is_ascii_digit());
    let is_heading = line.starts_with('#');
    let after = match numbered.strip_prefix(". ") {
        Some(rest) if numbered.len() < after.len() && !is_heading => rest,
        _ => after,
    };
    let after = ["[ ] ", "[x] ", "[X] "]
        .iter()
        .find_map(|task| after.strip_prefix(task))
        .unwrap_or(after);
    line.len() - after.len()
}

/// The same as `from_the_right` for Markdown, where a sign beside `**` would keep the
/// words from being bold.
fn marked_from_the_right(words: &str) -> String {
    let end = words.trim_end();
    let is_free = |letter: Option<char>| letter.is_some_and(|it| !matches!(it, '*' | '_' | '['));
    let before = if is_free(end.chars().next()) {
        "\u{200f}"
    } else {
        ""
    };
    let after = if is_free(end.chars().last()) {
        "\u{200f}"
    } else {
        ""
    };
    format!("{before}{end}{after}{}", &words[end.len()..])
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
    #[cfg(target_os = "linux")]
    use std::borrow::Cow;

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
            "\u{200f}اكتب `int x = 1`\u{200f}  \n\u{200f}في الخلية\u{200f}\n```c\nint a_long_line = 12345; // قيمة\n```"
        );
        assert_eq!(in_marked_lines("One two three".into(), 5), "One two three");
        for (written, sign) in [
            ("## 1. الخلية", "## "),
            ("2. الخلية", "2. "),
            ("- [ ] الخلية", "- [ ] "),
            ("> - الخلية", "> - "),
        ] {
            let words = &written[sign.len()..];
            assert_eq!(
                in_marked_lines(written.into(), 64),
                format!("{sign}\u{200f}{words}\u{200f}")
            );
        }
        assert_eq!(in_marked_lines("**خلايا**".into(), 64), "**خلايا**");
    }

    /// Our copy of the renderer for Linux puts them in order. The other systems do it right.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_stop_comes_after_a_bold_word() {
        let system = gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts("Inter");
        let fonts: [&[u8]; 2] = [
            include_bytes!("../assets/fonts/Inter-Regular.ttf"),
            include_bytes!("../assets/fonts/Inter-Bold.ttf"),
        ];
        system.add_fonts(fonts.map(Cow::Borrowed).to_vec()).unwrap();
        let regular = system.font_id(&font("Inter")).unwrap();
        let bold = system.font_id(&font("Inter").bold()).unwrap();
        for (before, after) in [("كلمة ", ""), ("", ""), ("Word ", "خط word")] {
            let text = format!("{before}خط.{after}");
            let run = |len, font_id| FontRun { len, font_id };
            let stop = before.len() + "خط".len();
            let runs = [
                run(before.len(), regular),
                run("خط".len(), bold),
                run(text.len() - stop, regular),
            ];
            let runs: Vec<_> = runs.into_iter().filter(|run| run.len > 0).collect();
            let line = system.layout_line(&text, px(16.), &runs);
            let glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
            let places: Vec<_> = glyphs.map(|it| (it.index, it.position.x)).collect();
            let place = |index| places.iter().find(|it| it.0 == index).unwrap().1;
            let first = place(before.len());
            let second = place(before.len() + "خ".len());
            assert!(place(stop) < second && second < first, "{text}: {places:?}");
        }
    }

    #[test]
    fn other_languages_stay_as_they_are() {
        assert_eq!(in_lines("One two three", 5), "One two three");
    }
}
