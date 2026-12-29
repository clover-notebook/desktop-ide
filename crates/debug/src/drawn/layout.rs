//! Gives everything in the drawing its place: functions below each other on the left, and
//! what pointers lead to on the right, further away with each pointer.

use clover_words::{plural, t};
use std::collections::HashMap;

use super::{Block, Leads, Moment, Thing};

/// The width of a letter in values, whose size is [`SIZE`].
const LETTER: f32 = 7.5;
pub const SIZE: f32 = 12.5;
pub const SMALL_LETTER: f32 = 6.4;
pub const SMALL: f32 = 10.5;
/// The height of a value.
const CELL: f32 = 24.;
const GAP: f32 = 6.;
/// Around everything in a card.
const PAD: f32 = 12.;
const TITLE: f32 = 34.;
/// Between cards.
const APART: f32 = 22.;
/// Between columns, with room for arrows.
const COLUMNS: f32 = 74.;
/// Elements beside each other before the next line starts.
const IN_A_LINE: usize = 8;
const LONGEST: usize = 36;
/// Room for a pointer.
const POINTER: f32 = 34.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Name,
    /// The number of an element.
    Index,
    Value,
    Text,
    /// It leads somewhere.
    Pointer,
    Nowhere,
    Freed,
    Unknown,
    /// How many are left out, or another remark.
    Note,
}

/// Words at a place, most of them in a box.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub look: Look,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub text: String,
    /// The whole value and its type, for the pointer.
    pub about: String,
    /// It has another value than at the moment before.
    pub is_new: bool,
}

/// A line around the parts of a structure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    /// A function that waits for the one that it called.
    Waiting,
    Running,
    Globals,
    Memory,
    Lost,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub kind: CardKind,
    pub title: String,
    /// The line or the size.
    pub about: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// The place in `Moment::areas`, if it is a function.
    pub area: Option<usize>,
}

/// From a pointer to what it leads to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    pub start: (f32, f32),
    /// The two points that bend it.
    pub bends: [(f32, f32); 2],
    pub end: (f32, f32),
    /// Where the arrow points: 1 to the right, -1 to the left.
    pub direction: f32,
    pub is_new: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub cards: Vec<Card>,
    pub frames: Vec<Frame>,
    pub items: Vec<Item>,
    pub arrows: Vec<Arrow>,
    pub width: f32,
    pub height: f32,
}

/// A place that a pointer can lead to.
struct Spot {
    x: f32,
    y: f32,
    right: f32,
    /// The card around it, whose edge the arrow meets if it leads to all of it.
    kind: String,
    size: f32,
}

struct Tip {
    x: f32,
    y: f32,
    to: u64,
    kind: String,
    is_new: bool,
    /// The right edge of the card that it is in.
    edge: f32,
}

struct Maker<'a> {
    drawing: Drawing,
    spots: HashMap<u64, Vec<Spot>>,
    tips: Vec<Tip>,
    before: Option<HashMap<u64, Vec<(&'a str, &'a str)>>>,
}

