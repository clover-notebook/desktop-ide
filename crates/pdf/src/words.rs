//! The text of a page. A PDF only says where each letter is, so spaces and lines come
//! from the distance between them.

use std::ops::Range;

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::object::dict::keys::ACTUAL_TEXT;
use hayro::hayro_syntax::object::{self, Dict};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, Point, Rect, Vec2};

use crate::Area;
use crate::links::written;

/// How many units of a glyph are as wide as its font is large.
const EM: f64 = 1000.;
/// How far letters reach over and under their line, in parts of the size.
const OVER: f64 = 0.82;
const UNDER: f64 = 0.22;
/// A page with more is a trick or a map, where nobody selects text.
const MOST: usize = 400_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    /// In the text of the page. One letter of a font can stand for several, like “fi”.
    pub text: Range<usize>,
    pub place: Area,
    line: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub text: String,
    /// In the order of the text. Added spaces and ends of lines have no place.
    pub letters: Vec<Letter>,
}

impl Words {
    /// The place in the text that is closest to a point, before or after a letter.
    pub fn near(&self, across: f32, down: f32) -> usize {
        let outside = |at: f32, from: f32, to: f32| (from - at).max(at - to).max(0.);
        let away = |letter: &Letter| {
            let place = letter.place;
            // The line matters more than the letter in it.
            outside(down, place.top, place.bottom) * 4. + outside(across, place.left, place.right)
        };
        let closest = self
            .letters
            .iter()
            .min_by(|one, other| away(one).total_cmp(&away(other)));
        let Some(letter) = closest else { return 0 };
        if across < (letter.place.left + letter.place.right) / 2. {
            letter.text.start
        } else {
            letter.text.end
        }
    }

    /// The letter at a point.
    pub fn at(&self, across: f32, down: f32) -> Option<usize> {
        let mut letters = self.letters.iter();
        let letter = letters.find(|letter| letter.place.contains(across, down))?;
        Some(letter.text.start)
    }

    /// Where a part of the text is, in one area for each line.
    pub fn areas(&self, part: &Range<usize>) -> Vec<Area> {
        let first = self
            .letters
            .partition_point(|letter| letter.text.end <= part.start);
        let mut areas: Vec<(u32, Area)> = Vec::new();
        for letter in &self.letters[first..] {
            if letter.text.start >= part.end {
                break;
            }
            match areas.last_mut() {
                Some((line, area)) if *line == letter.line => *area = area.with(letter.place),
                _ => areas.push((letter.line, letter.place)),
            }
        }
        areas.into_iter().map(|(_, area)| area).collect()
    }

    /// The word around a place, or the space there.
    pub fn word(&self, at: usize) -> Range<usize> {
        let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
        let (before, after) = self.text.split_at(at.min(self.text.len()));
        let is_inside = after.chars().next().is_some_and(is_word);
        if !is_inside {
            let next = after.chars().next().map_or(0, char::len_utf8);
            return before.len()..before.len() + next;
        }
        let start = before.trim_end_matches(is_word).len();
        let end = self.text.len() - after.trim_start_matches(is_word).len();
        start..end
    }

    pub fn line(&self, at: usize) -> Range<usize> {
        let (before, after) = self.text.split_at(at.min(self.text.len()));
        let start = before.rfind('\n').map_or(0, |end| end + 1);
        let end = after.find('\n').unwrap_or(after.len());
        start..before.len() + end
    }

    /// Everywhere the words are, with small and capital letters alike. A space also
    /// finds the end of a line.
    pub fn find(&self, wanted: &str) -> Vec<Range<usize>> {
        let wanted: Vec<_> = folded(wanted.trim())
            .into_iter()
            .map(|(it, _)| it)
            .collect();
        let text = folded(&self.text);
        let mut found = Vec::new();
        let mut at = 0;
        while !wanted.is_empty() && at + wanted.len() <= text.len() {
            let part = &text[at..at + wanted.len()];
            if part.iter().map(|(letter, _)| letter).eq(&wanted) {
                found.push(part[0].1.start..part[part.len() - 1].1.end);
                at += wanted.len();
            } else {
                at += 1;
            }
        }
        found
    }
}

