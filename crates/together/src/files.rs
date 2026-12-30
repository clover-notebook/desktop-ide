//! The files in a form that several people can change at the same time (Yjs). The app goes
//! on working with its own: each change of them is copied here at once, and changes of
//! others are copied back.
//!
//! ```text
//! files    id -> { name, text | bytes | cells, format, mode, language }
//! cells    id -> { kind, place, text }     sorted by place
//! folders  path -> true
//! about    program, name
//! ```
//!
//! What programs wrote, open files and breakpoints belong to one person and aren't in here.
//! The other side can send anything, so reading checks everything and leaves out what is no
//! valid file. `document.ts` of the web IDE uses the same names.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use clover_cells::file::{Kind, MOST_CELLS, Mode};
use clover_workspace::text::{Encoding, LineEnding};
use yrs::branch::{Branch, BranchPtr};
use yrs::types::{Delta, Event, PathSegment};
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{
    Any, Assoc, ClientID, DeepObservable, Doc, GetString, IndexScope, IndexedSequence, Map,
    MapPrelim, MapRef, Number, OffsetKind, Options, Origin, Out, ReadTxn, StateVector, StickyIndex,
    Text, TextPrelim, TextRef, Transact, TransactionMut, Update, merge_updates_v1,
};

use crate::lock::Wrong;
use crate::messages::Place;
use crate::order::arrange;
use crate::{MOST_BYTES, check, random};

/// A text can have this many letters, as the web IDE counts them.
const LONGEST_TEXT: u32 = 2 * 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Format {
    pub mark: bool,
    pub windows_lines: bool,
    pub windows_1252: bool,
}

impl From<&clover_workspace::text::Format> for Format {
    fn from(format: &clover_workspace::text::Format) -> Self {
        Self {
            mark: format.encoding == Encoding::Utf8Bom,
            windows_lines: format.line_ending == LineEnding::Windows,
            windows_1252: format.encoding == Encoding::Windows1252,
        }
    }
}

