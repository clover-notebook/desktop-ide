//! Where a PDF leads: links on its pages and its list of chapters.

use std::collections::HashSet;

use hayro::hayro_syntax::object::{Array, Dict, Name, ObjRef, Object, ObjectIdentifier, Rect};
use hayro::hayro_syntax::object::{MaybeRef, String as Written};
use hayro::hayro_syntax::page::Page;

use crate::{Area, File, to_page};

const MOST_ENTRIES: usize = 5000;
const DEEPEST: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    /// A page, from 0, and how far down on it.
    Page(usize, Option<f32>),
    /// An address as the file has it. It can be anything.
    Address(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub place: Area,
    pub goal: Goal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub depth: usize,
    pub goal: Option<Goal>,
}

/// Text outside of pages is UTF-16 or UTF-8 with a mark, or nearly Latin-1.
pub(crate) fn written(bytes: &[u8]) -> String {
    if let Some(wide) = bytes.strip_prefix(b"\xfe\xff") {
        let units: Vec<_> = wide
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(text) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        return String::from_utf8_lossy(text).into_owned();
    }
    let letter = |byte: &u8| match byte {
        0x84 => '—',
        0x85 => '–',
        0x8d => '“',
        0x8e => '”',
        0x8f => '‘',
        0x90 => '’',
        0x83 => '…',
        0x80 => '•',
        0x93 => 'ﬁ',
        0x94 => 'ﬂ',
        0xa0 => '€',
        _ => char::from(*byte),
    };
    bytes.iter().map(letter).collect()
}

impl File {
    fn root(&self) -> Option<Dict<'_>> {
        let xref = self.pdf.xref();
        xref.get(xref.root_id())
    }

    pub(crate) fn links_of(&self, page: &Page<'_>) -> Vec<Link> {
        let Some(notes) = page.raw().get::<Array<'_>>("Annots") else {
            return Vec::new();
        };
        let transform = to_page(page);
        let links = notes.filter_iter::<Dict<'_>>().filter_map(|note| {
            let kind = note.get::<Name<'_>>("Subtype")?;
            if kind.as_ref() != b"Link" {
                return None;
            }
            let place = note.get::<Rect>("Rect")?;
            let place = hayro::kurbo::Rect::new(place.x0, place.y0, place.x1, place.y1);
            let place = transform.transform_rect_bbox(place);
            Some(Link {
                goal: self.goal(&note)?,
                place: Area {
                    left: place.x0 as f32,
                    top: place.y0 as f32,
                    right: place.x1 as f32,
                    bottom: place.y1 as f32,
                },
            })
        });
        links.collect()
    }

    /// Where a link or a chapter leads. Anything but a page or an address, such as
    /// starting a program, is left out.
    fn goal(&self, from: &Dict<'_>) -> Option<Goal> {
        if let Some(place) = from.get::<Object<'_>>("Dest") {
            return self.place(place, 0);
        }
        let action = from.get::<Dict<'_>>("A")?;
        match action.get::<Name<'_>>("S")?.as_ref() {
            b"GoTo" => self.place(action.get("D")?, 0),
            b"URI" => {
                let address = action.get::<Written<'_>>("URI")?;
                let address = String::from_utf8_lossy(address.as_bytes())
                    .trim()
                    .to_owned();
                Some(Goal::Address(address))
            }
            _ => None,
        }
    }

    fn place(&self, place: Object<'_>, depth: usize) -> Option<Goal> {
        if depth > 4 {
            return None;
        }
        match place {
            Object::Array(place) => self.place_in(&place),
            Object::Dict(place) => self.place(place.get("D")?, depth + 1),
            Object::Name(name) => {
                let known = self.root()?.get::<Dict<'_>>("Dests")?;
                self.place(known.get(name.as_ref())?, depth + 1)
            }
            Object::String(name) => {
                let names = self.root()?.get::<Dict<'_>>("Names")?;
                let tree = names.get::<Dict<'_>>("Dests")?;
                self.place(named(&tree, name.as_bytes(), 0)?, depth + 1)
            }
            _ => None,
        }
    }

    fn place_in(&self, place: &Array<'_>) -> Option<Goal> {
        let first = place.raw_iter().next()?;
        let number = match first {
            MaybeRef::Ref(page) => *self.numbers.get(&ObjectIdentifier::from(page))?,
            MaybeRef::NotRef(number) => usize::try_from(number.into_i32()?).ok()?,
        };
        let page = self.pdf.pages().get(number)?;
        let mut rest = place.iter::<Object<'_>>().skip(1);
        let way = rest.next().and_then(Object::into_name);
        let numbers: Vec<_> = rest.map(Object::into_f32).collect();
        let down = match way.as_ref().map(|way| way.as_ref()) {
            Some(b"XYZ") => numbers.get(1).copied().flatten(),
            Some(b"FitH" | b"FitBH") => numbers.first().copied().flatten(),
            Some(b"FitR") => numbers.get(3).copied().flatten(),
            _ => None,
        };
        let across = numbers.first().copied().flatten().unwrap_or(0.);
        let down = down.map(|down| {
            let point = hayro::kurbo::Point::new(across.into(), down.into());
            let height = self.sizes[number].1;
            ((to_page(page) * point).y as f32).clamp(0., height)
        });
        Some(Goal::Page(number, down))
    }

    pub(crate) fn read_contents(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        if let Some(all) = self.root().and_then(|root| root.get("Outlines")) {
            self.chapters(&all, 0, &mut seen, &mut entries);
        }
        entries
    }

    fn chapters(
        &self,
        parent: &Dict<'_>,
        depth: usize,
        seen: &mut HashSet<ObjRef>,
        entries: &mut Vec<Entry>,
    ) {
        let mut next = parent.get_ref("First");
        while let Some(id) = next {
            if entries.len() >= MOST_ENTRIES || !seen.insert(id) {
                return;
            }
            let Some(chapter) = self.pdf.xref().get::<Dict<'_>>(id.into()) else {
                return;
            };
            let title = chapter.get::<Written<'_>>("Title");
            let title = title.map_or(String::new(), |title| written(title.as_bytes()));
            let title: Vec<_> = title.split_whitespace().collect();
            entries.push(Entry {
                title: title.join(" "),
                depth,
                goal: self.goal(&chapter),
            });
            if depth < DEEPEST {
                self.chapters(&chapter, depth + 1, seen, entries);
            }
            next = chapter.get_ref("Next");
        }
    }
}

/// Looks a name up in a tree of sorted names.
fn named<'a>(tree: &Dict<'a>, name: &[u8], depth: usize) -> Option<Object<'a>> {
    if depth > DEEPEST {
        return None;
    }
    if let Some(names) = tree.get::<Array<'_>>("Names") {
        let mut all = names.iter::<Object<'_>>();
        while let (Some(known), Some(place)) = (all.next(), all.next()) {
            if known.into_string().is_some_and(|it| it.as_bytes() == name) {
                return Some(place);
            }
        }
    }
    let inside = tree.get::<Array<'_>>("Kids")?;
    inside.filter_iter::<Dict<'_>>().find_map(|kid| {
        let ends = kid.get::<Array<'_>>("Limits");
        let mut ends = ends.iter().flat_map(|ends| ends.iter::<Written<'_>>());
        if let (Some(first), Some(last)) = (ends.next(), ends.next())
            && (name < first.as_bytes() || name > last.as_bytes())
        {
            return None;
        }
        named(&kid, name, depth + 1)
    })
}