/// `before` is the moment before, to mark what changed.
pub fn arrange(moment: &Moment, before: Option<&Moment>) -> Drawing {
    let before = before.map(|before| {
        let mut values: HashMap<u64, Vec<(&str, &str)>> = HashMap::new();
        before.each(&mut |thing| {
            if let Some(address) = thing.address {
                let known = values.entry(address).or_default();
                known.push((&thing.kind, &thing.value));
            }
        });
        values
    });
    let mut maker = Maker {
        drawing: Drawing::default(),
        spots: HashMap::new(),
        tips: Vec::new(),
        before,
    };
    let mut y = 0.;
    let last = moment.areas.len().saturating_sub(1);
    let mut right: f32 = 0.;
    for (index, area) in moment.areas.iter().enumerate() {
        let is_globals = area.line == 0;
        let card = Card {
            kind: match (is_globals, index == last) {
                (true, _) => CardKind::Globals,
                (_, true) => CardKind::Running,
                _ => CardKind::Waiting,
            },
            title: match is_globals {
                true => area.name.clone(),
                false => format!("{}()", area.name),
            },
            about: match is_globals {
                true => String::new(),
                false => t!("line {line}", line = area.line),
            },
            x: 0.,
            y,
            width: 0.,
            height: 0.,
            area: (!is_globals).then_some(index),
        };
        let (width, height) = maker.card(card, &area.things, 0, None);
        right = right.max(width);
        y += height + APART;
    }
    // Functions below each other look calmer with the same width, which also changes
    // less from one moment to the next.
    right = (right / 40.).ceil() * 40.;
    for card in &mut maker.drawing.cards {
        card.width = right;
    }
    for tip in &mut maker.tips {
        tip.edge = right;
    }
    let mut height = y;
    let deepest = moment.blocks.iter().map(|block| block.level).max();
    let mut x = right + COLUMNS;
    for level in 1..=deepest.unwrap_or(0) {
        let mut y = 0.;
        let mut widest: f32 = 0.;
        let is_here = |block: &&Block| block.level == level;
        for block in moment.blocks.iter().filter(is_here) {
            let (width, height) = maker.block(block, x, y);
            widest = widest.max(width);
            y += height + APART;
        }
        height = height.max(y);
        if widest > 0. {
            x += widest + COLUMNS;
        }
    }
    maker.connect();
    maker.drawing.width = x - COLUMNS;
    maker.drawing.height = height - APART;
    maker.drawing
}