impl From<Format> for clover_workspace::text::Format {
    fn from(format: Format) -> Self {
        let mut all = Self::default();
        if format.windows_1252 {
            all.encoding = Encoding::Windows1252;
        } else if format.mark {
            all.encoding = Encoding::Utf8Bom;
        }
        if format.windows_lines {
            all.line_ending = LineEnding::Windows;
        }
        all
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub id: String,
    pub kind: Kind,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Text(String),
    Bytes(Vec<u8>),
    Notebook {
        cells: Vec<Cell>,
        mode: Mode,
        /// Only the first C++ notebooks have it.
        language: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Its path in the folder, with `/`.
    pub name: String,
    pub content: Content,
    pub format: Format,
}

impl File {
    pub fn size(&self) -> usize {
        match &self.content {
            Content::Text(text) => text.len(),
            Content::Bytes(bytes) => bytes.len(),
            Content::Notebook { cells, .. } => cells.iter().map(|cell| cell.source.len()).sum(),
        }
    }

    pub fn cell(&self, id: &str) -> Option<&Cell> {
        match &self.content {
            Content::Notebook { cells, .. } => cells.iter().find(|cell| cell.id == id),
            _ => None,
        }
    }

    /// The text of the file, or of one of its cells.
    pub fn text(&self, cell: Option<&str>) -> Option<&str> {
        match (&self.content, cell) {
            (Content::Text(text), None) => Some(text),
            (Content::Notebook { .. }, Some(id)) => Some(&self.cell(id)?.source),
            _ => None,
        }
    }
}

/// One change of a text. The next one is about the text after this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub new: String,
}

pub fn apply(text: &mut String, edits: &[Edit]) {
    for edit in edits {
        text.replace_range(edit.range.clone(), &edit.new);
    }
}

/// A file that someone else changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub id: String,
    pub before: Option<File>,
    pub after: Option<File>,
    /// How each text became the new one: of the file itself, or of a cell with this id.
    pub edits: HashMap<Option<String>, Vec<Edit>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Received {
    pub files: Vec<Changed>,
    /// Whether the folders or the chosen program may be others.
    pub others: bool,
}

type Pieces = Vec<(usize, Piece)>;
#[derive(Debug)]
enum Piece {
    Insert(String),
    Delete(usize),
}

/// What happened in the document since someone looked.
#[derive(Default)]
struct Noted {
    files: BTreeSet<String>,
    /// By the ids of a file and a cell. Positions count as JavaScript does.
    texts: HashMap<(String, Option<String>), Vec<Pieces>>,
    others: bool,
    /// Changes for the other computers, with the guest who made each.
    updates: Vec<(Option<u32>, Vec<u8>)>,
}

pub struct Files {
    doc: Doc,
    files: MapRef,
    folders: MapRef,
    about: MapRef,
    noted: Rc<RefCell<Noted>>,
    /// The files as the app has them.
    known: BTreeMap<String, File>,
}

const FROM_OUTSIDE: &str = "outside";

fn origin(guest: Option<u32>) -> Origin {
    match guest {
        Some(id) => Origin::from(id),
        None => Origin::from(FROM_OUTSIDE),
    }
}

impl Default for Files {
    fn default() -> Self {
        let options = Options {
            // JavaScript can't count higher in some versions of the library.
            client_id: ClientID::new(u32::from_be_bytes(random()).into()),
            offset_kind: OffsetKind::Utf16,
            ..Options::default()
        };
        let doc = Doc::with_options(options);
        let files = doc.get_or_insert_map("files");
        let folders = doc.get_or_insert_map("folders");
        let about = doc.get_or_insert_map("about");
        let noted = Rc::<RefCell<Noted>>::default();
        let to = noted.clone();
        files.observe_deep("noted", move |change, events| {
            if change.origin().is_none() {
                return;
            }
            let mut noted = to.borrow_mut();
            for event in events.iter() {
                noted.add(change, event);
            }
        });
        for map in [&folders, &about] {
            let to = noted.clone();
            map.observe_deep("noted", move |change, _| {
                to.borrow_mut().others |= change.origin().is_some();
            });
        }
        let to = noted.clone();
        doc.observe_update_v1("noted", move |change, event| {
            let from = change.origin().and_then(|origin| {
                let bytes = origin.as_ref().try_into().ok()?;
                Some(u32::from_be_bytes(bytes))
            });
            to.borrow_mut().updates.push((from, event.update.clone()));
        })
        .expect("nothing else uses it yet");
        Self {
            doc,
            files,
            folders,
            about,
            noted,
            known: BTreeMap::new(),
        }
    }
}

impl Noted {
    fn add(&mut self, change: &TransactionMut, event: &Event) {
        let path: Vec<String> = event
            .path()
            .iter()
            .map(|part| match part {
                PathSegment::Key(key) => key.to_string(),
                PathSegment::Index(at) => at.to_string(),
            })
            .collect();
        let Some(file) = path.first() else {
            if let Event::Map(map) = event {
                self.files
                    .extend(map.keys(change).keys().map(ToString::to_string));
            }
            return;
        };
        self.files.insert(file.clone());
        let Event::Text(text) = event else { return };
        let mut at = 0;
        let mut pieces = Vec::new();
        for part in text.delta(change) {
            match part {
                Delta::Retain(count, _) => at += *count as usize,
                Delta::Deleted(count) => pieces.push((at, Piece::Delete(*count as usize))),
                Delta::Inserted(Out::Any(Any::String(new)), _) => {
                    pieces.push((at, Piece::Insert(new.to_string())));
                    at += new.encode_utf16().count();
                }
                Delta::Inserted(..) => return,
            }
        }
        let key = (file.clone(), path.get(2).cloned());
        self.texts.entry(key).or_default().push(pieces);
    }
}

/// Finds places that count as JavaScript does, one after the other from the start.
struct Finder<'a> {
    text: &'a str,
    byte: usize,
    unit: usize,
}

impl Finder<'_> {
    fn new(text: &str) -> Finder<'_> {
        Finder {
            text,
            byte: 0,
            unit: 0,
        }
    }

    fn find(&mut self, unit: usize) -> Option<usize> {
        let rest = self.text.get(self.byte..)?;
        for letter in rest.chars() {
            if self.unit >= unit {
                break;
            }
            self.unit += letter.len_utf16();
            self.byte += letter.len_utf8();
        }
        (self.unit == unit).then_some(self.byte)
    }
}