/// Small letters with their places, and one space for each gap.
fn folded(text: &str) -> Vec<(char, Range<usize>)> {
    let mut all: Vec<(char, Range<usize>)> = Vec::new();
    for (at, letter) in text.char_indices() {
        let place = at..at + letter.len_utf8();
        if letter.is_whitespace() {
            match all.last_mut() {
                Some((' ', gap)) => gap.end = place.end,
                _ => all.push((' ', place)),
            }
            continue;
        }
        all.extend(letter.to_lowercase().map(|small| (small, place.clone())));
    }
    all
}

pub(crate) fn read(page: &Page<'_>) -> Words {
    let (width, height) = page.render_dimensions();
    let paper = Rect::new(0., 0., width.into(), height.into());
    let cache = InterpreterCache::new();
    let mut context = Context::new(
        crate::to_page(page),
        paper,
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut reader = Reader {
        paper,
        words: Words::default(),
        last: None,
        line: 0,
        marked: Vec::new(),
    };
    interpret_page(page, &mut context, &mut reader);
    reader.words
}

/// Where the last letter ended, and how it was written.
struct Last {
    start: Point,
    end: Point,
    along: Vec2,
    size: f64,
}

struct Reader {
    paper: Rect,
    words: Words,
    last: Option<Last>,
    line: u32,
    /// The parts of the page that are open now, and what is written there according to
    /// the file, if its glyphs don't tell.
    marked: Vec<Option<Instead>>,
}

/// A text for all glyphs of a part together, such as for letters that a font joins.
struct Instead {
    text: String,
    /// The letter that stands for it, once there is one.
    letter: Option<usize>,
}

impl Reader {
    fn take(&mut self, glyph: &Glyph<'_>, transform: Affine, is_down: bool) {
        let instead = self.marked.iter().position(Option::is_some);
        let instead = instead.and_then(|at| Some((at, self.marked[at].as_ref()?)));
        let letters = match (instead, glyph.as_unicode()) {
            (Some((_, instead)), _) => instead.text.clone(),
            (None, Some(BfString::Char(letter))) => {
                plain(letter).map_or(letter.to_string(), str::to_owned)
            }
            (None, Some(BfString::String(all))) => all,
            (None, None) => return,
        };
        let first = instead.map(|(at, instead)| (at, instead.letter));
        if letters.is_empty() {
            return;
        }
        let is_gap = letters.chars().all(char::is_whitespace);
        if letters.chars().any(|letter| letter.is_control() && !is_gap)
            || self.words.letters.len() >= MOST
        {
            return;
        }
        let advance = match glyph {
            Glyph::Outline(glyph) => glyph.advance_width(),
            Glyph::Type3(glyph) => glyph.advance_width(),
        };
        let advance = f64::from(advance.unwrap_or(500.)).clamp(0., 4. * EM);
        let (corners, step) = if is_down {
            // These hang from the middle of their upper edge.
            let place = Rect::new(0., -UNDER * EM, advance.max(EM / 2.), OVER * EM);
            (place, Vec2::new(0., -EM))
        } else {
            let place = Rect::new(0., -UNDER * EM, advance, OVER * EM);
            (place, Vec2::new(advance, 0.))
        };
        let place = transform.transform_rect_bbox(corners);
        if !place.is_finite() || place.intersect(self.paper).area() <= 0. {
            return;
        }
        let area = Area {
            left: place.x0 as f32,
            top: place.y0 as f32,
            right: place.x1 as f32,
            bottom: place.y1 as f32,
        };
        let start = transform * Point::ZERO;
        let end = transform * step.to_point();
        let unit = if is_down {
            Vec2::new(0., -EM)
        } else {
            Vec2::new(EM, 0.)
        };
        let along = (transform * unit.to_point()) - start;
        // Also right for a font that is stretched along its lines.
        let size = (transform.determinant().abs().sqrt() * EM).max(f64::MIN_POSITIVE);
        let now = Last {
            start,
            end,
            along: along / along.hypot().max(f64::MIN_POSITIVE),
            size,
        };
        if let Some((_, Some(letter))) = first
            && let Some(letter) = self.words.letters.get_mut(letter)
        {
            letter.place = letter.place.with(area);
            self.last = Some(now);
            return;
        }
        if let Some(last) = &self.last {
            let step = now.start - last.end;
            let ahead = step.dot(last.along);
            let beside = step.cross(last.along).abs();
            let size = last.size.max(now.size);
            let is_turned = last.along.dot(now.along) < 0.9;
            let is_back = (now.start - last.start).dot(last.along) < -0.5 * size;
            if is_turned || is_back || beside > 0.6 * size {
                self.end_line();
            } else if ahead > 0.17 * last.size.min(now.size)
                && !is_gap
                && !self.words.text.ends_with(char::is_whitespace)
            {
                self.words.text.push(' ');
            }
        }
        let from = self.words.text.len();
        self.words
            .text
            .push_str(if is_gap { " " } else { &letters });
        self.words.letters.push(Letter {
            text: from..self.words.text.len(),
            place: area,
            line: self.line,
        });
        if let Some((at, _)) = first
            && let Some(instead) = &mut self.marked[at]
        {
            instead.letter = Some(self.words.letters.len() - 1);
        }
        self.last = Some(now);
    }

    fn end_line(&mut self) {
        if !self.words.text.is_empty() && !self.words.text.ends_with('\n') {
            self.words.text.push('\n');
        }
        self.line += 1;
    }
}

/// Letters that fonts join are searched and copied like those that people type.
fn plain(letter: char) -> Option<&'static str> {
    Some(match letter {
        '\u{fb00}' => "ff",
        '\u{fb01}' => "fi",
        '\u{fb02}' => "fl",
        '\u{fb03}' => "ffi",
        '\u{fb04}' => "ffl",
        '\u{fb05}' | '\u{fb06}' => "st",
        '\u{a0}' => " ",
        _ => return None,
    })
}

