//! How a structure lies in the memory, from what clangd says about each of its parts.

use std::ops::Range;

use clover_words::t;
use lsp_types::request::{DocumentSymbolRequest, GotoTypeDefinition, HoverRequest};
use lsp_types::{
    DocumentSymbolParams, GotoDefinitionParams, GotoDefinitionResponse, Hover, HoverContents,
    HoverParams, Location, Position, TextDocumentIdentifier, TextDocumentPositionParams, Uri,
};

use crate::outline::{self, Kind, Name};
use crate::server::{Failure, Server};

/// How many bytes a line of the picture has.
pub const LINE: u64 = 8;
/// More lines than this that look the same become one.
const MOST_SAME: u64 = 4;

/// What clangd says when the pointer rests on a type or a field. All in bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Facts {
    offset: Option<u64>,
    size: Option<u64>,
    alignment: Option<u64>,
}

/// Reads the words that clangd writes for people.
fn facts(words: &str) -> Facts {
    let mut facts = Facts::default();
    for line in words.lines() {
        let line = line.trim();
        if let Some(offset) = line.strip_prefix("Offset: ") {
            facts.offset = bits(offset);
        } else if let Some(size) = line.strip_prefix("Size: ") {
            let (size, alignment) = size.split_once(", alignment ").unwrap_or((size, ""));
            // How much stays empty after it is clear from the next part.
            let size = size.split_once(" (+").map_or(size, |(size, _)| size);
            facts.size = bits(size);
            facts.alignment = bits(alignment);
        }
    }
    facts
}

/// Reads amounts such as `4 bytes`, `3 bits` and `64 bytes and 3 bits`.
fn bits(words: &str) -> Option<u64> {
    let parts = words.trim().split(" and ").map(|part| {
        let (number, unit) = part.split_once(' ')?;
        let number: u64 = number.parse().ok()?;
        match unit {
            "byte" | "bytes" => number.checked_mul(8),
            "bit" | "bits" => Some(number),
            _ => None,
        }
    });
    parts.sum()
}

/// A field, or a structure without a name inside of this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    /// Its type.
    pub kind: String,
    /// In bits, from the start of the structure.
    pub bits: Range<u64>,
    /// In bits. Older versions of clangd don't tell it.
    pub alignment: Option<u64>,
    /// Where it is in the code.
    pub place: lsp_types::Range,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub name: String,
    /// Such as `struct`.
    pub kind: String,
    pub place: Location,
    pub parts: Vec<Part>,
    /// In bits, with what stays empty at the end.
    pub size: u64,
    pub alignment: Option<u64>,
}

/// What a piece of the memory belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Part(usize),
    /// The parents of a class and what it needs for virtual functions.
    Parents,
    Nobody,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub owner: Owner,
    pub bits: Range<u64>,
}

/// A line of the picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Pieces(Vec<Piece>),
    /// Many lines that belong to one owner only.
    Same(Owner, Range<u64>),
}

/// Which one to look at.
pub enum Which {
    /// The one that is written around this place.
    In(Location),
    /// One that was looked at before. The code around it can be another by now.
    Known(Uri, String),
}

/// Where the type of the name at a place is written. From the name of a `typedef`, it
/// leads to what this stands for, so ask again until the answer stays the same.
pub async fn find(
    server: &Server,
    at: TextDocumentPositionParams,
) -> Result<Option<Location>, Failure> {
    let answer = server.request::<GotoTypeDefinition>(GotoDefinitionParams {
        text_document_position_params: at,
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    });
    let first = |places: Vec<Location>| places.into_iter().next();
    Ok(match answer.get().await? {
        Some(GotoDefinitionResponse::Scalar(place)) => Some(place),
        Some(GotoDefinitionResponse::Array(places)) => first(places),
        Some(GotoDefinitionResponse::Link(links)) => {
            let link = links.into_iter().next();
            link.map(|link| Location::new(link.target_uri, link.target_selection_range))
        }
        None => None,
    })
}

