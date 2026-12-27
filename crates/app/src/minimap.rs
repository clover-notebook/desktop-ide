//! A small picture of the whole file beside the scrollbar. It only reads and
//! draws the lines that fit on the screen.

use gpui_kit::component::input::{EditorState, RopeExt};
use gpui_kit::{prelude::*, *};

use clover_settings::themes::Color;

use crate::look::{Look, c, look, zoom};
use crate::preferences::settings;

pub const WIDTH: f32 = 92.;
pub const LINE: f32 = 3.;
const LETTER: f32 = 1.1;
/// Longer lines are cut, because they don't fit.
pub const LONGEST: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Plain,
    Keyword,
    String,
    Number,
    Comment,
    Meta,
}

const KEYWORDS: &[&str] = &[
    "auto",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "constexpr",
    "continue",
    "default",
    "delete",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "false",
    "float",
    "for",
    "if",
    "inline",
    "int",
    "long",
    "namespace",
    "new",
    "nullptr",
    "private",
    "public",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "template",
    "this",
    "throw",
    "true",
    "try",
    "typedef",
    "typename",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "while",
];

/// The words of a line: where they start, how long they are and what they are.
/// At this size a mistake in a rare case is invisible, so it needs no parser.
fn words(line: &str) -> Vec<(usize, usize, Kind)> {
    let letters: Vec<char> = line.chars().take(LONGEST).collect();
    let first = letters.iter().position(|letter| !letter.is_whitespace());
    let Some(first) = first else {
        return Vec::new();
    };
    let whole = match (letters[first], letters.get(first + 1)) {
        ('/', Some('/' | '*')) | ('*', _) => Some(Kind::Comment),
        ('#', _) => Some(Kind::Meta),
        _ => None,
    };
    let mut found = Vec::new();
    let mut at = first;
    while at < letters.len() {
        let letter = letters[at];
        if letter.is_whitespace() {
            at += 1;
            continue;
        }
        let start = at;
        let kind = if letter == '"' && whole.is_none() {
            at += 1;
            while at < letters.len() && letters[at] != '"' {
                at += if letters[at] == '\\' { 2 } else { 1 };
            }
            at = (at + 1).min(letters.len());
            Kind::String
        } else if letter == '/' && letters.get(at + 1) == Some(&'/') && whole.is_none() {
            at = letters.len();
            Kind::Comment
        } else {
            let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
            let word = is_word(letter);
            while at < letters.len() && !letters[at].is_whitespace() && is_word(letters[at]) == word
            {
                at += 1;
            }
            let text: String = letters[start..at].iter().collect();
            if letter.is_ascii_digit() {
                Kind::Number
            } else if KEYWORDS.contains(&text.as_str()) {
                Kind::Keyword
            } else {
                Kind::Plain
            }
        };
        found.push((start, at - start, whole.unwrap_or(kind)));
    }
    found
}

/// Which line is at the top of the minimap, so that long files move along.
pub fn first_line(lines: usize, fitting: usize, scrolled: f64) -> usize {
    (lines.saturating_sub(fitting) as f64 * scrolled.clamp(0., 1.)) as usize
}

/// Draws lines at this size, in the colors of the theme.
pub struct Brush {
    look: Look,
    zoom: f32,
    opacity: f32,
}

impl Brush {
    pub fn new(cx: &App) -> Self {
        Self {
            look: look(cx).clone(),
            zoom: zoom(cx),
            opacity: 1. - f32::from(settings(cx).editor.minimap_transparency) / 100.,
        }
    }

    /// The height of a line.
    pub fn height(&self) -> f32 {
        LINE * self.zoom
    }

    /// `corner` is where the line starts, and `right` where the map ends.
    fn paint(
        &self,
        corner: Point<Pixels>,
        right: Pixels,
        words: impl Iterator<Item = (usize, usize, Color)>,
        window: &mut Window,
    ) {
        for (start, length, color) in words {
            let left = corner.x + px((6. + start as f32 * LETTER) * self.zoom);
            let width = px(length as f32 * LETTER * self.zoom).min(right - left);
            if width > px(0.) {
                let size = size(width, px((LINE - 1.) * self.zoom));
                let place = Bounds::new(point(left, corner.y), size);
                window.paint_quad(fill(place, c(color).opacity(0.62 * self.opacity)));
            }
        }
    }