/// `None` when a place is in the middle of a letter.
fn edits_of(text: &str, pieces: &Pieces) -> Option<(Vec<Edit>, String)> {
    let mut new = text.to_owned();
    let mut edits = Vec::new();
    for (at, piece) in pieces {
        let mut finder = Finder::new(&new);
        let start = finder.find(*at)?;
        let edit = match piece {
            Piece::Insert(added) => Edit {
                range: start..start,
                new: added.clone(),
            },
            Piece::Delete(count) => Edit {
                range: start..finder.find(at + count)?,
                new: String::new(),
            },
        };
        apply(&mut new, std::slice::from_ref(&edit));
        edits.push(edit);
    }
    Some((edits, new))
}

/// One edit without the start and end that both texts share.
fn difference(before: &str, after: &str, offset: usize) -> Edit {
    let letters = before.char_indices().zip(after.chars());
    let start = letters
        .take_while(|((_, a), b)| a == b)
        .last()
        .map_or(0, |((at, a), _)| at + a.len_utf8());
    let same = before[start..]
        .chars()
        .rev()
        .zip(after[start..].chars().rev());
    let end: usize = same
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    Edit {
        range: offset + start..offset + before.len() - end,
        new: after[start..after.len() - end].to_owned(),
    }
}

/// How one text becomes the other. When lines were added or removed, one edit covers
/// everything between the first and the last difference.
pub fn differences(before: &str, after: &str) -> Vec<Edit> {
    if before == after {
        return Vec::new();
    }
    if before.split('\n').count() != after.split('\n').count() {
        return vec![difference(before, after, 0)];
    }
    let mut start = 0;
    let mut edits = Vec::new();
    for (old, new) in before.split('\n').zip(after.split('\n')) {
        if old != new {
            edits.push(difference(old, new, start));
        }
        start += new.len() + 1;
    }
    edits
}

// The web IDE keeps things by these ids, and they are names of its own there.
const NOT_IDS: [&str; 12] = [
    "constructor",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
    "toString",
    "valueOf",
    "__proto__",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
];

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.encode_utf16().count() <= 100 && !NOT_IDS.contains(&id)
}

/// An id that nobody else gives to a file or a cell.
pub fn new_id() -> String {
    crate::to_base64(&random::<12>())
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Code => "code",
        Kind::Declarations => "declarations",
        Kind::Markdown => "markdown",
    }
}

fn write_text(change: &mut TransactionMut, owner: &MapRef, before: Option<&str>, after: &str) {
    if let (Some(before), Some(Out::YText(text))) = (before, owner.get(change, "text")) {
        let start = |edit: &Edit, now: &str| now[..edit.range.start].encode_utf16().count() as u32;
        let mut now = before.to_owned();
        for edit in differences(before, after) {
            let at = start(&edit, &now);
            let gone = now[edit.range.clone()].encode_utf16().count() as u32;
            if gone > 0 {
                text.remove_range(change, at, gone);
            }
            if !edit.new.is_empty() {
                text.insert(change, at, &edit.new);
            }
            apply(&mut now, std::slice::from_ref(&edit));
        }
        return;
    }
    owner.insert(change, "text", TextPrelim::new(after));
}

fn put(change: &mut TransactionMut, map: &MapRef, key: &str, value: Option<Any>) {
    match value {
        Some(value) => drop(map.insert(change, key, value)),
        None => drop(map.remove(change, key)),
    }
}

fn map_in(change: &mut TransactionMut, owner: &MapRef, key: &str) -> (MapRef, bool) {
    match owner.get(change, key) {
        Some(Out::YMap(map)) => (map, false),
        _ => (owner.insert(change, key, MapPrelim::default()), true),
    }
}

fn string<T: ReadTxn>(now: &T, map: &MapRef, key: &str) -> Option<String> {
    match map.get(now, key)? {
        Out::Any(Any::String(text)) => Some(text.to_string()),
        _ => None,
    }
}

fn place_of<T: ReadTxn>(now: &T, cell: &MapRef) -> Option<f64> {
    match cell.get(now, "place")? {
        Out::Any(Any::Number(Number::Int(number))) => Some(number as f64),
        Out::Any(Any::Number(Number::Float(number))) => Some(number).filter(|it| it.is_finite()),
        _ => None,
    }
}

/// `None` for what is no plain text of a normal size.
fn read_text<T: ReadTxn>(now: &T, owner: &MapRef) -> Option<String> {
    let Some(Out::YText(text)) = owner.get(now, "text") else {
        return None;
    };
    let length = text.len(now);
    if length > LONGEST_TEXT {
        return None;
    }
    let source = text.get_string(now);
    // Something else than letters, or another line ending, would shift positions.
    let is_plain = source.encode_utf16().count() == length as usize && !source.contains('\r');
    is_plain.then_some(source)
}

