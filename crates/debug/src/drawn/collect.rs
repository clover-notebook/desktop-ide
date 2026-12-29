//! Asks the debugger for everything that belongs in the drawing.

use clover_words::t;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::read::{Leads, Thing, read};
use super::{Area, Block, Moment};
use crate::heap::{self, Heap};
use crate::inline::is_being_made;
use crate::session::Session;
use crate::values::Frame;

/// Functions that are shown. Of a program that calls itself very often, these are the
/// last ones.
const MOST_AREAS: usize = 10;
/// Pointers after each other.
const MOST_LEVELS: usize = 14;
const MOST_BLOCKS: usize = 48;
/// Elements of an array.
const MOST_ELEMENTS: u64 = 16;
/// A function gives back its result only after its variables are gone. For so many
/// moments then, something isn't lost although nothing leads to it.
const PATIENCE: u32 = 2;

/// Sets how much of a large variable LLDB prints.
pub async fn prepare(session: &Session) {
    for (name, value) in [
        ("max-children-count", MOST_ELEMENTS),
        ("max-children-depth", 5),
        ("max-string-summary-length", 60),
    ] {
        let command = format!("settings set target.{name} {value}");
        let _ = session.command(&command, None).get().await;
    }
}

#[derive(Clone, Copy)]
enum State {
    Reached,
    /// It may still be the result of a function, for so many moments.
    Missed(u32),
    Lost,
}

/// Follows one program from moment to moment.
#[derive(Default)]
pub struct Watcher {
    heap: Option<Heap>,
    /// The program has no notes about its memory.
    is_blind: bool,
    /// The bytes of one element, for each type.
    sizes: HashMap<String, u64>,
    /// What a pointer led to before.
    known: BTreeMap<u64, (Block, State)>,
    /// Which files there are beside those with functions.
    files: HashMap<PathBuf, bool>,
    /// How many functions there were at the moment before.
    depth: usize,
}

/// What the drawing needs to know about the code.
pub struct Project<'a> {
    /// A line of a source file.
    pub code: &'a dyn Fn(&Path, u32) -> Option<String>,
    /// The cells of a notebook in the order in which they run.
    pub order: &'a [PathBuf],
    /// The name of a file whose variables nobody wrote.
    pub hidden: &'a str,
}

impl Project<'_> {
    /// Whether the program was already where this is declared. Before that, what is
    /// there means nothing.
    fn is_reached(&self, thing: &Thing, file: &Path, line: u32) -> bool {
        let Some((name, at)) = &thing.declared else {
            return true;
        };
        let is_named = |path: &Path| path.file_name().is_some_and(|it| it == name.as_str());
        if name == self.hidden {
            return false;
        }
        if is_named(file) {
            let is_made = |code: String| !is_being_made(&code, &thing.name);
            return *at < line || *at == line && (self.code)(file, line).is_none_or(is_made);
        }
        let declared = self.order.iter().rposition(|step| is_named(step));
        let here = self.order.iter().rposition(|step| step == file);
        declared
            .zip(here)
            .is_none_or(|(declared, here)| declared < here)
    }
}

/// A pointer to follow.
#[derive(Clone)]
struct Link {
    /// The pointer, as LLDB finds it.
    path: String,
    frame: i64,
    address: u64,
    /// What it points to.
    kind: String,
    text: Option<String>,
}

