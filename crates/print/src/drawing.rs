//! What is on each page: shapes, texts and links at their places. The PDF and the web
//! page are both made from this, so they look the same.
//!
//! All sizes are in points, from the upper left corner of the page. The look follows
//! `src/print/sheet.css` in the web IDE.

use clover_page::Style;
use clover_settings::settings::{Design, Inks, Print};
use clover_words::{plural, t};
use kurbo::{BezPath, Circle, Rect, RoundedRect, Shape};

use crate::brand::{self, Part};
use crate::clover;
use crate::fonts::Cut;
use crate::pages::{
    BETWEEN, CONTENTS_LINE, CONTENTS_TITLE, Content, EDGE, HEADER, NUMBER_GAP, Plan, Row, SIDE,
    Segment, shortened, wrap,
};
use crate::text::{Block, Kind, Section, columns};

/// From the middle of a line down to where its letters stand, for a size of 1.
const BASE: f32 = 0.36;
const SMALL: f32 = 7.5;
const HAIR: f64 = 0.75;
const HOLE: f64 = 24.;
/// The cut corners of our buttons.
const CORNER: f64 = 7.;

/// As 0xRRGGBB.
pub type Color = u32;

#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub color: Color,
    pub width: f64,
    /// Lengths of a dash and of the gap after it.
    pub dash: Option<(f64, f64)>,
}

#[derive(Clone, Debug)]
pub struct Text {
    pub left: f32,
    /// Where its letters stand.
    pub base: f32,
    pub size: f32,
    /// What stands on one line belongs together, also in several colors, so that
    /// copying it gives one line.
    pub parts: Vec<Colored>,
    /// Isn't taken along when someone copies the code, such as line numbers.
    pub is_decoration: bool,
}

#[derive(Clone, Debug)]
pub struct Colored {
    pub color: Color,
    pub cut: Cut,
    pub text: String,
}

#[derive(Clone, Debug)]
pub enum Item {
    Shape {
        path: BezPath,
        fill: Option<Color>,
        line: Option<Line>,
    },
    Text(Text),
    /// Leads to another page.
    Link {
        place: Rect,
        page: usize,
    },
}

/// The words of the title page and at the top of the others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Titles {
    pub title: String,
    pub subtitle: String,
    pub date: String,
    /// Which program printed it, small at the end of the title page.
    pub source: String,
}

struct Palette {
    paper: Color,
    ink: Color,
    quiet: Color,
    edge: Color,
    tint: Color,
    bar: Color,
    accent: Color,
    stripe: Color,
    hole: Color,
    code: Color,
    brand: [Color; 3],
}

const LIGHT: Palette = Palette {
    paper: 0xff_ffff,
    ink: 0x0e_111a,
    quiet: 0x5d_697c,
    edge: 0xd0_d8e2,
    tint: 0xf5_f7fa,
    bar: 0xed_f1f5,
    accent: 0x00_835d,
    stripe: 0xe7_f5ee,
    hole: 0xe4_e8ee,
    code: 0x24_292f,
    brand: [0x0e_111a, 0x00_835d, 0x47_5366],
};
const DARK: Palette = Palette {
    paper: 0x0e_111a,
    ink: 0xf1_f4f8,
    quiet: 0x94_9fb2,
    edge: 0x30_3949,
    tint: 0x14_1925,
    bar: 0x1c_2230,
    accent: 0x0a_e2a2,
    stripe: 0x12_241f,
    hole: 0x24_2b3a,
    code: 0xe3_e9f2,
    brand: [0xff_ffff, 0x0a_e2a2, 0xba_c4d2],
};
const MONO: Palette = Palette {
    paper: 0xff_ffff,
    ink: 0,
    quiet: 0x55_5555,
    edge: 0xaa_aaaa,
    tint: 0xff_ffff,
    bar: 0xee_eeee,
    accent: 0,
    stripe: 0xf0_f0f0,
    hole: 0xe2_e2e2,
    code: 0,
    brand: [0, 0, 0x55_5555],
};

/// Goes from one color to another: 0 is the first and 1 the second.
fn between(from: Color, to: Color, amount: f32) -> Color {
    let part = |shift: u32| {
        let (from, to) = ((from >> shift & 0xff) as f32, (to >> shift & 0xff) as f32);
        ((from + (to - from) * amount).round() as u32) << shift
    };
    part(16) | part(8) | part(0)
}