fn read_format(value: Option<Out>) -> Format {
    let Some(Out::Any(Any::Map(map))) = value else {
        return Format::default();
    };
    let says =
        |key: &str, text: &str| matches!(map.get(key), Some(Any::String(it)) if **it == *text);
    Format {
        mark: matches!(map.get("bom"), Some(Any::Bool(true))),
        windows_lines: says("eol", "\r\n"),
        windows_1252: says("encoding", "windows-1252"),
    }
}

fn write_format(format: Format) -> Option<Any> {
    let mut map = HashMap::new();
    if format.mark {
        map.insert("bom".to_owned(), Any::from(true));
    }
    if format.windows_lines {
        map.insert("eol".to_owned(), Any::from("\r\n"));
    }
    if format.windows_1252 {
        map.insert("encoding".to_owned(), Any::from("windows-1252"));
    }
    (!map.is_empty()).then(|| Any::from(map))
}

impl Files {
    /// The files as the app has them.
    pub fn known(&self) -> &BTreeMap<String, File> {
        &self.known
    }

    /// Copies what this person did to a file, or a new one.
    pub fn put(&mut self, id: &str, file: File) {
        let before = self.known.get(id);
        if before == Some(&file) {
            return;
        }
        let mut change = self.doc.transact_mut();
        let (map, is_new) = map_in(&mut change, &self.files, id);
        let before = before.filter(|_| !is_new);
        if before.is_none_or(|it| it.name != file.name) {
            map.insert(&mut change, "name", file.name.as_str());
        }
        if before.is_none_or(|it| it.format != file.format) {
            put(&mut change, &map, "format", write_format(file.format));
        }
        let old = before.map(|it| &it.content);
        let kept: &[&str] = match &file.content {
            Content::Text(text) => {
                let before = match old {
                    Some(Content::Text(before)) => Some(before.as_str()),
                    _ => None,
                };
                if before != Some(text) {
                    write_text(&mut change, &map, before, text);
                }
                &["text"]
            }
            Content::Bytes(bytes) => {
                if !matches!(old, Some(Content::Bytes(before)) if before == bytes) {
                    map.insert(&mut change, "bytes", Any::from(bytes.clone()));
                }
                &["bytes"]
            }
            Content::Notebook {
                cells,
                mode,
                language,
            } => {
                let mode = match mode {
                    Mode::Free => "free",
                    Mode::TopToBottom => "top-to-bottom",
                };
                if string(&change, &map, "mode").as_deref() != Some(mode) {
                    map.insert(&mut change, "mode", mode);
                }
                if string(&change, &map, "language") != *language {
                    let language = language.as_deref().map(Any::from);
                    put(&mut change, &map, "language", language);
                }
                let old = match old {
                    Some(Content::Notebook { cells, .. }) => cells.as_slice(),
                    _ => &[],
                };
                put_cells(&mut change, &map, old, cells);
                &["cells", "mode", "language"]
            }
        };
        for key in ["text", "bytes", "cells", "mode", "language"] {
            if !kept.contains(&key) && map.contains_key(&change, key) {
                map.remove(&mut change, key);
            }
        }
        drop(change);
        self.known.insert(id.to_owned(), file);
    }

    pub fn remove(&mut self, id: &str) {
        if self.known.remove(id).is_some() {
            self.files.remove(&mut self.doc.transact_mut(), id);
        }
    }

    pub fn folders(&self) -> BTreeSet<String> {
        let now = self.doc.transact();
        self.folders.keys(&now).map(str::to_owned).collect()
    }

    pub fn set_folders(&mut self, wanted: &BTreeSet<String>) {
        let before = self.folders();
        if before == *wanted {
            return;
        }
        let mut change = self.doc.transact_mut();
        for path in before.difference(wanted) {
            self.folders.remove(&mut change, path);
        }
        for path in wanted.difference(&before) {
            self.folders.insert(&mut change, path.as_str(), true);
        }
    }

    /// What the host calls the folder. Everyone else keeps a name of their own.
    pub fn name(&self) -> String {
        let name = string(&self.doc.transact(), &self.about, "name");
        name.unwrap_or_default().trim().to_owned()
    }

    pub fn set_name(&mut self, name: &str) {
        self.about
            .insert(&mut self.doc.transact_mut(), "name", name);
    }