impl Watcher {
    /// `frames` are those of the project, the running one first.
    pub async fn look(
        &mut self,
        session: &Session,
        frames: &[Frame],
        project: &Project<'_>,
    ) -> Moment {
        self.read_heap(session).await;
        let mut moment = Moment {
            left_out: frames.len().saturating_sub(MOST_AREAS),
            ..Moment::default()
        };
        let mut links = Vec::new();
        let mut files = HashSet::new();
        let mut globals = Vec::new();
        for frame in frames.iter().take(MOST_AREAS) {
            let Some((file, line)) = frame.place() else {
                continue;
            };
            if files.insert(file.to_owned()) {
                let answer = ask(session, "--show-globals --no-locals --no-args", frame.id).await;
                for thing in read(&answer) {
                    if !self.is_own(&thing, file, project) {
                        continue;
                    }
                    let is_new = |known: &Thing| known.address != thing.address;
                    if globals.iter().all(is_new) {
                        follow(&thing, "", frame.id, &mut links);
                        globals.push(thing);
                    }
                }
            }
            let mut things = read(&ask(session, "", frame.id).await);
            things.retain(|thing| project.is_reached(thing, file, line));
            if !project.order.is_empty() {
                // A cell that ran again made its variables again.
                let mut seen = HashSet::new();
                things.reverse();
                things.retain(|thing| seen.insert(thing.name.clone()));
                things.reverse();
            }
            let mut names = HashSet::new();
            // Of two with the same name, LLDB can only be asked about the inner one.
            for thing in things.iter().rev() {
                if names.insert(thing.name.clone()) {
                    follow(thing, "", frame.id, &mut links);
                }
            }
            moment.areas.push(Area {
                name: frame.short_name().to_owned(),
                file: file.to_owned(),
                line,
                things,
            });
        }
        if !globals.is_empty() {
            moment.areas.push(Area {
                name: t("Global variables").to_owned(),
                things: globals,
                ..Area::default()
            });
        }
        moment.areas.reverse();
        self.follow_links(session, &mut moment, links).await;
        let has_returned = frames.len() < std::mem::replace(&mut self.depth, frames.len());
        self.find_lost(&mut moment, has_returned);
        self.name_targets(&mut moment);
        moment
    }

    /// Whether a global variable is one of the project. Headers of the system have many.
    fn is_own(&mut self, thing: &Thing, file: &Path, project: &Project<'_>) -> bool {
        let Some((name, _)) = &thing.declared else {
            return false;
        };
        let is_named = |path: &Path| path.file_name().is_some_and(|it| it == name.as_str());
        if name == project.hidden {
            return false;
        }
        if is_named(file) || project.order.iter().any(|cell| is_named(cell)) {
            return true;
        }
        let beside = file.with_file_name(name);
        *self
            .files
            .entry(beside)
            .or_insert_with_key(|path| path.is_file())
    }

    async fn read_heap(&mut self, session: &Session) {
        if self.is_blind {
            return;
        }
        let answer = session.memory(heap::PLACE, heap::FIRST, None).get().await;
        let head = answer.ok().and_then(|answer| heap::head(&answer.result));
        let Some((changes, bytes)) = head else {
            self.is_blind = true;
            return;
        };
        if self.heap.as_ref().is_some_and(|it| it.changes == changes) {
            return;
        }
        let answer = session.memory(heap::PLACE, bytes, None).get().await;
        self.heap = answer.ok().and_then(|answer| heap::read(&answer.result));
    }

    /// One level after the other, so that one question is enough for each.
    async fn follow_links(&mut self, session: &Session, moment: &mut Moment, mut links: Vec<Link>) {
        for level in 1..=MOST_LEVELS {
            let mut shown = HashSet::new();
            moment.each(&mut |thing| {
                shown.extend(thing.address);
            });
            shown.extend(moment.blocks.iter().map(|block| block.address));
            links.retain(|link| {
                let block = self.block_at(link.address);
                let is_gone = block.is_some_and(|block| !block.is_there);
                // Text that the program didn't ask memory for stays in the pointer.
                let is_plain = link.text.is_some() && block.is_none();
                link.address != 0 && !is_gone && !is_plain && shown.insert(link.address)
            });
            if links.is_empty() {
                return;
            }
            let room = MOST_BLOCKS.saturating_sub(moment.blocks.len());
            // The start of an array shows more than a place inside of it.
            links.sort_by_key(|link| {
                let block = self.block_at(link.address);
                block.is_some_and(|block| block.place != link.address)
            });
            if links.len() > room || level == MOST_LEVELS {
                moment.is_cut = true;
                links.truncate(room);
            }
            let mut found = self.elements(session, &links).await;
            let mut next = Vec::new();
            for (index, link) in links.iter().enumerate() {
                let mut things = found.remove(&index).unwrap_or_default();
                let Some(first) = things.first() else {
                    continue;
                };
                let block = self.block_at(link.address).copied();
                let size = self.sizes.get(&link.kind).copied();
                let left = block.map(|it| it.place + it.size - link.address);
                let count = match (left, size) {
                    _ if link.text.is_some() => 1,
                    (Some(left), Some(size)) if size > 0 => (left / size).max(1),
                    _ => 1,
                };
                let kind = first.kind.clone();
                for (at, thing) in things.iter().enumerate() {
                    if link.text.is_none() {
                        let path = format!("{}[{at}]", link.path);
                        follow_parts(thing, &path, link.frame, &mut next);
                    }
                }
                if let [only] = &mut things[..] {
                    only.name.clear();
                }
                moment.blocks.push(Block {
                    address: link.address,
                    kind,
                    size: block.map(|block| block.size),
                    more: count.saturating_sub(things.len() as u64),
                    things,
                    level,
                    is_lost: false,
                });
            }
            links = next;
        }
    }

