//! Reads what `memory.c` wrote: who asked for memory, how much of it there was at the
//! same time, and what nobody gave back.

use std::path::Path;
use std::time::Duration;

use clover_toolchain::wsl::Wsl;

use crate::Profile;
use crate::places::Places;
use crate::read::{self, FACTS, HEAD_WORDS, Sample, word};

/// The order of all numbers is the one in `memory.c`.
const CURVE: usize = 1024;
const WAYS: usize = 128 * 1024;
const CURVE_AT: usize = HEAD_WORDS + 16;
const ENTRIES_AT: usize = CURVE_AT + CURVE + WAYS;
/// What an entry has in front of its way through the program.
const ENTRY: usize = 8;

/// One question about the memory, with its answer for each function.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub bytes: u64,
    pub blocks: u64,
    /// Its numbers are bytes. `None` if there are none.
    pub profile: Option<Profile>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// When the program used the most. How many blocks that were isn't known.
    pub peak: Sum,
    /// What it still had at the end, or when it was stopped, without what the C library keeps
    /// for itself.
    pub left: Sum,
    /// Everything that it ever asked for.
    pub all: Sum,
    /// How often it asked. Here the numbers of the profile are blocks.
    pub often: Option<Profile>,
    /// How much it had, in parts of the same length. The last is when memory last changed.
    pub curve: Vec<u64>,
    /// How long the curve is.
    pub lasted: Duration,
    /// It took so many different ways that some are missing.
    pub is_full: bool,
}

/// `None` if the program never asked for memory, or the file isn't complete.
pub fn read(bytes: &[u8], wsl: Option<&Wsl>, is_own: &dyn Fn(&Path) -> bool) -> Option<Memory> {
    let modules = read::modules(bytes)?;
    let mut places = Places::new(&modules, wsl);
    let word = |at| word(bytes, at);
    let fact = |at| word(HEAD_WORDS + at);
    let (most, all, blocks, peaks) = (fact(1)?, fact(3)?, fact(4)?, fact(5)?);
    let (step, last) = (fact(6)?, (fact(7)? as usize).min(CURVE - 1));

    let (mut at_peak, mut held, mut given) = (Vec::new(), Vec::new(), Vec::new());
    let mut often = Vec::new();
    let end = (word(1)? as usize).min(bytes.len() / 8);
    let mut at = ENTRIES_AT;
    while at + ENTRY <= end {
        let count = word(at + 7)? as usize;
        if count < FACTS || at + ENTRY + count > end {
            break;
        }
        let values: Option<Vec<u64>> = (at + ENTRY..at + ENTRY + count).map(word).collect();
        let values = values?;
        let keep = |list: &mut Vec<Sample>, weight: u64| {
            if weight > 0 {
                list.push(read::sample(weight, &values));
            }
        };
        let is_known = word(at + 6)? == peaks;
        keep(&mut at_peak, word(at + if is_known { 5 } else { 1 })?);
        keep(&mut given, word(at + 3)?);
        keep(&mut often, word(at + 4)?);
        let blocks = word(at + 2)?;
        if blocks > 0 {
            held.push((read::sample(word(at + 1)?, &values), blocks));
        }
        at += ENTRY + count;
    }
    if often.is_empty() {
        return None;
    }
    held.retain(|(sample, _)| read::is_of_project(sample, &mut places, is_own));
    let left = held.iter().map(|(sample, _)| sample.weight).sum();
    let left_blocks = held.iter().map(|(_, blocks)| blocks).sum();
    let held: Vec<Sample> = held.into_iter().map(|(sample, _)| sample).collect();
    let mut sorted = |samples: &[Sample]| read::sorted(samples, &mut places, is_own);
    let curve: Option<Vec<u64>> = (CURVE_AT..=CURVE_AT + last).map(word).collect();
    Some(Memory {
        peak: Sum {
            bytes: most,
            blocks: 0,
            profile: sorted(&at_peak),
        },
        left: Sum {
            bytes: left,
            blocks: left_blocks,
            profile: sorted(&held),
        },
        all: Sum {
            bytes: all,
            blocks,
            profile: sorted(&given),
        },
        often: sorted(&often),
        curve: curve?,
        lasted: Duration::from_nanos(step.saturating_mul(last as u64 + 1)),
        is_full: word(5)? != 0,
    })
}