impl Maker<'_> {
    fn block(&mut self, block: &Block, x: f32, y: f32) -> (f32, f32) {
        let bytes = block.size.map(|size| {
            let count = usize::try_from(size).unwrap_or(usize::MAX);
            plural(count, "{count} byte", "{count} bytes", &[])
        });
        let card = Card {
            kind: match block.is_lost {
                true => CardKind::Lost,
                false => CardKind::Memory,
            },
            title: block.kind.clone(),
            about: bytes.unwrap_or_default(),
            x,
            y,
            width: 0.,
            height: 0.,
            area: None,
        };
        let spot = (block.address, block.kind.clone());
        self.card(card, &block.things, block.more, Some(spot))
    }

    fn card(
        &mut self,
        mut card: Card,
        things: &[Thing],
        more: u64,
        spot: Option<(u64, String)>,
    ) -> (f32, f32) {
        let (x, y) = (card.x + PAD, card.y + TITLE);
        let first_tip = self.tips.len();
        let whole = Thing {
            parts: things.to_vec(),
            ..Thing::default()
        };
        let (mut width, mut height) = match things {
            [] => (0., 0.),
            // What a pointer leads to has no name of its own.
            [only] if only.name.is_empty() => self.value(only, x, y),
            _ if whole.is_array() => self.elements(things, x, y),
            _ => self.rows(things, x, y),
        };
        let mut notes = Vec::new();
        if things.is_empty() && spot.is_none() {
            notes.push(t("No variables yet").to_owned());
        }
        if more > 0 {
            notes.push(t!("and {more} more", more));
        }
        if card.kind == CardKind::Lost {
            notes.push(t("Nothing here leads to it any more").to_owned());
        }
        for note in notes {
            let size = small(&note);
            if height > 0. {
                height += GAP;
            }
            self.words(Look::Note, x, y + height, size, 16., note);
            width = width.max(size);
            height += 16.;
        }
        let title = letters(&card.title) + 24. + small(&card.about);
        card.width = (width.max(title) + 2. * PAD).ceil();
        card.height = TITLE + height + PAD;
        for tip in &mut self.tips[first_tip..] {
            tip.edge = card.x + card.width;
        }
        if let Some((address, kind)) = spot {
            self.spots.entry(address).or_default().push(Spot {
                x: card.x,
                y: card.y + TITLE / 2.,
                right: card.x + card.width,
                kind,
                size: f32::MAX,
            });
        }
        let size = (card.width, card.height);
        self.drawing.cards.push(card);
        size
    }

    /// Names on the left, values on the right.
    fn rows(&mut self, things: &[Thing], x: f32, y: f32) -> (f32, f32) {
        let names = things.iter().map(|thing| letters(&name_of(thing)));
        let left = names.fold(0., f32::max) + 10.;
        let (mut width, mut height) = (0_f32, 0.);
        for thing in things {
            if height > 0. {
                height += GAP;
            }
            let name = name_of(thing);
            let size = letters(&name);
            self.words(Look::Name, x, y + height, size, CELL, name);
            let (wide, high) = self.value(thing, x + left, y + height);
            width = width.max(left + wide);
            height += high;
        }
        (width, height)
    }

    fn value(&mut self, thing: &Thing, x: f32, y: f32) -> (f32, f32) {
        let size = if thing.parts.is_empty() {
            self.cell(thing, x, y)
        } else if thing.is_array() {
            self.array(thing, x, y)
        } else {
            let (width, height) = self.rows(&thing.parts, x + 8., y + 8.);
            let size = (width + 16., height + 16.);
            self.drawing.frames.push(Frame {
                x,
                y,
                width: size.0,
                height: size.1,
            });
            size
        };
        if let Some(address) = thing.address {
            self.spots.entry(address).or_default().push(Spot {
                x,
                y: y + CELL / 2.,
                right: x + size.0,
                kind: thing.kind.clone(),
                size: size.0 * size.1,
            });
        }
        size
    }

    fn array(&mut self, thing: &Thing, x: f32, y: f32) -> (f32, f32) {
        let (mut width, mut height) = self.elements(&thing.parts, x, y);
        if thing.more {
            let note = t("and more").to_owned();
            width = width.max(small(&note));
            self.words(Look::Note, x, y + height + 4., small(&note), 16., note);
            height += 20.;
        }
        (width, height)
    }

    fn elements(&mut self, things: &[Thing], x: f32, y: f32) -> (f32, f32) {
        if things.iter().any(|thing| !thing.parts.is_empty()) {
            // A table, or structures below each other.
            return self.rows(things, x, y);
        }
        let sizes = things.iter().map(cell_width);
        let wide = sizes.fold(0., f32::max);
        let (mut width, mut height) = (0_f32, 0.);
        for (row, line) in things.chunks(IN_A_LINE).enumerate() {
            if row > 0 {
                height += GAP;
            }
            for (column, thing) in line.iter().enumerate() {
                let at = x + column as f32 * (wide - 1.);
                self.wide_cell(thing, at, y + height, wide);
                let number = thing.name.trim_matches(['[', ']']).to_owned();
                self.words(Look::Index, at, y + height + CELL, wide, 14., number);
                if let Some(address) = thing.address {
                    self.spots.entry(address).or_default().push(Spot {
                        x: at,
                        y: y + height + CELL / 2.,
                        right: at + wide,
                        kind: thing.kind.clone(),
                        size: wide * CELL,
                    });
                }
                width = width.max(at + wide - x);
            }
            height += CELL + 14.;
        }
        (width, height)
    }

    fn cell(&mut self, thing: &Thing, x: f32, y: f32) -> (f32, f32) {
        let width = cell_width(thing);
        self.wide_cell(thing, x, y, width);
        (width, CELL)
    }

    fn wide_cell(&mut self, thing: &Thing, x: f32, y: f32, width: f32) {
        let is_new = self.is_new(thing);
        let (look, text) = shown(thing);
        if let Some(Leads::To(to)) = thing.leads {
            let kind = thing.kind.trim_end_matches("const").trim_end();
            self.tips.push(Tip {
                x: x + width / 2.,
                y: y + CELL / 2.,
                to,
                kind: kind.strip_suffix('*').unwrap_or(kind).trim_end().to_owned(),
                is_new,
                edge: x + width,
            });
        }
        let about = match thing.value.is_empty() {
            true => thing.kind.clone(),
            false => format!("{}\n{}", thing.value, thing.kind),
        };
        self.drawing.items.push(Item {
            look,
            x,
            y,
            width,
            height: CELL,
            text,
            about,
            is_new,
        });
    }

    fn is_new(&self, thing: &Thing) -> bool {
        let (Some(before), Some(address)) = (&self.before, thing.address) else {
            return false;
        };
        let value = (thing.kind.as_str(), thing.value.as_str());
        !before.get(&address).is_some_and(|all| all.contains(&value))
    }

    fn words(&mut self, look: Look, x: f32, y: f32, width: f32, height: f32, text: String) {
        self.drawing.items.push(Item {
            look,
            x,
            y,
            width,
            height,
            text,
            about: String::new(),
            is_new: false,
        });
    }

    fn connect(&mut self) {
        for tip in &self.tips {
            let Some(spots) = self.spots.get(&tip.to) else {
                continue;
            };
            // A structure starts where its first part does, so the type decides, and
            // without one the largest.
            let is_same = |spot: &Spot| plain(&spot.kind) == plain(&tip.kind);
            let best = spots.iter().max_by(|a, b| {
                let order = |spot: &Spot| (is_same(spot), spot.size);
                let (a, b) = (order(a), order(b));
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
            });
            let Some(spot) = best else { continue };
            let start = (tip.x, tip.y);
            let arrow = if spot.x > tip.edge {
                let bend = ((spot.x - tip.x) / 2.).clamp(24., 90.);
                Arrow {
                    start,
                    bends: [(tip.x + bend, tip.y), (spot.x - bend, spot.y)],
                    end: (spot.x, spot.y),
                    direction: 1.,
                    is_new: tip.is_new,
                }
            } else {
                // Back to the same or an earlier column, around the outside.
                let out = tip.edge.max(spot.right) + 26. + (spot.y - tip.y).abs() * 0.08;
                Arrow {
                    start,
                    bends: [(out + 12., tip.y), (out + 12., spot.y)],
                    end: (spot.right, spot.y),
                    direction: -1.,
                    is_new: tip.is_new,
                }
            };
            self.drawing.arrows.push(arrow);
        }
    }
}