    /// What each of these pointers leads to, by its number in the list.
    async fn elements(&mut self, session: &Session, links: &[Link]) -> HashMap<usize, Vec<Thing>> {
        let mut found: HashMap<usize, Vec<Thing>> = HashMap::new();
        let mut wanted = Vec::new();
        for (index, link) in links.iter().enumerate() {
            if let Some(text) = &link.text {
                // LLDB printed it with the pointer.
                let whole = Thing {
                    kind: link.kind.clone(),
                    address: Some(link.address),
                    value: text.clone(),
                    ..Thing::default()
                };
                found.insert(index, vec![whole]);
                continue;
            }
            let count = match self.sizes.get(&link.kind) {
                Some(&size) => self.count(link.address, size),
                // The second one tells how large they are.
                None => 1 + u64::from(self.block_at(link.address).is_some()),
            };
            wanted.extend((0..count).map(|at| (index, at)));
        }
        while !wanted.is_empty() {
            let mut later = Vec::new();
            let mut frames: Vec<i64> = wanted
                .iter()
                .map(|&(index, _)| links[index].frame)
                .collect();
            frames.sort_unstable();
            frames.dedup();
            for frame in frames {
                let here = wanted
                    .iter()
                    .filter(|(index, _)| links[*index].frame == frame);
                let names: HashMap<String, (usize, u64)> = here
                    .map(|&(index, at)| (format!("{}[{at}]", links[index].path), (index, at)))
                    .collect();
                let mut order: Vec<_> = names.iter().collect();
                order.sort_by_key(|(_, place)| **place);
                let paths: Vec<_> = order.iter().map(|(path, _)| path.as_str()).collect();
                let answer = ask(session, &format!("-- {}", paths.join(" ")), frame).await;
                for mut thing in read(&answer) {
                    let Some(&(index, at)) = names.get(&thing.name) else {
                        continue;
                    };
                    let link = &links[index];
                    let known = self.sizes.contains_key(&link.kind);
                    if at == 1
                        && !known
                        && let Some(size) =
                            thing.address.and_then(|it| it.checked_sub(link.address))
                    {
                        self.sizes.insert(link.kind.clone(), size);
                        let count = self.count(link.address, size);
                        later.extend((2..count).map(|at| (index, at)));
                        if count < 2 {
                            continue;
                        }
                    }
                    thing.name = format!("[{at}]");
                    found.entry(index).or_default().push(thing);
                }
            }
            wanted = later;
        }
        found
    }

    /// How many elements of this size to show at an address.
    fn count(&self, address: u64, size: u64) -> u64 {
        match self.block_at(address) {
            Some(block) if size > 0 => {
                let left = block.place + block.size - address;
                (left / size).clamp(1, MOST_ELEMENTS)
            }
            _ => 1,
        }
    }

    fn block_at(&self, address: u64) -> Option<&heap::Block> {
        self.heap.as_ref()?.at(address)
    }

