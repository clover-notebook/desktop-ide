//! The code font of a print, and fonts of the system for the letters that it lacks.
//!
//! A character of the code font is one column wide. What another font draws starts at
//! its column, so that the code after it stays where it belongs.

use clover_words::t;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use fontdb::{Database, Family, ID, Query, Style, Weight};
use harfrust::{Feature, FontRef, ShapeOptions, ShaperData, Tag, UnicodeBuffer};
use krilla::text::{Font, GlyphId, KrillaGlyph};
use ttf_parser::Face as Table;

use crate::text::width;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cut {
    #[default]
    Regular,
    Bold,
    Italic,
}

/// Where the code font comes from.
pub enum Source<'a> {
    /// The files of the regular letters, the bold and the slanted ones. What is missing
    /// is drawn with the regular ones.
    Files(&'static [u8], Option<&'static [u8]>, Option<&'static [u8]>),
    /// The name of a font of the system.
    System(&'a str),
}

/// Fonts with many letters that look right beside code. Without this order, the first
/// one of the system could be a narrow or a playful one.
const PREFERRED: [&str; 17] = [
    "DejaVu Sans Mono",
    "Noto Sans Mono",
    "Noto Sans CJK SC",
    "Noto Sans CJK JP",
    "Microsoft YaHei",
    "Yu Gothic",
    "Malgun Gothic",
    "PingFang SC",
    "Hiragino Sans",
    "Apple SD Gothic Neo",
    "Segoe UI",
    "Segoe UI Symbol",
    "Segoe UI Emoji",
    "Apple Symbols",
    "Apple Color Emoji",
    "Noto Color Emoji",
    "Arial",
];

struct Face {
    data: Cow<'static, [u8]>,
    index: u32,
    font: Font,
    shaper: ShaperData,
    /// Of a letter and its width, both for a size of 1.
    known: HashMap<char, Option<(u16, f32)>>,
}

/// A part of a text in one font.
pub struct Run {
    pub font: Font,
    /// How many columns are before it.
    pub column: usize,
    pub part: Range<usize>,
    pub glyphs: Vec<KrillaGlyph>,
}

pub struct Fonts {
    faces: Vec<Face>,
    /// The regular face is the first one.
    bold: usize,
    italic: usize,
    pub has_ligatures: bool,
    system: Option<(Database, Vec<ID>)>,
    found: HashMap<char, Option<usize>>,
    from_system: HashMap<ID, Option<usize>>,
    /// The width of a character at a size of 1.
    pub letter: f32,
}

impl Face {
    fn new(data: Cow<'static, [u8]>, index: u32) -> Option<Self> {
        let font = match &data {
            Cow::Borrowed(data) => Font::new((*data).into(), index)?,
            Cow::Owned(data) => Font::new(Arc::new(data.clone()).into(), index)?,
        };
        let shaper = ShaperData::new(&FontRef::from_index(&data, index).ok()?);
        Some(Self {
            data,
            index,
            font,
            shaper,
            known: HashMap::new(),
        })
    }

    fn glyph(&mut self, letter: char) -> Option<(u16, f32)> {
        *self.known.entry(letter).or_insert_with(|| {
            let table = Table::parse(&self.data, self.index).ok()?;
            let glyph = table.glyph_index(letter).filter(|glyph| glyph.0 != 0)?;
            let advance = f32::from(table.glyph_hor_advance(glyph)?);
            Some((glyph.0, advance / f32::from(table.units_per_em())))
        })
    }

    /// For letters that change beside others: accents, Arabic, emoji and ligatures.
    fn shape(&self, text: &str, start: usize, has_ligatures: bool) -> Vec<KrillaGlyph> {
        let Ok(font) = FontRef::from_index(&self.data, self.index) else {
            return Vec::new();
        };
        let shaper = self.shaper.shaper(&font).build();
        let em = shaper.units_per_em() as f32;
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let off = [b"calt", b"liga", b"clig"].map(|tag| Feature::new(Tag::new(tag), 0, ..));
        let features: &[Feature] = if has_ligatures { &[] } else { &off };
        let shaped = shaper.shape(buffer, ShapeOptions::new().features(features));
        let infos = shaped.glyph_infos();
        // The letters of a glyph go up to where the next group starts.
        let mut starts: Vec<_> = infos.iter().map(|it| it.cluster as usize).collect();
        starts.sort_unstable();
        starts.dedup();
        starts.push(text.len());
        let glyphs = infos.iter().zip(shaped.glyph_positions());
        let glyphs = glyphs.map(|(info, place)| {
            let from = info.cluster as usize;
            let next = starts.partition_point(|start| *start <= from);
            KrillaGlyph::new(
                GlyphId::new(info.glyph_id),
                place.x_advance as f32 / em,
                place.x_offset as f32 / em,
                place.y_offset as f32 / em,
                place.y_advance as f32 / em,
                start + from..start + starts[next.min(starts.len() - 1)],
                None,
            )
        });
        glyphs.collect()
    }
}

fn system_fonts() -> (Database, Vec<ID>) {
    let mut system = Database::new();
    system.load_system_fonts();
    let mut order: Vec<_> = system.faces().collect();
    order.sort_by_key(|face| {
        let name = |name: &str| face.families.iter().any(|(family, _)| family == name);
        let place = PREFERRED.iter().position(|it| name(it));
        let is_slanted = face.style != Style::Normal;
        let place = place.unwrap_or(PREFERRED.len());
        (is_slanted, face.weight.0.abs_diff(400), place)
    });
    let order = order.into_iter().map(|face| face.id).collect();
    (system, order)
}

impl Fonts {
    pub fn new(source: Source, has_ligatures: bool) -> Result<Self, String> {
        let mut fonts = Self {
            faces: Vec::new(),
            bold: 0,
            italic: 0,
            has_ligatures,
            system: None,
            found: HashMap::new(),
            from_system: HashMap::new(),
            letter: 0.6,
        };
        let problem = || t("The code font can’t be read. Choose another one in the settings.");
        match source {
            Source::Files(regular, bold, italic) => {
                let mut add = |file: &'static [u8]| {
                    fonts.faces.push(Face::new(Cow::Borrowed(file), 0)?);
                    Some(fonts.faces.len() - 1)
                };
                add(regular).ok_or_else(problem)?;
                fonts.bold = bold.and_then(&mut add).unwrap_or(0);
                fonts.italic = italic.and_then(&mut add).unwrap_or(0);
            }
            Source::System(name) => {
                let mut find = |weight, style| {
                    let (system, _) = fonts.system.get_or_insert_with(system_fonts);
                    let query = Query {
                        families: &[Family::Name(name)],
                        weight,
                        style,
                        ..Query::default()
                    };
                    let id = system.query(&query)?;
                    fonts.take(id)
                };
                find(Weight::NORMAL, Style::Normal).ok_or_else(problem)?;
                let bold = find(Weight::BOLD, Style::Normal);
                let italic = find(Weight::NORMAL, Style::Italic);
                fonts.bold = bold.unwrap_or(0);
                fonts.italic = italic.unwrap_or(0);
            }
        }
        if let Some((_, width)) = fonts.faces[0].glyph('0') {
            fonts.letter = width;
        }
        Ok(fonts)
    }

    fn take(&mut self, id: ID) -> Option<usize> {
        if let Some(known) = self.from_system.get(&id) {
            return *known;
        }
        let (system, _) = self.system.as_ref()?;
        let face = system.with_face_data(id, |data, index| {
            Face::new(Cow::Owned(data.to_vec()), index)
        });
        let place = face.flatten().map(|face| {
            self.faces.push(face);
            self.faces.len() - 1
        });
        self.from_system.insert(id, place);
        place
    }

    /// A font of the system that has a letter.
    fn other(&mut self, letter: char) -> Option<usize> {
        if let Some(found) = self.found.get(&letter) {
            return *found;
        }
        let own = [0, self.bold, self.italic];
        let mut used = (0..self.faces.len()).filter(|face| !own.contains(face));
        let mut found = used.find(|face| self.faces[*face].glyph(letter).is_some());
        if found.is_none() {
            let (system, order) = self.system.get_or_insert_with(system_fonts);
            let has_letter = |id: &&ID| {
                let has_letter = system.with_face_data(**id, |data, index| {
                    let table = Table::parse(data, index).ok()?;
                    table.glyph_index(letter).filter(|glyph| glyph.0 != 0)
                });
                has_letter.flatten().is_some()
            };
            let id = order.iter().find(has_letter).copied();
            found = id.and_then(|id| self.take(id));
        }
        self.found.insert(letter, found);
        found
    }

    pub fn runs(&mut self, text: &str, cut: Cut) -> Vec<Run> {
        let own = match cut {
            Cut::Regular => 0,
            Cut::Bold => self.bold,
            Cut::Italic => self.italic,
        };
        // The font, the first column and the part of each run, and whether its letters
        // simply stand beside each other.
        let mut parts: Vec<(usize, usize, Range<usize>, bool)> = Vec::new();
        let mut column = 0;
        for (at, letter) in text.char_indices() {
            let end = at + letter.len_utf8();
            let columns = width(letter);
            if columns == 0
                && let Some(last) = parts.last_mut()
            {
                last.2.end = end;
                last.3 = false;
                continue;
            }
            let face = match self.faces[own].glyph(letter) {
                Some(_) => own,
                None => self.other(letter).unwrap_or(own),
            };
            let is_simple = face == own && !self.has_ligatures;
            match parts.last_mut() {
                Some(last) if last.0 == face => {
                    last.2.end = end;
                    last.3 &= is_simple;
                }
                _ => parts.push((face, column, at..end, is_simple)),
            }
            column += columns;
        }
        let runs = parts.into_iter().map(|(face, column, part, is_simple)| {
            let face = &mut self.faces[face];
            let glyphs = if is_simple {
                let letters = text[part.clone()].char_indices();
                let glyphs = letters.map(|(at, letter)| {
                    let (glyph, advance) = face.glyph(letter).unwrap_or((0, self.letter));
                    let from = part.start + at;
                    let part = from..from + letter.len_utf8();
                    KrillaGlyph::new(GlyphId::new(glyph.into()), advance, 0., 0., 0., part, None)
                });
                glyphs.collect()
            } else {
                face.shape(&text[part.clone()], part.start, self.has_ligatures)
            };
            Run {
                font: face.font.clone(),
                column,
                part,
                glyphs,
            }
        });
        runs.collect()
    }

    /// The file of a cut, for a web page. Only of ours: another font may not allow it.
    pub fn file(&self, cut: Cut) -> Option<&'static [u8]> {
        let face = match cut {
            Cut::Regular => 0,
            Cut::Bold => self.bold,
            Cut::Italic => self.italic,
        };
        match &self.faces[face].data {
            Cow::Borrowed(file) if face > 0 || cut == Cut::Regular => Some(file),
            _ => None,
        }
    }
}