    /// Takes a change of someone else. After a failure, these files can't be used anymore.
    pub fn accept(&mut self, bytes: &[u8], guest: Option<u32>) -> Result<(), Wrong> {
        check::is_expected(bytes)?;
        // The library isn't made for people who send mistakes on purpose.
        catch_unwind(AssertUnwindSafe(|| {
            let update = Update::decode_v1(bytes).map_err(|_| Wrong)?;
            let mut change = self.doc.transact_mut_with(origin(guest));
            change.apply_update(update).map_err(|_| Wrong)
        }))
        .unwrap_or(Err(Wrong))
    }

    /// Everything, or what someone who has this lacks.
    pub fn all(&self) -> Vec<u8> {
        self.doc
            .transact()
            .encode_state_as_update_v1(&StateVector::default())
    }

    pub fn missing(&self, have: &[u8]) -> Result<Vec<u8>, Wrong> {
        catch_unwind(AssertUnwindSafe(|| {
            let have = StateVector::decode_v1(have).map_err(|_| Wrong)?;
            Ok(self.doc.transact().encode_state_as_update_v1(&have))
        }))
        .unwrap_or(Err(Wrong))
    }

    pub fn have(&self) -> Vec<u8> {
        self.doc.transact().state_vector().encode_v1()
    }

    /// The changes since the last time, with the guest who made each.
    pub fn take_updates(&self) -> Vec<(Option<u32>, Vec<u8>)> {
        std::mem::take(&mut self.noted.borrow_mut().updates)
    }

    /// What others changed since the last time. The app has to take all of it before it
    /// puts something in here again.
    pub fn receive(&mut self) -> Received {
        let (files, texts, others) = {
            let mut noted = self.noted.borrow_mut();
            (
                std::mem::take(&mut noted.files),
                std::mem::take(&mut noted.texts),
                std::mem::take(&mut noted.others),
            )
        };
        let mut texts = texts;
        let mut received = Received {
            files: Vec::new(),
            others,
        };
        for id in files {
            let before = self.known.remove(&id);
            let after = self.read(&id);
            if let Some(after) = &after {
                self.known.insert(id.clone(), after.clone());
            }
            if before == after {
                continue;
            }
            let mut edits = HashMap::new();
            if let (Some(before), Some(after)) = (&before, &after) {
                let cells: Vec<Option<String>> = match &after.content {
                    Content::Text(_) => vec![None],
                    Content::Bytes(_) => Vec::new(),
                    Content::Notebook { cells, .. } => {
                        cells.iter().map(|cell| Some(cell.id.clone())).collect()
                    }
                };
                for cell in cells {
                    let text = |file: &'_ File| file.text(cell.as_deref()).map(str::to_owned);
                    let (Some(old), Some(new)) = (text(before), text(after)) else {
                        continue;
                    };
                    if old != new {
                        let pieces = texts.remove(&(id.clone(), cell.clone()));
                        let edited = follow(&old, &new, pieces.unwrap_or_default());
                        edits.insert(cell, edited);
                    }
                }
            }
            received.files.push(Changed {
                id,
                before,
                after,
                edits,
            });
        }
        received
    }

    /// Goes on with other files. The next `receive` tells how they differ from these.
    pub(crate) fn become_these(&mut self, mut other: Self) {
        let ids: Vec<String> = {
            let now = other.doc.transact();
            other.files.keys(&now).map(str::to_owned).collect()
        };
        other.known = std::mem::take(&mut self.known);
        {
            let mut noted = other.noted.borrow_mut();
            noted.files.extend(ids);
            noted.files.extend(other.known.keys().cloned());
            noted.texts.clear();
            noted.others = true;
        }
        *self = other;
    }

    fn read(&self, id: &str) -> Option<File> {
        let now = self.doc.transact();
        let Some(Out::YMap(map)) = self.files.get(&now, id).filter(|_| is_id(id)) else {
            return None;
        };
        let content = if let Some(Out::YMap(cells)) = map.get(&now, "cells") {
            let is_first = string(&now, &map, "mode").as_deref() == Some("top-to-bottom");
            Content::Notebook {
                cells: read_cells(&now, id, &cells),
                mode: if is_first {
                    Mode::TopToBottom
                } else {
                    Mode::Free
                },
                language: string(&now, &map, "language").filter(|it| it == "c" || it == "c++"),
            }
        } else if let Some(Out::Any(Any::Buffer(bytes))) = map.get(&now, "bytes") {
            if bytes.len() > MOST_BYTES {
                return None;
            }
            Content::Bytes(bytes.to_vec())
        } else {
            Content::Text(read_text(&now, &map)?)
        };
        Some(File {
            name: string(&now, &map, "name").filter(|name| crate::folder::is_path(name))?,
            content,
            format: read_format(map.get(&now, "format")),
        })
    }