fn plain(kind: &str) -> String {
    let words = kind.split_whitespace().filter(|&word| word != "const");
    words.collect::<Vec<_>>().join(" ")
}

fn name_of(thing: &Thing) -> String {
    let name = match thing.name.is_empty() {
        true => t("(no name)"),
        false => &thing.name,
    };
    shorten(name, 24)
}

/// How a value looks, and its words.
fn shown(thing: &Thing) -> (Look, String) {
    match thing.leads {
        Some(Leads::Nowhere) => (Look::Nowhere, thing.value.clone()),
        Some(Leads::Freed(_)) => (Look::Freed, "freed".to_owned()),
        Some(Leads::To(_)) => (Look::Pointer, String::new()),
        Some(Leads::Unknown(address)) => match thing.text() {
            Some(text) => (Look::Text, shorten(text, LONGEST)),
            None => (Look::Unknown, format!("0x{address:x}")),
        },
        None => {
            let is_text = thing.value.starts_with(['"', '\'']) || thing.text().is_some();
            let look = match is_text {
                true => Look::Text,
                false => Look::Value,
            };
            let text = match thing.value.is_empty() {
                true => "empty",
                false => &thing.value,
            };
            // What comes after its end is only there by chance.
            let text = match text.split_once("\\0") {
                Some((start, _)) if text.starts_with('"') => format!("{start}\""),
                _ => text.to_owned(),
            };
            (look, shorten(&text, LONGEST))
        }
    }
}

fn cell_width(thing: &Thing) -> f32 {
    let (look, text) = shown(thing);
    match look {
        Look::Pointer => POINTER,
        _ => (letters(&text) + 14.).max(30.),
    }
}

fn letters(text: &str) -> f32 {
    text.chars().count() as f32 * LETTER
}

fn small(text: &str) -> f32 {
    text.chars().count() as f32 * SMALL_LETTER
}

fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let start: String = text.chars().take(most - 1).collect();
    format!("{start}…")
}