/// How the type at a place lies in the memory. The words of an error are for people.
pub async fn read(server: &Server, which: Which) -> Result<Layout, String> {
    let failed = |error: Failure| error.to_string();
    let uri = match &which {
        Which::In(place) => place.uri.clone(),
        Which::Known(uri, _) => uri.clone(),
    };
    let names = server.request::<DocumentSymbolRequest>(DocumentSymbolParams {
        text_document: TextDocumentIdentifier::new(uri.clone()),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    });
    let names = outline::names(names.get().await.map_err(failed)?);
    let is_type = |name: &Name| name.kind == Kind::Type;
    let at = match &which {
        Which::In(place) => {
            let place = place.range.start;
            let is_in =
                |name: &Name| name.range.start <= place && place <= name.range.end && is_type(name);
            names.iter().rposition(is_in)
        }
        Which::Known(_, known) => names.iter().position(|it| is_type(it) && it.name == *known),
    };
    let at = at.ok_or(t("This type has no size of its own."))?;
    let all = &names[at];
    let inside = inside(&names, at);
    // clangd answers all of these from the same reading.
    let ask = |place: Position| {
        server.request::<HoverRequest>(HoverParams {
            text_document_position_params: TextDocumentPositionParams::new(
                TextDocumentIdentifier::new(uri.clone()),
                place,
            ),
            work_done_progress_params: Default::default(),
        })
    };
    // A structure whose name is that of a typedef only knows its size at its start.
    let asked = [ask(all.place.start), ask(all.range.start)];
    let parts: Vec<_> = inside
        .into_iter()
        .map(|index| {
            let start = match names[index].kind {
                // Its place is where its first word is.
                Kind::Type => names[index].range.start,
                _ => names[index].place.start,
            };
            (index, ask(start))
        })
        .collect();
    let mut known = Facts::default();
    for answer in asked {
        let words = words(answer.get().await.map_err(failed)?);
        if known.size.is_none() {
            known = facts(&words);
        }
    }
    let mut found = Vec::new();
    for (index, answer) in parts {
        let words = words(answer.get().await.map_err(failed)?);
        // One for all, which is somewhere else.
        if words.starts_with("### static") {
            continue;
        }
        let name = &names[index];
        let (label, kind) = match name.kind {
            Kind::Type => (members(&names, index), name.detail.clone()),
            _ if name.name == "(anonymous)" => (t("unnamed").to_owned(), name.detail.clone()),
            _ => (name.name.clone(), name.detail.clone()),
        };
        found.push((label, kind, name.place, facts(&words)));
    }
    let is_union = all.detail.ends_with("union");
    let unknown = || match all.detail.contains("template") {
        true => t!(
            "The size of “{name}” depends on the types that it is used with.",
            name = all.name
        ),
        false => t!(
            "The size of “{name}” isn't known. Its code may have mistakes.",
            name = all.name
        ),
    };
    let size = known.size.ok_or_else(unknown)?;
    Ok(Layout {
        name: all.name.clone(),
        kind: all.detail.clone(),
        place: Location::new(uri, all.place),
        parts: place(found, is_union).ok_or_else(unknown)?,
        size,
        alignment: known.alignment,
    })
}

fn words(answer: Option<Hover>) -> String {
    match answer.map(|answer| answer.contents) {
        Some(HoverContents::Markup(text)) => text.value,
        _ => String::new(),
    }
}

/// The names right inside of another that can take memory.
fn inside(names: &[Name], at: usize) -> Vec<usize> {
    let depth = names[at].depth;
    let rest = (at + 1..names.len()).take_while(|&index| names[index].depth > depth);
    let inside: Vec<_> = rest.filter(|&it| names[it].depth == depth + 1).collect();
    // `struct { int x; } place;` is one field with a type that has no name.
    let has_field = |index: usize| {
        let start = names[index].range.start;
        let mut others = inside.iter().map(|&other| &names[other]);
        others.any(|other| other.kind == Kind::Field && other.range.start == start)
    };
    let takes_memory = |&index: &usize| match names[index].kind {
        Kind::Field => true,
        Kind::Type => names[index].is_unnamed && !has_field(index),
        _ => false,
    };
    inside.iter().copied().filter(takes_memory).collect()
}

