//! Divides files into pages. Every line has the same height and every character the
//! same width, so this only counts, and stays quick with a big project.
//!
//! All sizes are in points. The numbers are those of `src/print/pages.ts` in the web
//! IDE, so that both print the same.

use std::collections::VecDeque;
use std::ops::Range;

use clover_settings::settings::{Design, Paper, Print};

use crate::text::{Kind, Section, columns, width};

pub const SIDE: f32 = 40.;
pub const EDGE: f32 = 34.;
pub const HEADER: f32 = 24.;
const FOOTER: f32 = 22.;
pub const BETWEEN: f32 = 16.;
pub const CONTENTS_LINE: f32 = 18.;
pub const CONTENTS_TITLE: f32 = 52.;
pub const NUMBER_GAP: f32 = 12.;
/// A new file starts below another one only if this many lines fit.
const FEWEST_LINES: usize = 5;

/// Part of a line that fits the width, or what stands between blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Line {
        block: usize,
        line: usize,
        part: Range<usize>,
        /// Columns before the rest of a line that was too long.
        indent: usize,
    },
    Label(usize),
    Gap,
}

#[derive(Clone, Debug)]
pub struct Segment {
    pub section: usize,
    /// Whether the file starts here.
    pub is_first: bool,
    pub rows: Vec<Row>,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub enum Content {
    Title,
    /// The files that are listed, and whether the list starts here.
    Contents(Range<usize>, bool),
    Code(Vec<Segment>),
}

#[derive(Clone, Debug)]
pub struct Page {
    pub height: f32,
    pub content: Content,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub width: f32,
    pub line: f32,
    /// The room for the line numbers of each file.
    pub numbers: Vec<f32>,
    /// The bar with the name of a file.
    pub name: f32,
    /// Between a frame and the code, across and down.
    pub padding: (f32, f32),
    pub pages: Vec<Page>,
    /// The page on which each file starts, counted from 0.
    pub starts: Vec<usize>,
}

/// The places where a long line continues, preferably between two words.
pub fn wrap(text: &str, room: usize) -> Vec<(Range<usize>, usize)> {
    if text.len() <= room {
        return vec![(0..text.len(), 0)];
    }
    let start = text.len() - text.trim_start().len();
    let hanging = (start + 2).min(room / 2);
    let mut parts = Vec::new();
    let mut from = 0;
    while from < text.len() || parts.is_empty() {
        let indent = if parts.is_empty() { 0 } else { hanging };
        let room = room - indent;
        let (mut to, mut used, mut word) = (text.len(), 0, None);
        for (at, letter) in text[from..].char_indices() {
            used += width(letter);
            if used > room && at > 0 {
                to = from + at;
                break;
            }
            let end = from + at + letter.len_utf8();
            let ends_word = letter.is_whitespace() || matches!(letter, ',' | ';');
            if ends_word && used * 2 >= room && end > start {
                word = Some(end);
            }
        }
        if to < text.len()
            && let Some(word) = word
        {
            to = word;
        }
        parts.push((from..to, indent));
        from = to;
    }
    parts
}

fn rows(section: &Section, room: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    for (block, it) in section.blocks.iter().enumerate() {
        if block > 0 {
            rows.push(Row::Gap);
        }
        if it.label.is_some() {
            rows.push(Row::Label(block));
        }
        for (line, it) in it.lines.iter().enumerate() {
            rows.extend(
                wrap(&it.text, room)
                    .into_iter()
                    .map(|(part, indent)| Row::Line {
                        block,
                        line,
                        part,
                        indent,
                    }),
            );
        }
    }
    rows
}

impl Plan {
    /// `letter` is the width of a character at a size of 1. Paper always has its full
    /// height, but a picture can end where its code does.
    pub fn new(sections: &[Section], options: &Print, letter: f32, ends_early: bool) -> Self {
        let paper = match options.paper {
            Paper::A4 => (595.28, 841.89),
            Paper::Letter => (612., 792.),
        };
        let (width, height) = match options.landscape {
            true => (paper.1, paper.0),
            false => paper,
        };
        let line = options.text_size * 1.5;
        let is_framed = options.border || options.design != Design::Simple;
        let padding = if is_framed { (10., 8.) } else { (0., 4.) };
        // The bar of a window is always there.
        let has_name = options.file_names || options.design == Design::Window;
        let name = match options.design {
            _ if !has_name => 0.,
            Design::Clover | Design::Listing => 26.,
            Design::Simple | Design::Window => 24.,
        };
        let top = EDGE + if options.header { HEADER } else { 0. };
        let bottom = EDGE + if options.page_numbers { FOOTER } else { 0. };
        let room = height - top - bottom;
        let frame = name + 2. * padding.1;
        let letter = options.text_size * letter;

        let mut plan = Self {
            width,
            line,
            numbers: Vec::new(),
            name,
            padding,
            pages: Vec::new(),
            starts: Vec::new(),
        };
        let new_page = |content| Page { height, content };
        if options.title_page {
            plan.pages.push(new_page(Content::Title));
        }
        if options.contents && sections.len() > 1 {
            let mut fitting = ((room - CONTENTS_TITLE) / CONTENTS_LINE) as usize;
            let mut from = 0;
            while from < sections.len() {
                let to = (from + fitting).min(sections.len());
                let content = Content::Contents(from..to, from == 0);
                plan.pages.push(new_page(content));
                from = to;
                fitting = (room / CONTENTS_LINE) as usize;
            }
        }

        let mut segments: Vec<Segment> = Vec::new();
        let mut left = room;
        for (index, section) in sections.iter().enumerate() {
            let code = section.blocks.iter().filter(|it| it.kind == Kind::Code);
            let longest = code.map(|it| it.lines.len()).max().unwrap_or(0);
            let digits = longest.to_string().len().max(2) as f32;
            let numbers = match options.line_numbers {
                true => digits * letter + NUMBER_GAP,
                false => 0.,
            };
            plan.numbers.push(numbers);
            let across = width - 2. * SIDE - 2. * padding.0 - numbers;
            // Long file names or a large size must not leave less than nothing.
            let columns = ((across / letter + 1e-3) as usize).max(8);
            let mut rows = VecDeque::from(rows(section, columns));
            let mut is_first = true;
            while !rows.is_empty() {
                if !segments.is_empty() {
                    let least = frame + rows.len().min(FEWEST_LINES) as f32 * line;
                    left -= BETWEEN;
                    if options.new_pages || !is_first || left < least {
                        let done = std::mem::take(&mut segments);
                        plan.pages.push(new_page(Content::Code(done)));
                        left = room;
                    }
                }
                if is_first {
                    plan.starts.push(plan.pages.len());
                }
                while rows.front() == Some(&Row::Gap) {
                    rows.pop_front();
                }
                let fitting = ((left - frame) / line + 1e-3) as usize;
                let mut end = fitting.clamp(1, rows.len().max(1));
                // A label stays with what it names.
                if end > 1 && end < rows.len() && matches!(rows[end - 1], Row::Label(_)) {
                    end -= 1;
                }
                let taken: Vec<_> = rows.drain(..end.min(rows.len())).collect();
                let size = frame + taken.len() as f32 * line;
                left -= size;
                segments.push(Segment {
                    section: index,
                    is_first,
                    rows: taken,
                    height: size,
                });
                is_first = false;
            }
        }
        if !segments.is_empty() {
            let mut last = new_page(Content::Code(segments));
            if ends_early {
                last.height = (height - left.max(0.)).ceil();
            }
            plan.pages.push(last);
        }
        plan
    }
}

/// The start of a text that is too long, with an ellipsis.
pub fn shortened(text: &str, room: usize) -> String {
    if columns(text) <= room {
        return text.to_owned();
    }
    let mut used = 1;
    let fits = |letter: &char| {
        used += width(*letter);
        used <= room
    };
    text.chars().take_while(fits).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Block;

    fn section(name: &str, lines: usize) -> Section {
        let text = "int x;\n".repeat(lines);
        Section {
            name: name.into(),
            blocks: vec![Block::new(Kind::Code, None, &text, &Vec::new(), 4)],
        }
    }

    fn plan(sections: &[Section], options: Print) -> Plan {
        Plan::new(sections, &options, 0.6, false)
    }

    fn counts(plan: &Plan) -> Vec<Vec<usize>> {
        let pages = plan.pages.iter().filter_map(|page| match &page.content {
            Content::Code(segments) => Some(segments.iter().map(|it| it.rows.len()).collect()),
            _ => None,
        });
        pages.collect()
    }

    #[test]
    fn wraps_between_words() {
        let parts = |text, room| {
            let parts = wrap(text, room).into_iter();
            let parts = parts.map(|(part, indent)| (&text[part], indent));
            parts.collect::<Vec<_>>()
        };
        assert_eq!(parts("", 10), [("", 0)]);
        assert_eq!(parts("int a = 1;", 10), [("int a = 1;", 0)]);
        assert_eq!(
            parts("  call(one, two, three);", 14),
            [("  call(one, ", 0), ("two, ", 4), ("three);", 4)]
        );
        assert_eq!(
            parts("abcdefghij", 4),
            [("abcd", 0), ("ef", 2), ("gh", 2), ("ij", 2)]
        );
        // Each of these takes two columns.
        assert_eq!(
            parts("日本語日本語", 4),
            [("日本", 0), ("語", 2), ("日", 2), ("本", 2), ("語", 2)]
        );
        // One that is wider than the room still has to go somewhere.
        assert_eq!(parts("日本", 1), [("日", 0), ("本", 0)]);
    }

    #[test]
    fn every_line_is_on_a_page_once() {
        let sections = [section("a.c", 200), section("b.c", 3), section("c.c", 60)];
        for new_pages in [true, false] {
            for text_size in [6., 9., 14.] {
                let options = Print {
                    new_pages,
                    text_size,
                    ..Print::default()
                };
                let plan = plan(&sections, options);
                let total: usize = counts(&plan).iter().flatten().sum();
                assert_eq!(total, 263);
                for page in &plan.pages {
                    let Content::Code(segments) = &page.content else {
                        continue;
                    };
                    let used: f32 = segments.iter().map(|it| it.height).sum();
                    let used = used + (segments.len() - 1) as f32 * BETWEEN;
                    assert!(used <= page.height - 2. * EDGE - HEADER - FOOTER + 0.1);
                }
            }
        }
    }

    #[test]
    fn small_files_share_a_page_if_wanted() {
        let sections = [section("a.c", 3), section("b.c", 4)];
        let options = Print {
            contents: false,
            ..Print::default()
        };
        let apart = plan(&sections, options.clone());
        assert_eq!(
            (counts(&apart), &apart.starts),
            (vec![vec![3], vec![4]], &vec![0, 1])
        );
        let together = plan(
            &sections,
            Print {
                new_pages: false,
                ..options
            },
        );
        assert_eq!(
            (counts(&together), &together.starts),
            (vec![vec![3, 4]], &vec![0, 0])
        );
    }

    #[test]
    fn starts_count_the_pages_before() {
        let sections: Vec<_> = (0..60).map(|i| section(&format!("{i}.c"), 1)).collect();
        let options = Print {
            title_page: true,
            ..Print::default()
        };
        let plan = plan(&sections, options);
        assert!(matches!(plan.pages[0].content, Content::Title));
        assert!(matches!(plan.pages[1].content, Content::Contents(_, true)));
        assert!(matches!(plan.pages[2].content, Content::Contents(_, false)));
        assert_eq!((plan.starts[0], plan.starts[59]), (3, 62));
    }

    #[test]
    fn a_label_stays_with_its_cell() {
        let mut section = section("a.ccnb", 10);
        let more = Block::new(Kind::Code, Some("Cell 2".into()), "x;\n", &Vec::new(), 4);
        section.blocks.push(more);
        // From where the label would be the last line of a page.
        for lines in 1..120 {
            section.blocks[0] = Block::new(Kind::Code, None, &"y;\n".repeat(lines), &Vec::new(), 4);
            let plan = plan(std::slice::from_ref(&section), Print::default());
            for page in &plan.pages {
                let Content::Code(segments) = &page.content else {
                    continue;
                };
                let rows = &segments[0].rows;
                assert!(!matches!(rows.last(), Some(Row::Label(_))), "{lines}");
                assert_ne!(rows.first(), Some(&Row::Gap));
            }
        }
    }

    #[test]
    fn a_picture_ends_with_its_code() {
        let sections = [section("a.c", 3)];
        let plan = Plan::new(&sections, &Print::default(), 0.6, true);
        assert!(plan.pages[0].height < 250.);
        assert_eq!(shortened("src/long.c", 6), "src/l…");
        assert_eq!(shortened("a.c", 3), "a.c");
    }
}