/// A rectangle without its upper right and both lower outer corners, as in our buttons.
fn cut_corners(area: Rect) -> BezPath {
    let mut path = BezPath::new();
    path.move_to((area.x0, area.y0));
    path.line_to((area.x1 - CORNER, area.y0));
    path.line_to((area.x1, area.y0 + CORNER));
    path.line_to((area.x1, area.y1 - CORNER));
    path.line_to((area.x1 - CORNER, area.y1));
    path.line_to((area.x0, area.y1));
    path.close_path();
    path
}

pub struct Drawer<'a> {
    pub sections: &'a [Section],
    pub options: &'a Print,
    pub titles: &'a Titles,
    pub plan: &'a Plan,
    /// The width of a character at a size of 1.
    pub letter: f32,
}

/// One page while it is drawn.
struct Sheet<'a> {
    of: &'a Drawer<'a>,
    colors: &'static Palette,
    items: Vec<Item>,
}

impl Drawer<'_> {
    pub fn page(&self, number: usize) -> Vec<Item> {
        let page = &self.plan.pages[number];
        let mut sheet = Sheet {
            of: self,
            colors: match self.options.colors {
                Inks::Light => &LIGHT,
                Inks::Dark => &DARK,
                Inks::Mono => &MONO,
            },
            items: Vec::new(),
        };
        let height = page.height;
        if self.options.colors == Inks::Dark {
            let whole = Rect::new(0., 0., self.plan.width.into(), height.into());
            sheet.fill(whole.to_path(0.1), sheet.colors.paper);
        }
        if self.options.design == Design::Listing {
            sheet.holes(height.into());
        }
        if let Content::Title = page.content {
            sheet.title(height);
            return sheet.items;
        }
        let mut top = EDGE;
        if self.options.header {
            sheet.header();
            top += HEADER;
        }
        match &page.content {
            Content::Title => {}
            Content::Contents(files, is_first) => {
                if *is_first {
                    let colors = sheet.colors;
                    sheet.text(SIDE, top + 16., 17., colors.ink, Cut::Bold, t("Contents"));
                    top += CONTENTS_TITLE;
                }
                for file in files.clone() {
                    sheet.entry(file, top);
                    top += CONTENTS_LINE;
                }
            }
            Content::Code(segments) => {
                for segment in segments {
                    sheet.segment(segment, top);
                    top += segment.height + BETWEEN;
                }
            }
        }
        if self.options.page_numbers {
            sheet.footer(number, height);
        }
        sheet.items
    }
}