    fn text(&self, now: &impl ReadTxn, place: &Place) -> Option<TextRef> {
        let Some(Out::YMap(mut owner)) = self.files.get(now, &place.file) else {
            return None;
        };
        if let Some(cell) = &place.cell {
            let Some(Out::YMap(cells)) = owner.get(now, "cells") else {
                return None;
            };
            let Some(Out::YMap(cell)) = cells.get(now, cell) else {
                return None;
            };
            owner = cell;
        }
        match owner.get(now, "text") {
            Some(Out::YText(text)) => Some(text),
            _ => None,
        }
    }

    /// Describes a selection so that it stays right while others write.
    pub fn place(&self, file: &str, cell: Option<&str>, anchor: usize, head: usize) -> Place {
        let mut place = Place {
            file: file.to_owned(),
            cell: cell.map(str::to_owned),
            ..Place::default()
        };
        let source = self.known.get(file).and_then(|file| file.text(cell));
        let now = self.doc.transact();
        let (Some(source), Some(text)) = (source, self.text(&now, &place)) else {
            return place;
        };
        let position = |at: usize| {
            let unit = source.get(..at)?.encode_utf16().count() as u32;
            let index = text
                .sticky_index(&now, unit, Assoc::After)
                .unwrap_or_else(|| StickyIndex::from_type(&now, &text, Assoc::After));
            serde_json::to_value(index).ok()
        };
        (place.anchor, place.head) = (position(anchor), position(head));
        place
    }

    /// Where that is now, if it is anywhere: the other end of the selection and the cursor.
    pub fn find(&self, place: &Place) -> Option<(usize, usize)> {
        let known = self.known.get(&place.file)?;
        let source = known.text(place.cell.as_deref())?;
        let now = self.doc.transact();
        let text = self.text(&now, place)?;
        let own =
            IndexScope::from_branch(BranchPtr::from(<TextRef as AsRef<Branch>>::as_ref(&text)));
        let index = |position: &Option<serde_json::Value>| {
            let index: StickyIndex = serde_json::from_value(position.clone()?).ok()?;
            let offset = index.get_offset(&now)?;
            if IndexScope::from_branch(offset.branch) != own {
                return None;
            }
            let mut finder = Finder::new(source);
            Some(finder.find(offset.index as usize).unwrap_or(finder.byte))
        };
        let head = index(&place.head)?;
        Some((index(&place.anchor).unwrap_or(head), head))
    }
}

/// The exact changes of the others, if they lead from the old text to the new one.
fn follow(old: &str, new: &str, changes: Vec<Pieces>) -> Vec<Edit> {
    let mut now = old.to_owned();
    let mut edits = Vec::new();
    for pieces in &changes {
        let Some((more, next)) = edits_of(&now, pieces) else {
            return differences(old, new);
        };
        edits.extend(more);
        now = next;
    }
    if now == new {
        edits
    } else {
        differences(old, new)
    }
}

fn put_cells(change: &mut TransactionMut, file: &MapRef, before: &[Cell], after: &[Cell]) {
    let (cells, is_new) = map_in(change, file, "cells");
    let known = |id: &str| before.iter().find(|cell| cell.id == id && !is_new);
    for cell in after {
        let (map, is_new) = map_in(change, &cells, &cell.id);
        let known = known(&cell.id).filter(|_| !is_new);
        if known.is_none_or(|it| it.kind != cell.kind) {
            map.insert(change, "kind", kind_name(cell.kind));
        }
        if known.is_none_or(|it| it.source != cell.source) {
            write_text(
                change,
                &map,
                known.map(|it| it.source.as_str()),
                &cell.source,
            );
        }
    }
    for cell in before {
        if after.iter().all(|it| it.id != cell.id) {
            cells.remove(change, &cell.id);
        }
    }
    let maps: Vec<MapRef> = after
        .iter()
        .filter_map(|cell| match cells.get(change, &cell.id) {
            Some(Out::YMap(map)) => Some(map),
            _ => None,
        })
        .collect();
    let places: Vec<_> = maps.iter().map(|map| place_of(change, map)).collect();
    for (at, place) in arrange(&places) {
        maps[at].insert(change, "place", place);
    }
}