    pub fn code(&self, line: &str, corner: Point<Pixels>, right: Pixels, window: &mut Window) {
        let look = &self.look;
        let color = |kind| match kind {
            Kind::Plain => look.code,
            Kind::Keyword => look.keyword,
            Kind::String => look.string,
            Kind::Number => look.number,
            Kind::Comment => look.comment,
            Kind::Meta => look.meta,
        };
        let words = words(line).into_iter();
        let words = words.map(|(start, length, kind)| (start, length, color(kind)));
        self.paint(corner, right, words, window);
    }

    /// A line in one color.
    pub fn plain(
        &self,
        line: &str,
        color: Color,
        corner: Point<Pixels>,
        right: Pixels,
        window: &mut Window,
    ) {
        let words = words(line).into_iter();
        let words = words.map(|(start, length, _)| (start, length, color));
        self.paint(corner, right, words, window);
    }
}

/// Moves to where someone clicks in the map or drags to.
pub fn on_point(
    hitbox: Hitbox,
    window: &mut Window,
    go: impl Fn(Pixels, &mut App) + Clone + 'static,
) {
    let (inside, drag) = (hitbox.clone(), go.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase.bubble() && event.button == MouseButton::Left && inside.is_hovered(window) {
            go(event.position.y, cx);
        }
    });
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.bubble() && event.dragging() && hitbox.is_hovered(window) {
            drag(event.position.y, cx);
        }
    });
}

pub fn minimap(editor: &Entity<EditorState>, cx: &App) -> impl IntoElement {
    let brush = Brush::new(cx);
    let zoom = zoom(cx);
    let shade = c(look(cx).fg).opacity(0.09);
    let state = editor.clone();
    let editor = editor.clone();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let height = brush.height();
            let fitting = (bounds.size.height / px(height)) as usize;
            let state = state.read(cx);
            let text = state.text();
            let lines = text.lines_len();
            let view = state.content_height_f64();
            let line_height = f64::from(f32::from(state.line_height().unwrap_or(px(20.))));
            let visible = f64::from(f32::from(bounds.size.height));
            let scrolled = -f64::from(f32::from(state.scroll_offset().y));
            let most = (view - visible).max(1.);
            let first = first_line(lines, fitting, scrolled / most);
            for (index, line) in (first..lines.min(first + fitting)).enumerate() {
                let y = bounds.top() + px(index as f32 * height);
                let slice = text.slice_line(line);
                let line: String = slice.chars().take(LONGEST).collect();
                brush.code(&line, point(bounds.left(), y), bounds.right(), window);
            }
            // The part of the file that the editor shows.
            let top = (scrolled / line_height - first as f64) as f32 * height;
            let shown = (visible / line_height) as f32 * height;
            if (lines as f64) * line_height > visible {
                let place = Bounds::new(
                    point(bounds.left(), bounds.top() + px(top)),
                    size(bounds.size.width, px(shown)),
                );
                window.paint_quad(fill(place, shade));
            }
            let go = move |y: Pixels, cx: &mut App| {
                let line = f64::from((y - bounds.top()) / px(height)) + first as f64;
                editor.update(cx, |editor, cx| {
                    let to = line * line_height - visible / 2.;
                    editor.set_scroll_y_f64(-to.clamp(0., most), cx);
                    cx.notify();
                });
            };
            on_point(hitbox, window, go);
        },
    )
    .w(px(WIDTH * zoom))
    .h_full()
    .flex_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn finds_words() {
        assert_eq!(
            words("  int é = 42; // ok"),
            [
                (2, 3, Kind::Keyword),
                (6, 1, Kind::Plain),
                (8, 1, Kind::Plain),
                (10, 2, Kind::Number),
                (12, 1, Kind::Plain),
                (14, 5, Kind::Comment),
            ]
        );
        assert_eq!(words("\"a b\\\"")[0], (0, 6, Kind::String));
        assert!(
            words("#include <a>")
                .iter()
                .all(|word| word.2 == Kind::Meta)
        );
        assert_eq!(words("   "), []);
    }

    #[test]
    fn follows_the_scroll() {
        assert_eq!(first_line(100, 200, 0.5), 0);
        assert_eq!(first_line(1000, 200, 0.5), 400);
        assert_eq!(first_line(1000, 200, 3.), 800);
    }
}