/// What to call a structure that has no name.
fn members(names: &[Name], at: usize) -> String {
    let inside = inside(names, at);
    let mut members: Vec<_> = inside.iter().map(|&it| names[it].name.as_str()).collect();
    if members.len() > 3 {
        members.truncate(3);
        members.push("…");
    }
    members.join(", ")
}

type Found = (String, String, lsp_types::Range, Facts);

/// Nothing if the size of a part isn't known, as in a template.
fn place(found: Vec<Found>, is_union: bool) -> Option<Vec<Part>> {
    let mut end = 0;
    let mut parts = Vec::new();
    for (name, kind, place, facts) in found {
        let size = match facts.size {
            Some(size) => size,
            // An array without a size at the end: what follows belongs to it.
            None if facts.offset.is_some() => 0,
            None => return None,
        };
        // clangd leaves the offset out for parts without a name and in a union.
        let start = match facts.offset {
            Some(offset) => offset,
            None if is_union => 0,
            None => u64::next_multiple_of(end, facts.alignment?.max(1)),
        };
        end = start + size;
        // `int : 0;` only says where the next one starts.
        if size == 0 && name == t("unnamed") {
            continue;
        }
        parts.push(Part {
            name,
            kind,
            bits: start..end,
            alignment: facts.size.and(facts.alignment),
            place,
        });
    }
    Some(parts)
}

impl Layout {
    /// The whole memory in its order. In a union, only the largest part is there.
    pub fn pieces(&self) -> Vec<Piece> {
        let mut order: Vec<_> = (0..self.parts.len()).collect();
        order.sort_by_key(|&index| {
            let bits = &self.parts[index].bits;
            (bits.start, std::cmp::Reverse(bits.end))
        });
        let mut pieces = Vec::new();
        let mut end = 0;
        for index in order {
            let bits = &self.parts[index].bits;
            if bits.start > end {
                // What comes before the first part is no gap.
                let owner = match pieces.is_empty() {
                    true => Owner::Parents,
                    false => Owner::Nobody,
                };
                pieces.push(Piece {
                    owner,
                    bits: end..bits.start,
                });
            }
            if bits.end > end {
                pieces.push(Piece {
                    owner: Owner::Part(index),
                    bits: end.max(bits.start)..bits.end,
                });
                end = bits.end;
            }
        }
        if end < self.size {
            pieces.push(Piece {
                owner: Owner::Nobody,
                bits: end..self.size,
            });
        }
        pieces
    }

    /// How many bits nothing uses.
    pub fn empty(&self) -> u64 {
        let pieces = self.pieces().into_iter();
        let empty = pieces.filter(|piece| piece.owner == Owner::Nobody);
        empty.map(|piece| piece.bits.end - piece.bits.start).sum()
    }

    /// The picture, in lines of the same length.
    pub fn lines(&self) -> Vec<Line> {
        let length = LINE * 8;
        let mut lines: Vec<Line> = Vec::new();
        let mut line = Vec::new();
        for Piece { owner, bits } in self.pieces() {
            let mut start = bits.start;
            while start < bits.end {
                let full = (bits.end - start) / length;
                if start % length == 0 && full > MOST_SAME {
                    let end = start + full * length;
                    lines.push(Line::Same(owner, start..end));
                    start = end;
                    continue;
                }
                let end = bits.end.min((start / length + 1) * length);
                line.push(Piece {
                    owner,
                    bits: start..end,
                });
                if end % length == 0 {
                    lines.push(Line::Pieces(std::mem::take(&mut line)));
                }
                start = end;
            }
        }
        if !line.is_empty() {
            lines.push(Line::Pieces(line));
        }
        lines
    }