fn read_cells(now: &impl ReadTxn, file: &str, cells: &MapRef) -> Vec<Cell> {
    let mut all: Vec<(f64, Cell)> = cells
        .iter(now)
        .filter_map(|(id, cell)| {
            let (Out::YMap(map), true) = (cell, is_id(id)) else {
                return None;
            };
            let kind = match string(now, &map, "kind")?.as_str() {
                "code" => Kind::Code,
                "declarations" => Kind::Declarations,
                "markdown" => Kind::Markdown,
                _ => return None,
            };
            let cell = Cell {
                id: id.to_owned(),
                kind,
                source: read_text(now, &map)?,
            };
            Some((place_of(now, &map).unwrap_or(0.), cell))
        })
        .collect();
    // JavaScript compares texts by their UTF-16, which only differs for rare letters.
    all.sort_by(|(a, one), (b, other)| {
        let ids = || one.id.encode_utf16().cmp(other.id.encode_utf16());
        a.partial_cmp(b)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(ids)
    });
    all.truncate(MOST_CELLS);
    if all.is_empty() {
        // A notebook always has a cell. The same one for everybody, if two people deleted
        // the last ones.
        return vec![Cell {
            id: format!("{file}-first"),
            kind: Kind::Code,
            source: String::new(),
        }];
    }
    all.into_iter().map(|(_, cell)| cell).collect()
}