impl<'a> Device<'a> for Reader {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let is_down = run.writing_mode() == WritingMode::Vertical;
        for glyph in run.glyphs() {
            self.take(glyph, props.transform * glyph.transform(), is_down);
        }
    }

    fn begin_marked_content(&mut self, _: &[u8], properties: Option<&Dict<'_>>) {
        let text = properties.and_then(|it| it.get::<object::String<'_>>(ACTUAL_TEXT));
        let text = text.map(|text| written(&text));
        self.marked
            .push(text.map(|text| Instead { text, letter: None }));
    }

    fn end_marked_content(&mut self) {
        self.marked.pop();
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Words {
        let letters = text.char_indices().filter(|(_, letter)| *letter != '\n');
        let letters = letters.map(|(at, letter)| {
            let line = text[..at].matches('\n').count();
            let column = at - text[..at].rfind('\n').map_or(0, |end| end + 1);
            let (left, top) = (column as f32 * 10., line as f32 * 20.);
            Letter {
                text: at..at + letter.len_utf8(),
                place: Area {
                    left,
                    top,
                    right: left + 10.,
                    bottom: top + 15.,
                },
                line: line as u32,
            }
        });
        Words {
            letters: letters.collect(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn finds_words_across_lines() {
        let page = words("Big waves\nin the BIG  sea");
        assert_eq!(page.find("big"), [0..3, 17..20]);
        assert_eq!(page.find("waves in").first(), Some(&(4..12)));
        assert_eq!(page.find("big sea ").first(), Some(&(17..25)));
        assert!(page.find("  ").is_empty() && page.find("waves of").is_empty());
        assert_eq!(page.areas(&(4..12)).len(), 2);
        assert_eq!(page.areas(&(4..9))[0].right, 90.);
    }

    #[test]
    fn finds_the_place_at_the_mouse() {
        let page = words("one two\nthree");
        assert_eq!((page.near(1., 5.), page.near(8., 5.)), (0, 1));
        assert_eq!((page.near(500., 5.), page.near(-5., 200.)), (7, 8));
        assert_eq!((page.at(45., 5.), page.at(45., 17.)), (Some(4), None));
        assert_eq!((page.word(5), page.word(3)), (4..7, 3..4));
        assert_eq!((page.line(5), page.line(9)), (0..7, 8..13));
        assert_eq!(Words::default().near(1., 1.), 0);
    }
}