impl Sheet<'_> {
    fn fill(&mut self, path: BezPath, color: Color) {
        self.items.push(Item::Shape {
            path,
            fill: Some(color),
            line: None,
        });
    }

    fn stroke(&mut self, path: BezPath, color: Color, width: f64, dash: Option<(f64, f64)>) {
        self.items.push(Item::Shape {
            path,
            fill: None,
            line: Some(Line { color, width, dash }),
        });
    }

    fn rule(&mut self, from: (f64, f64), to: (f64, f64), color: Color, dash: Option<(f64, f64)>) {
        let line = kurbo::Line::new(from, to);
        self.stroke(line.to_path(0.1), color, HAIR, dash);
    }

    /// Writes around a middle line and returns where the text ends.
    fn text(
        &mut self,
        left: f32,
        middle: f32,
        size: f32,
        color: Color,
        cut: Cut,
        text: &str,
    ) -> f32 {
        let part = Colored {
            color,
            cut,
            text: text.to_owned(),
        };
        self.write(left, middle, size, vec![part], false)
    }

    fn write(
        &mut self,
        left: f32,
        middle: f32,
        size: f32,
        mut parts: Vec<Colored>,
        is_decoration: bool,
    ) -> f32 {
        parts.retain(|part| !part.text.is_empty());
        let long: f32 = parts.iter().map(|part| self.long(&part.text, size)).sum();
        if !parts.is_empty() {
            self.items.push(Item::Text(Text {
                left,
                base: middle + size * BASE,
                size,
                parts,
                is_decoration,
            }));
        }
        left + long
    }

    fn long(&self, text: &str, size: f32) -> f32 {
        columns(text) as f32 * size * self.of.letter
    }

    /// How many characters of a size fit.
    fn fitting(&self, room: f32, size: f32) -> usize {
        (room / (size * self.of.letter) + 1e-3).max(1.) as usize
    }

    fn right(&self) -> f32 {
        self.of.plan.width - SIDE
    }

    /// The paper of old line printers had holes along its sides.
    fn holes(&mut self, height: f64) {
        let width = f64::from(self.of.plan.width);
        let colors = self.colors;
        for (hole, edge) in [(HOLE / 2., HOLE), (width - HOLE / 2., width - HOLE)] {
            let mut holes = BezPath::new();
            for number in 0..(height / HOLE).ceil() as usize {
                let down = (number as f64 + 0.5) * HOLE;
                holes.extend(Circle::new((hole, down), 4.2).to_path(0.05));
            }
            self.fill(holes, colors.hole);
            self.rule((edge, 0.), (edge, height), colors.edge, Some((2.5, 2.5)));
        }
    }

    fn logo(&mut self, parts: Vec<(Part, BezPath)>) {
        for (part, path) in parts {
            let color = match part {
                Part::Ink => 0,
                Part::Hearts => 1,
                Part::Second => 2,
            };
            self.fill(path, self.colors.brand[color]);
        }
    }

    fn has_logo(&self) -> bool {
        self.of.options.design == Design::Clover && self.of.options.colors != Inks::Mono
    }

    fn header(&mut self) {
        let titles = self.of.titles;
        let middle = EDGE + 6.;
        let mut left = SIDE;
        if self.has_logo() {
            self.logo(brand::mark(SIDE.into(), f64::from(EDGE) + 0.5, 11.));
            left += 14.;
        }
        let quiet = self.colors.quiet;
        let date = self.right() - self.long(&titles.date, SMALL);
        self.text(date, middle, SMALL, quiet, Cut::Regular, &titles.date);
        let room = self.fitting(date - left - 12., SMALL);
        let title = shortened(&titles.title, room);
        self.text(left, middle, SMALL, quiet, Cut::Regular, &title);
    }

    fn footer(&mut self, page: usize, height: f32) {
        let number = (page + 1).to_string();
        let all = format!(" / {}", self.of.plan.pages.len());
        let long = self.long(&number, SMALL) + self.long(&all, SMALL);
        let left = (self.of.plan.width - long) / 2.;
        let middle = height - 33.;
        let colors = self.colors;
        let part = |color, cut, text| Colored { color, cut, text };
        let parts = vec![
            part(colors.ink, Cut::Bold, number),
            part(colors.quiet, Cut::Regular, all),
        ];
        self.write(left, middle, SMALL, parts, false);
    }

    /// A line of the contents.
    fn entry(&mut self, file: usize, top: f32) {
        const SIZE: f32 = 9.;
        let colors = self.colors;
        let middle = top + CONTENTS_LINE / 2.;
        let page = self.of.plan.starts[file];
        let number = (page + 1).to_string();
        let right = self.right() - self.long(&number, SIZE);
        self.text(right, middle, SIZE, colors.accent, Cut::Bold, &number);
        let room = self.fitting(right - SIDE - 32., SIZE);
        let name = shortened(&self.of.sections[file].name, room);
        let end = self.text(SIDE, middle, SIZE, colors.ink, Cut::Regular, &name);
        let base = f64::from(middle + SIZE * BASE);
        let (from, to) = (f64::from(end + 6.), f64::from(right - 6.));
        self.rule((from, base), (to, base), colors.quiet, Some((0.75, 2.25)));
        let place = Rect::new(
            SIDE.into(),
            top.into(),
            self.right().into(),
            (top + CONTENTS_LINE).into(),
        );
        self.items.push(Item::Link { place, page });
    }

    /// The background of a file and the bar for its name.
    fn frame(&mut self, area: Rect, name: f64) {
        let colors = self.colors;
        let options = self.of.options;
        let has_border = options.border;
        let bar = Rect::new(area.x0, area.y0, area.x1, area.y0 + name);
        let under = |sheet: &mut Self, color: Color, inset: f64| {
            let down = bar.y1 - HAIR / 2.;
            sheet.rule(
                (area.x0 + inset, down),
                (area.x1 - inset, down),
                color,
                None,
            );
        };
        // The line lies on the edge, so half of it is outside.
        let inside = area.inset(-HAIR / 2.);
        match options.design {
            Design::Clover => {
                self.fill(cut_corners(area), colors.tint);
                if name > 0. {
                    let mut path = BezPath::new();
                    path.move_to((bar.x0, bar.y0));
                    path.line_to((bar.x1 - CORNER, bar.y0));
                    path.line_to((bar.x1, bar.y0 + CORNER));
                    path.line_to((bar.x1, bar.y1));
                    path.line_to((bar.x0, bar.y1));
                    path.close_path();
                    self.fill(path, colors.bar);
                }
                if has_border {
                    let line = Rect::new(area.x0, area.y0, area.x0 + 2.25, area.y1);
                    self.fill(line.to_path(0.1), colors.accent);
                }
            }
            Design::Simple => {
                if has_border {
                    let frame = RoundedRect::from_rect(inside, 5.);
                    self.stroke(frame.to_path(0.05), colors.edge, HAIR, None);
                }
                if name > 0. {
                    let color = if has_border { colors.edge } else { colors.ink };
                    under(self, color, 0.);
                }
            }
            Design::Window => {
                const ROUND: f64 = 7.;
                let body = RoundedRect::from_rect(area, ROUND).to_path(0.05);
                self.fill(body, colors.tint);
                let top = RoundedRect::from_rect(bar, (ROUND, ROUND, 0., 0.));
                self.fill(top.to_path(0.05), colors.bar);
                if has_border {
                    let frame = RoundedRect::from_rect(inside, ROUND);
                    self.stroke(frame.to_path(0.05), colors.edge, HAIR, None);
                }
                let buttons = match options.colors {
                    Inks::Mono => [0x99_9999; 3],
                    _ => [0xff_5f57, 0xfe_bc2e, 0x28_c840],
                };
                for (number, color) in buttons.into_iter().enumerate() {
                    let across = area.x0 + 13.5 + number as f64 * 10.5;
                    let button = Circle::new((across, bar.center().y), 3.3);
                    self.fill(button.to_path(0.02), color);
                }
            }
            Design::Listing => {
                if has_border {
                    self.stroke(inside.to_path(0.1), colors.edge, HAIR, None);
                }
                if name > 0. {
                    under(self, colors.edge, 0.);
                }
            }
        }
    }

    fn segment(&mut self, segment: &Segment, top: f32) {
        let of = self.of;
        let (plan, options, colors) = (of.plan, of.options, self.colors);
        let section = &of.sections[segment.section];
        let area = Rect::new(
            SIDE.into(),
            top.into(),
            self.right().into(),
            (top + segment.height).into(),
        );
        let first = top + plan.name + plan.padding.1;
        if options.design == Design::Listing {
            // Under the frame, so that its line stays whole.
            for number in (0..segment.rows.len()).filter(|number| number % 6 >= 3) {
                let from = f64::from(first + number as f32 * plan.line);
                let stripe = Rect::new(area.x0, from, area.x1, from + f64::from(plan.line));
                self.fill(stripe.to_path(0.1), colors.stripe);
            }
        }
        self.frame(area, plan.name.into());
        if options.file_names {
            self.name(section, segment.is_first, top);
        }
        for (number, row) in segment.rows.iter().enumerate() {
            let middle = first + (number as f32 + 0.5) * plan.line;
            self.row(section, plan.numbers[segment.section], row, middle);
        }
    }

    fn name(&mut self, section: &Section, is_first: bool, top: f32) {
        const SIZE: f32 = 8.5;
        let colors = self.colors;
        let options = self.of.options;
        let middle = top + self.of.plan.name / 2.;
        let is_bare = options.design == Design::Simple && !options.border;
        let inset = if is_bare { 0. } else { 10. };
        let detail = match is_first {
            true => plural(section.written(), "{count} line", "{count} lines", &[]),
            false => t("continued").to_owned(),
        };
        let right = self.right() - inset - self.long(&detail, SMALL);
        self.text(right, middle, SMALL, colors.quiet, Cut::Regular, &detail);
        let mut left = SIDE + inset;
        if options.design == Design::Window {
            left += 36.;
        }
        let room = self.fitting(right - left - 8., SIZE);
        // The name itself matters most, so a long path loses its first folders.
        let (folder, name) = match section.name.rfind('/') {
            Some(slash) => section.name.split_at(slash + 1),
            None => ("", section.name.as_str()),
        };
        let name = shortened(name, room);
        let left_for_folder = room - columns(&name);
        let mut shown = folder.to_owned();
        if columns(folder) > left_for_folder {
            let mut letters = folder.chars();
            while columns(letters.as_str()) + 1 > left_for_folder && letters.next().is_some() {}
            let rest = letters.as_str();
            shown = if rest.is_empty() {
                String::new()
            } else {
                format!("…{rest}")
            };
        }
        let part = |color, cut, text| Colored { color, cut, text };
        let parts = vec![
            part(colors.quiet, Cut::Regular, shown),
            part(colors.ink, Cut::Bold, name),
        ];
        self.write(left, middle, SIZE, parts, false);
    }

    fn row(&mut self, section: &Section, numbers: f32, row: &Row, middle: f32) {
        let of = self.of;
        let colors = self.colors;
        let size = of.options.text_size;
        let left = SIDE + of.plan.padding.0;
        match row {
            Row::Gap => {}
            Row::Label(block) => {
                let label = section.blocks[*block].label.as_deref().unwrap_or_default();
                let room = self.fitting(self.right() - left - of.plan.padding.0, size);
                let label = shortened(label, room);
                self.text(left, middle, size, colors.accent, Cut::Bold, &label);
            }
            Row::Line {
                block,
                line,
                part,
                indent,
            } => {
                let block = &section.blocks[*block];
                let mut left = left;
                match block.kind {
                    Kind::Code if of.options.line_numbers => {
                        if part.start == 0 {
                            let number = (line + 1).to_string();
                            let right = left + numbers - NUMBER_GAP;
                            let part = Colored {
                                color: between(colors.quiet, colors.paper, 0.25),
                                cut: Cut::Regular,
                                text: number,
                            };
                            let left = right - self.long(&part.text, size);
                            self.write(left, middle, size, vec![part], true);
                        }
                        left += numbers;
                    }
                    Kind::Output => {
                        let half = f64::from(of.plan.line) / 2.;
                        let (across, middle) = (f64::from(left), f64::from(middle));
                        let line = Rect::new(across, middle - half, across + 1.5, middle + half);
                        self.fill(line.to_path(0.1), colors.edge);
                        left += 7.5;
                    }
                    _ => {}
                }
                left += *indent as f32 * size * of.letter;
                self.code(block, *line, part, left, middle);
            }
        }
    }

    fn code(
        &mut self,
        block: &Block,
        line: usize,
        part: &std::ops::Range<usize>,
        left: f32,
        middle: f32,
    ) {
        let size = self.of.options.text_size;
        let line = &block.lines[line];
        let plain = match block.kind {
            Kind::Note => self.colors.quiet,
            _ => self.colors.code,
        };
        let mut from = 0;
        let mut parts = Vec::new();
        for (end, style) in &line.parts {
            let shown = from.max(part.start)..(*end).min(part.end);
            from = *end;
            if shown.is_empty() {
                continue;
            }
            let text = &line.text[shown];
            let (color, cut) = match style {
                Some(Style {
                    color,
                    is_bold: true,
                    ..
                }) => (*color, Cut::Bold),
                Some(Style {
                    color,
                    is_italic: true,
                    ..
                }) => (*color, Cut::Italic),
                Some(Style { color, .. }) => (*color, Cut::Regular),
                None => (plain, Cut::Regular),
            };
            parts.push(Colored {
                color,
                cut,
                text: text.to_owned(),
            });
        }
        self.write(left, middle, size, parts, false);
    }

    fn title(&mut self, height: f32) {
        const TITLE: f32 = 30.;
        const SUBTITLE: f32 = 12.;
        const FACTS: f32 = 9.;
        let of = self.of;
        let colors = self.colors;
        let (options, titles) = (of.options, of.titles);
        let design = options.design;
        let inset = match design {
            Design::Window => 32.,
            Design::Listing => 24.,
            Design::Clover | Design::Simple => 0.,
        };
        let left = SIDE + inset;
        let room = of.plan.width - 2. * left;
        let lines = |text: &str, size: f32, most: usize| {
            let room = self.fitting(room, size);
            let text = shortened(text.trim(), room * most - most * 4);
            let parts = wrap(&text, room).into_iter();
            let parts = parts.map(|(part, _)| text[part].trim().to_owned());
            parts.take(most).collect::<Vec<_>>()
        };
        let title = lines(&titles.title, TITLE, 4);
        let subtitle = lines(&titles.subtitle, SUBTITLE, 3);
        let subtitle: Vec<_> = subtitle.into_iter().filter(|it| !it.is_empty()).collect();
        let author = shortened(options.author.trim(), self.fitting(room, FACTS));
        let written: usize = of.sections.iter().map(Section::written).sum();
        let amount = format!(
            "{} · {}",
            plural(of.sections.len(), "{count} file", "{count} files", &[]),
            plural(written, "{count} line", "{count} lines", &[])
        );
        // Everything on one line if it fits.
        let mut facts: Vec<Vec<(String, Cut)>> = vec![Vec::new()];
        let mut used = 0.;
        for (text, cut) in [
            (author, Cut::Bold),
            (titles.date.clone(), Cut::Regular),
            (amount, Cut::Regular),
        ] {
            if text.is_empty() {
                continue;
            }
            let long = self.long(&text, FACTS) + 14.;
            if used + long > room + 14. && used > 0. {
                facts.push(Vec::new());
                used = 0.;
            }
            used += long;
            facts
                .last_mut()
                .expect("starts with a line")
                .push((text, cut));
        }

        let title_height = title.len() as f32 * TITLE * 1.15;
        let subtitle_height = match subtitle.len() {
            0 => 0.,
            lines => 10. + lines as f32 * SUBTITLE * 1.5,
        };
        let facts_height = 34. + facts.len() as f32 * 16.5;
        let words = title_height + subtitle_height + facts_height;

        let source = shortened(&titles.source, self.fitting(room, SMALL));
        let place = self.right() - self.long(&source, SMALL);
        let line = height - 33.;
        self.text(place, line, SMALL, colors.quiet, Cut::Regular, &source);

        let mut middle = height / 2.;
        if design == Design::Clover {
            let (size, line) = if options.landscape {
                (4.4, 5.3)
            } else {
                (6.6, 7.9)
            };
            let long = clover::COLUMNS as f32 * size * of.letter;
            let from = (of.plan.width - long) / 2.;
            for number in 0..clover::LINES {
                let down = EDGE + (number as f32 + 0.5) * line;
                for (column, tone, text) in clover::line(number) {
                    let amount = [0.38, 0.7, 1.][tone - 1];
                    let color = between(colors.paper, colors.accent, amount);
                    let left = from + column as f32 * size * of.letter;
                    self.text(left, down, size, color, Cut::Bold, &text);
                }
            }
            let mut bottom = height - EDGE;
            if self.has_logo() {
                self.logo(brand::title(SIDE.into(), f64::from(bottom) - 30., 30.));
                bottom -= 30.;
            }
            middle = (EDGE + clover::LINES as f32 * line + bottom) / 2.;
        }
        let mut top = middle - words / 2.;
        let edges = (f64::from(SIDE), f64::from(self.right()));
        match design {
            Design::Window => {
                let name = 24.;
                let area = Rect::new(
                    edges.0,
                    f64::from(top - 44. - name),
                    edges.1,
                    f64::from(top + words + 32.),
                );
                self.frame(area, name.into());
            }
            Design::Listing => {
                let area = Rect::new(
                    edges.0,
                    f64::from(top) - 53.,
                    edges.1,
                    f64::from(top + words) + 53.,
                );
                for from in [area.y0, area.y1 - 27.] {
                    let stripe = Rect::new(area.x0, from, area.x1, from + 27.);
                    self.fill(stripe.to_path(0.1), colors.stripe);
                }
                self.stroke(area.to_path(0.1), colors.edge, HAIR, None);
            }
            Design::Clover | Design::Simple => {}
        }
        for line in title {
            let middle = top + TITLE * 1.15 / 2.;
            self.text(left, middle, TITLE, colors.ink, Cut::Bold, &line);
            top += TITLE * 1.15;
        }
        if !subtitle.is_empty() {
            top += 10.;
        }
        for line in subtitle {
            let middle = top + SUBTITLE * 0.75;
            self.text(left, middle, SUBTITLE, colors.quiet, Cut::Regular, &line);
            top += SUBTITLE * 1.5;
        }
        top += 22.;
        let from = (f64::from(left), f64::from(top));
        self.rule(from, (f64::from(left + room), from.1), colors.edge, None);
        top += 12.;
        for line in facts {
            let mut across = left;
            for (text, cut) in line {
                let color = match cut {
                    Cut::Bold => colors.ink,
                    _ => colors.quiet,
                };
                across = self.text(across, top + 6.75, FACTS, color, cut, &text) + 14.;
            }
            top += 16.5;
        }
    }
}