/// One change for all of them.
pub(crate) fn merge(mut updates: Vec<Vec<u8>>) -> Vec<u8> {
    match updates.len() {
        1 => updates.remove(0),
        _ => merge_updates_v1(&updates).expect("they are our own"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(name: &str, source: &str) -> File {
        File {
            name: name.into(),
            content: Content::Text(source.into()),
            format: Format::default(),
        }
    }

    fn notebook(cells: &[&str]) -> File {
        let cell = |id: &&str| Cell {
            id: (*id).into(),
            kind: Kind::Code,
            source: (*id).into(),
        };
        File {
            name: "n.ccnb".into(),
            content: Content::Notebook {
                cells: cells.iter().map(cell).collect(),
                mode: Mode::Free,
                language: None,
            },
            format: Format::default(),
        }
    }

    /// Several people who pass on their changes only when asked to.
    struct Group(Vec<Files>);

    impl Group {
        fn new(count: usize, start: &[(&str, File)]) -> Self {
            let mut first = Files::default();
            for (id, file) in start {
                first.put(id, file.clone());
            }
            let mut all = vec![first];
            for _ in 1..count {
                let mut files = Files::default();
                files.accept(&all[0].all(), None).unwrap();
                files.receive();
                all.push(files);
            }
            Self(all)
        }

        fn exchange(&mut self) -> Vec<Received> {
            let all: Vec<_> = self.0.iter().map(Files::all).collect();
            let received = self.0.iter_mut().map(|person| {
                for update in &all {
                    person.accept(update, None).unwrap();
                }
                person.receive()
            });
            let received = received.collect();
            for person in &self.0 {
                assert_eq!(person.known(), self.0[0].known());
            }
            received
        }

        fn text(&self) -> &str {
            self.0[0].known()["a"].text(None).unwrap()
        }
    }

    #[test]
    fn everyone_can_write_in_the_same_line() {
        let mut group = Group::new(3, &[("a", text("a.c", "int 🍀é x;\nend\n"))]);
        group.0[0].put("a", text("a.c", "int 🍀é x1;\nend\n"));
        group.0[1].put("a", text("a.c", "long 🍀é x;\nend\n"));
        group.0[2].put("a", text("a.c", "int 🍀é x;\nmore 🍀\nend\n"));
        let received = group.exchange();
        assert_eq!(group.text(), "long 🍀é x1;\nmore 🍀\nend\n");
        for (received, before) in received.iter().zip([
            "int 🍀é x1;\nend\n",
            "long 🍀é x;\nend\n",
            "int 🍀é x;\nmore 🍀\nend\n",
        ]) {
            let mut now = before.to_owned();
            apply(&mut now, &received.files[0].edits[&None]);
            assert_eq!(now, group.text());
        }
    }

    #[test]
    fn a_place_follows_its_letters() {
        let mut group = Group::new(
            2,
            &[("a", text("a.c", "🍀 one two")), ("b", text("b.c", ""))],
        );
        let at = "🍀 one ".len();
        let place = group.0[0].place("a", None, at, at + 3);
        let end = group.0[0].place("b", None, 0, 0);
        assert_eq!(group.0[1].find(&place), Some((at, at + 3)));
        assert_eq!(group.0[1].find(&end), Some((0, 0)));
        group.0[1].put("a", text("a.c", "é🍀 one two"));
        group.exchange();
        assert_eq!(group.0[0].find(&place), Some((at + 2, at + 5)));
        // A place in another file, or nonsense.
        let mut wrong = place.clone();
        wrong.file = "b".into();
        assert_eq!(group.0[0].find(&wrong), None);
        wrong.head = Some(serde_json::json!({"item": 3}));
        assert_eq!(group.0[0].find(&wrong), None);
    }

    #[test]
    fn cells_can_be_moved_and_added_at_the_same_time() {
        let mut group = Group::new(2, &[("n", notebook(&["a", "b", "c"]))]);
        group.0[0].put("n", notebook(&["c", "a", "b"]));
        group.0[1].put("n", notebook(&["a", "x", "b", "c"]));
        group.exchange();
        let ids = |group: &Group| match &group.0[0].known()["n"].content {
            Content::Notebook { cells, .. } => {
                cells.iter().map(|cell| cell.id.clone()).collect::<String>()
            }
            _ => unreachable!(),
        };
        assert_eq!(ids(&group), "caxb");
        // Each keeps another one.
        group.0[0].put("n", notebook(&["a"]));
        group.0[1].put("n", notebook(&["b"]));
        group.exchange();
        assert_eq!(ids(&group), "n-first");
        group.0[1].put("n", notebook(&["n-first", "z"]));
        group.exchange();
        assert_eq!(ids(&group), "n-firstz");
    }

    #[test]
    fn files_come_go_and_change_their_kind() {
        let mut group = Group::new(2, &[("a", text("a.c", "x"))]);
        group.0[1].put("b", text("b.c", "y"));
        group.0[1].set_folders(&BTreeSet::from(["src".into()]));
        let received = group.exchange();
        assert!(received[0].others);
        assert_eq!(received[0].files[0].before, None);
        assert_eq!(group.0[0].folders(), BTreeSet::from(["src".into()]));
        let mut bytes = text("b.bin", "");
        bytes.content = Content::Bytes(vec![1, 0]);
        group.0[0].put("b", bytes.clone());
        group.0[0].remove("a");
        group.exchange();
        assert_eq!(group.0[1].known(), &BTreeMap::from([("b".into(), bytes)]));
        // One of these could write anywhere on the computer.
        group.0[1].put("c", text("../c.c", "y"));
        let all = group.0[1].all();
        group.0[0].accept(&all, None).unwrap();
        assert_eq!(group.0[0].receive().files, []);
    }

    #[test]
    fn a_damaged_change_is_refused() {
        let mut files = Files::default();
        files.put("a", text("a.c", "some text"));
        let all = files.all();
        for at in 0..all.len() {
            for bit in [1, 0x10, 0x80] {
                let mut damaged = all.clone();
                damaged[at] ^= bit;
                let _ = Files::default().accept(&damaged, Some(1));
                let _ = Files::default().missing(&damaged);
            }
            assert!(Files::default().accept(&all[..at], None).is_err());
        }
    }

    #[test]
    fn everyone_ends_up_with_the_same_after_many_changes() {
        let mut chance = 7_u32;
        let mut next = move |below: usize| {
            chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (chance >> 8) as usize % below.max(1)
        };
        let mut group = Group::new(3, &[("a", text("a.c", "one\ntwo 🍀\nthree\n"))]);
        for _ in 0..300 {
            for _ in 0..next(4) {
                let person = &mut group.0[next(3)];
                let mut letters: Vec<char> =
                    person.known()["a"].text(None).unwrap().chars().collect();
                let at = next(letters.len());
                let end = (at + next(3)).min(letters.len());
                let new = ["", "a", "🍀", "\n", "é\nb"][next(5)];
                letters.splice(at..end, new.chars());
                let new: String = letters.into_iter().collect();
                person.put("a", text("a.c", &new));
            }
            group.exchange();
        }
    }
}