#[cfg(test)]
mod tests {
    use super::super::Area;
    use super::*;

    fn thing(name: &str, kind: &str, address: u64, value: &str) -> Thing {
        Thing {
            name: name.into(),
            kind: kind.into(),
            address: Some(address),
            value: value.into(),
            ..Thing::default()
        }
    }

    fn list(value: &str) -> Moment {
        let mut head = thing("list", "Node *", 100, "0x200");
        head.leads = Some(Leads::To(0x200));
        let mut back = thing("back", "Node **", 0x208, "0x64");
        back.leads = Some(Leads::To(100));
        let mut node = thing("", "Node", 0x200, "");
        node.parts = vec![thing("value", "int", 0x200, value), back];
        Moment {
            areas: vec![Area {
                name: "main".into(),
                line: 3,
                things: vec![head],
                ..Area::default()
            }],
            blocks: vec![Block {
                address: 0x200,
                kind: "Node".into(),
                things: vec![node],
                level: 1,
                ..Block::default()
            }],
            ..Moment::default()
        }
    }

    #[test]
    fn becomes_a_picture_that_shows_everything() {
        let mut moment = list("7");
        let mut text = thing("text", "char *", 300, "\"a<b>&c\u{1}\"");
        text.leads = None;
        moment.areas[0].things.push(text);
        let drawing = arrange(&moment, None);
        let color = |name: &str| name.to_owned();
        let colors = super::super::svg::Colors {
            background: color("white"),
            card: color("snow"),
            field: color("ivory"),
            line: color("gray"),
            text: color("black"),
            soft: color("dimgray"),
            muted: color("silver"),
            accent: color("green"),
            pointer: color("blue"),
            value: color("brown"),
            string: color("teal"),
            warning: color("orange"),
            bad: color("red"),
        };
        let svg = super::super::svg::svg(&drawing, "list.c:3", "Step 1", &colors);
        assert!(svg.contains(">list.c:3<") && svg.contains(">Step 1<"));
        assert!(svg.contains("a&lt;b&gt;&amp;c") && !svg.contains('\u{1}'));
        assert_eq!(svg.matches("<circle").count(), 2);
        assert_eq!(svg.matches("<path d=\"M").count(), 2 * drawing.arrows.len());
        assert!(
            drawing
                .cards
                .iter()
                .all(|card| svg.contains(&format!(">{}<", card.title)))
        );
    }

    #[test]
    fn leads_arrows_to_what_they_mean() {
        let drawing = arrange(&list("7"), None);
        let [there, back] = &drawing.arrows[..] else {
            panic!("{:?}", drawing.arrows);
        };
        let block = &drawing.cards[1];
        // To the whole structure, not to its first part at the same address.
        assert_eq!(there.end, (block.x, block.y + TITLE / 2.));
        assert_eq!((there.direction, back.direction), (1., -1.));
        assert!(drawing.width >= block.x + block.width);
        // Nothing lies on something else.
        let function = &drawing.cards[0];
        assert!(function.x + function.width < block.x);
    }

    #[test]
    fn ends_a_text_where_the_program_does() {
        let mut moment = Moment::default();
        let name = thing("name", "char[20]", 100, r#""Ada\0\0\xe0\U00000001""#);
        moment.areas.push(Area {
            name: "main".into(),
            line: 3,
            things: vec![name],
            ..Area::default()
        });
        let drawing = arrange(&moment, None);
        let text = drawing.items.iter().find(|item| item.look == Look::Text);
        let text = text.unwrap();
        assert_eq!(text.text, "\"Ada\"");
        assert!(text.about.contains("U00000001"));
    }

    #[test]
    fn marks_what_changed() {
        let (before, after) = (list("7"), list("8"));
        let drawing = arrange(&after, Some(&before));
        let new: Vec<_> = drawing.items.iter().filter(|item| item.is_new).collect();
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].text, "8");
        let same = arrange(&after, Some(&after));
        assert!(same.items.iter().all(|item| !item.is_new));
    }
}
