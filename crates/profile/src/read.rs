//! Reads what `sampler.c` wrote and sorts it into functions and lines.

use clover_words::t;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::places::{Frame, Module, Places};
use crate::{Function, Node, Profile};

const HEAD_WORDS: usize = 256 * 1024 / 8;
const TEXT_AT: usize = 64;
const FACTS: usize = 4;

pub struct Record {
    pub worked: Duration,
    pub is_full: bool,
    pub modules: Vec<Module>,
    pub samples: Vec<Sample>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sample {
    pub weight: u64,
    pub address: u64,
    /// Perhaps the first caller is missing, and this is it, and what it called.
    pub maybe: Option<(u64, u64)>,
    /// What the first of the callers called, or 0.
    pub called: u64,
    /// The addresses where they go on, the nearest first.
    pub callers: Vec<u64>,
}

/// `None` if it isn't complete or from another version.
pub fn record(bytes: &[u8]) -> Option<Record> {
    let word = |at: usize| {
        let bytes = bytes.get(at * 8..at * 8 + 8)?;
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    };
    if !bytes.starts_with(b"clover 1") {
        return None;
    }
    let text = bytes.get(TEXT_AT..TEXT_AT + word(4)? as usize)?;
    let modules = String::from_utf8_lossy(text);
    let modules = modules.lines().filter_map(|line| {
        let mut parts = line.splitn(4, ' ');
        let mut number = || u64::from_str_radix(parts.next()?, 16).ok();
        let (start, end, slide) = (number()?, number()?, number()?);
        Some(Module {
            start,
            end,
            slide,
            path: PathBuf::from(parts.next()?),
        })
    });
    let modules = modules.collect();

    let mut samples = Vec::new();
    let end = (word(1)? as usize).min(bytes.len() / 8);
    let mut at = HEAD_WORDS;
    while at < end {
        let first = word(at)?;
        let count = (first & 0xfff) as usize;
        if count < FACTS || at + count >= end {
            // The program ended while this one was being written.
            break;
        }
        let is_complete = first >> 63 == 0;
        if is_complete {
            let value = |index: usize| word(at + 1 + index);
            samples.push(Sample {
                weight: (first >> 32) & 0x7fff_ffff,
                address: value(0)?,
                maybe: Some((value(1)?, value(2)?)).filter(|(address, _)| *address != 0),
                called: value(3)?,
                callers: (FACTS..count).filter_map(value).collect(),
            });
        }
        at += count + 1;
    }
    Some(Record {
        worked: Duration::from_nanos(word(3)?),
        is_full: word(5)? != 0,
        modules,
        samples,
    })
}

/// The callers, with the first one if it was missing, and what that one called, or 0.
fn callers(sample: &Sample, places: &mut Places) -> (Vec<u64>, u64) {
    let mut callers = sample.callers.clone();
    let Some((address, called)) = sample.maybe else {
        return (callers, sample.called);
    };
    let running = places.start_of(sample.address);
    if callers.first() == Some(&address) || (running.is_some() && running == Some(sample.called)) {
        return (callers, sample.called);
    }
    // Both ends have to fit, as far as they are known: it called what was running, and the
    // next one called it.
    let calls_it = running.is_none() || called == 0 || running == Some(called);
    let is_called = callers.is_empty()
        || sample.called == 0
        || places.start_of(address - 1) == Some(sample.called);
    if calls_it && is_called {
        callers.insert(0, address);
        return (callers, called);
    }
    (callers, sample.called)
}

/// From the outermost to the one that was running. Of the functions of others only those
/// stay that the project called, not what is inside them or started the program.
fn stack(sample: &Sample, places: &mut Places, is_own: &dyn Fn(&Path) -> bool) -> Vec<Frame> {
    let is_own = |frame: &Frame| frame.place.as_ref().is_some_and(|(path, _)| is_own(path));
    let mut frames = Vec::new();
    let (callers, called) = callers(sample, places);
    // They go on after the call, which can already be in the next line.
    let addresses = callers.iter().rev().map(|address| address - 1);
    for address in addresses {
        frames.extend(places.frames(address));
    }
    let mut running = places.frames(sample.address);
    if let [frame] = &mut running[..]
        && frame.library.as_ref() == Some(&frame.name)
        && let Some(name) = places.called(called)
    {
        frame.name = name;
    }
    // What is tiny, such as `operator[]`, became a part of the function that uses it.
    if let Some(last) = running.iter().rposition(is_own) {
        running.truncate(last + 1);
    }
    frames.extend(running);
    let mut kept: Vec<Frame> = Vec::new();
    let mut was_own = false;
    let last = frames.last().cloned();
    for mut frame in frames {
        if is_own(&frame) {
            was_own = true;
            kept.push(frame);
        } else if was_own {
            was_own = false;
            let library = || match frame.name.starts_with("std::") {
                true => "C++ library".to_owned(),
                false => "library".to_owned(),
            };
            frame.library = Some(frame.library.take().unwrap_or_else(library));
            frame.place = None;
            kept.push(frame);
        }
    }
    if kept.is_empty() {
        // A thread of a library, or what happens before and after `main`.
        let library = last.and_then(|frame| frame.library);
        kept.push(Frame {
            name: t("outside of the project").to_owned(),
            place: None,
            library: Some(library.unwrap_or_else(|| "library".to_owned())),
        });
    }
    kept
}

/// While it is being put together.
#[derive(Default)]
struct Branch {
    own: u64,
    total: u64,
    children: BTreeMap<usize, Branch>,
}

type Key = (String, Option<PathBuf>, Option<String>);

pub fn profile(record: &Record, is_own: &dyn Fn(&Path) -> bool) -> Option<Profile> {
    if record.samples.is_empty() {
        return None;
    }
    let mut same: HashMap<&Sample, u64> = HashMap::new();
    for sample in &record.samples {
        *same.entry(sample).or_default() += 1;
    }
    let mut places = Places::new(&record.modules);
    let mut numbers: HashMap<Key, usize> = HashMap::new();
    let mut functions: Vec<(Function, BTreeMap<u32, u64>)> = Vec::new();
    let mut lines: BTreeMap<PathBuf, BTreeMap<u32, u64>> = BTreeMap::new();
    let mut root = Branch::default();
    for (sample, count) in same {
        let weight = sample.weight * count;
        let mut branch = &mut root;
        branch.total += weight;
        // A function that calls itself, or a line, only counts once.
        let (mut seen, mut seen_lines) = (HashSet::new(), HashSet::new());
        let mut number = 0;
        for frame in stack(sample, &mut places, is_own) {
            let path = frame.place.as_ref().map(|(path, _)| path.clone());
            let key = (frame.name.clone(), path, frame.library.clone());
            number = *numbers.entry(key).or_insert_with(|| {
                let function = Function {
                    name: frame.name,
                    place: None,
                    library: frame.library,
                    own: 0,
                    total: 0,
                };
                functions.push((function, BTreeMap::new()));
                functions.len() - 1
            });
            let (function, inside) = &mut functions[number];
            if seen.insert(number) {
                function.total += weight;
            }
            if let Some((path, line)) = frame.place {
                *inside.entry(line).or_default() += weight;
                function.place.get_or_insert((path.clone(), line));
                if seen_lines.insert((path.clone(), line)) {
                    *lines.entry(path).or_default().entry(line).or_default() += weight;
                }
            }
            branch = branch.children.entry(number).or_default();
            branch.total += weight;
        }
        branch.own += weight;
        functions[number].0.own += weight;
    }
    for (function, inside) in &mut functions {
        let most = inside
            .iter()
            .max_by_key(|(line, count)| (**count, std::cmp::Reverse(**line)));
        if let (Some((_, line)), Some((most, _))) = (&mut function.place, most) {
            *line = *most;
        }
    }
    let mut order: Vec<usize> = (0..functions.len()).collect();
    order.sort_by_key(|&at| {
        let function = &functions[at].0;
        (
            std::cmp::Reverse((function.own, function.total)),
            function.name.clone(),
        )
    });
    let mut places = vec![0; order.len()];
    for (new, &old) in order.iter().enumerate() {
        places[old] = new;
    }
    Some(Profile {
        worked: record.worked,
        looks: record.samples.len(),
        is_full: record.is_full,
        functions: order.iter().map(|&at| functions[at].0.clone()).collect(),
        root: node(0, root, &places),
        lines,
    })
}

fn node(function: usize, branch: Branch, places: &[usize]) -> Node {
    let children = branch.children.into_iter();
    let mut children: Vec<_> = children
        .map(|(function, branch)| node(places[function], branch, places))
        .collect();
    children.sort_by_key(|child| (std::cmp::Reverse(child.total), child.function));
    Node {
        function,
        own: branch.own,
        total: branch.total,
        children,
    }
}