    /// The order of the parts that needs less memory, and how much, if there is one.
    pub fn better_order(&self) -> Option<(Vec<usize>, u64)> {
        let first = self.parts.first()?.bits.start;
        let alignment = self.alignment?.max(1);
        let alignments: Option<Vec<_>> = self.parts.iter().map(|it| it.alignment).collect();
        let alignments = alignments?;
        let try_order = |order: &[usize]| {
            let mut end = first;
            let mut starts = Vec::new();
            for &index in order {
                let bits = &self.parts[index].bits;
                let start = u64::next_multiple_of(end, alignments[index].max(1));
                starts.push(start);
                end = start + (bits.end - bits.start);
            }
            (starts, u64::next_multiple_of(end, alignment))
        };
        let mut order: Vec<_> = (0..self.parts.len()).collect();
        // Something else decides here when this doesn't lead to what the compiler does,
        // such as fields that share a byte, `alignas` or a union.
        let now: Vec<_> = self.parts.iter().map(|part| part.bits.start).collect();
        if try_order(&order) != (now, self.size) {
            return None;
        }
        order.sort_by_key(|&index| std::cmp::Reverse(alignments[index]));
        let (_, size) = try_order(&order);
        (size < self.size).then_some((order, size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_clangd_says() {
        let words = "### field `id`\n\n---\nType: `int`\nOffset: 8 bytes\nSize: 4 bytes (+4 bytes padding), alignment 4 bytes\n";
        let expected = Facts {
            offset: Some(64),
            size: Some(32),
            alignment: Some(32),
        };
        assert_eq!(facts(words), expected);
        let words = "Offset: 64 bytes and 3 bits  \nSize: 7 bits (+54 bits padding)  ";
        let expected = Facts {
            offset: Some(515),
            size: Some(7),
            alignment: None,
        };
        assert_eq!(facts(words), expected);
        assert_eq!(facts("Type: `T`"), Facts::default());
    }

    /// Parts with their start, size and alignment in bytes.
    fn layout(parts: &[(u64, u64, u64)], size: u64, alignment: u64) -> Layout {
        let part = |&(start, size, alignment): &(u64, u64, u64)| Part {
            name: String::new(),
            kind: String::new(),
            bits: start * 8..(start + size) * 8,
            alignment: Some(alignment * 8),
            place: Default::default(),
        };
        Layout {
            name: String::new(),
            kind: String::new(),
            place: Location::new("file:///a.c".parse().unwrap(), Default::default()),
            parts: parts.iter().map(part).collect(),
            size: size * 8,
            alignment: Some(alignment * 8),
        }
    }

    #[test]
    fn finds_gaps_and_a_better_order() {
        let layout = layout(&[(0, 1, 1), (8, 8, 8), (16, 4, 4)], 24, 8);
        let owners: Vec<_> = layout.pieces().iter().map(|piece| piece.owner).collect();
        use Owner::{Nobody, Part};
        assert_eq!(owners, [Part(0), Nobody, Part(1), Part(2), Nobody]);
        assert_eq!(layout.empty(), 11 * 8);
        assert_eq!(layout.better_order(), Some((vec![1, 2, 0], 16 * 8)));
    }

    #[test]
    fn gives_no_advice_where_something_else_decides() {
        // Behind the pointer to virtual functions, and another order needs as much.
        let ship = layout(&[(8, 4, 4), (16, 8, 8), (24, 8, 8)], 32, 8);
        assert_eq!(ship.pieces()[0].owner, Owner::Parents);
        assert_eq!((ship.empty(), ship.better_order()), (32, None));
        // A union, and a part that `alignas` moved.
        assert_eq!(layout(&[(0, 4, 4), (0, 9, 1)], 12, 4).better_order(), None);
        assert_eq!(
            layout(&[(0, 1, 1), (32, 4, 4)], 64, 32).better_order(),
            None
        );
    }

    #[test]
    fn makes_long_parts_short() {
        let lines = layout(&[(0, 4, 4), (4, 100, 1), (104, 8, 8)], 112, 8).lines();
        let Line::Same(owner, bits) = &lines[1] else {
            panic!("{lines:?}")
        };
        assert_eq!((*owner, bits.clone()), (Owner::Part(1), 64..832));
        assert_eq!(lines.len(), 3);
    }
}