    /// Finds memory that something led to before and nothing does now.
    fn find_lost(&mut self, moment: &mut Moment, has_returned: bool) {
        let Some(heap) = &self.heap else { return };
        let mut reached = HashSet::new();
        moment.each(&mut |thing| {
            for address in thing.address.into_iter().chain(thing.pointer()) {
                reached.extend(heap.at(address).map(|block| block.place));
            }
        });
        for block in &moment.blocks {
            let place = heap
                .at(block.address)
                .filter(|it| it.place == block.address);
            if let Some(it) = place {
                self.known.insert(it.place, (block.clone(), State::Reached));
            }
        }
        self.known.retain(|place, (block, _)| {
            let same = heap.at(*place);
            same.is_some_and(|it| it.is_there && it.place == *place && Some(it.size) == block.size)
        });
        // Without everything in view, nobody can tell.
        if moment.is_cut || moment.left_out > 0 {
            return;
        }
        for (place, (block, state)) in &mut self.known {
            *state = match *state {
                _ if reached.contains(place) => State::Reached,
                State::Reached if has_returned => State::Missed(1),
                State::Missed(moments) if moments < PATIENCE => State::Missed(moments + 1),
                _ => State::Lost,
            };
            if matches!(state, State::Lost) {
                moment.blocks.push(Block {
                    is_lost: true,
                    level: 1,
                    ..block.clone()
                });
            }
        }
    }

    /// Says for each pointer what it leads to, now that everything is there.
    fn name_targets(&self, moment: &mut Moment) {
        let mut shown = HashSet::new();
        moment.each(&mut |thing| {
            shown.extend(thing.address);
        });
        shown.extend(moment.blocks.iter().map(|block| block.address));
        let mut lead = |thing: &mut Thing| {
            thing.leads = thing.pointer().map(|address| {
                let block = self.block_at(address);
                if address == 0 {
                    Leads::Nowhere
                } else if block.is_some_and(|block| !block.is_there) {
                    Leads::Freed(address)
                } else if shown.contains(&address) {
                    Leads::To(address)
                } else {
                    Leads::Unknown(address)
                }
            });
        };
        let areas = moment.areas.iter_mut().map(|area| &mut area.things);
        let blocks = moment.blocks.iter_mut().map(|block| &mut block.things);
        for things in areas.chain(blocks) {
            each_mut(things, &mut lead);
        }
    }
}

fn each_mut(things: &mut [Thing], change: &mut dyn FnMut(&mut Thing)) {
    for thing in things {
        change(thing);
        each_mut(&mut thing.parts, change);
    }
}

async fn ask(session: &Session, what: &str, frame: i64) -> String {
    let command =
        format!("frame variable --show-declaration --location --show-types --ptr-depth 0 {what}");
    let answer = session.command(&command, Some(frame)).get().await;
    answer.map(|answer| answer.result).unwrap_or_default()
}

/// Notes the pointers in a variable. `around` is the path of what it is a part of.
fn follow(thing: &Thing, around: &str, frame: i64, links: &mut Vec<Link>) {
    let name = thing.name.as_str();
    let path = if name.is_empty() || name == thing.kind {
        // A part without a name, or the class that this one is based on.
        around.to_owned()
    } else if around.is_empty() || name.starts_with('[') {
        format!("{around}{name}")
    } else {
        format!("{around}.{name}")
    };
    follow_parts(thing, &path, frame, links);
}

/// The same for something whose own path is known.
fn follow_parts(thing: &Thing, path: &str, frame: i64, links: &mut Vec<Link>) {
    for part in &thing.parts {
        follow(part, path, frame, links);
    }
    let Some(address) = thing.pointer() else {
        return;
    };
    let kind = thing.kind.trim_end_matches("const").trim_end();
    let kind = kind.strip_suffix('*').unwrap_or(kind).trim_end();
    let bare = kind.trim_start_matches("const ").trim_end_matches(" const");
    // Text is shown in the pointer, unless the program asked for its memory.
    let text = thing.text().map(str::to_owned);
    if bare == "void" || path.is_empty() || (bare.ends_with("char") && text.is_none()) {
        return;
    }
    links.push(Link {
        path: match thing.is_smart {
            true => format!("{path}.pointer"),
            false => path.to_owned(),
        },
        frame,
        address,
        kind: kind.to_owned(),
        text,
    });
}
