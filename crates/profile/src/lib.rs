//! Finds out where a program spends its time. `sampler.c` is linked into the program
//! (`Options::profiler`) and looks again and again at which functions are running, so the
//! program runs as fast as always. This finds their names and lines afterwards.
//!
//! The same for memory: `memory.c` (`Options::memory`) notes who asks for it. There, what
//! counts in a `Profile` are bytes instead of looks.
//!
//! `glow.c` (`Options::glow`) is about this moment: which lines run now.

pub mod glow;
mod memory;
pub mod names;
mod places;
mod profiler;
mod read;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

pub use memory::{Memory, Sum};
pub use profiler::{Profiler, Read, What};

/// A function as a program ran it. A copy of a template counts as the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    /// Where most of its time went, for code of the project.
    pub place: Option<(PathBuf, u32)>,
    /// The library that it is from, if it isn't from the project.
    pub library: Option<String>,
    /// How many samples were in it, without and with what it called.
    pub own: u64,
    pub total: u64,
}

/// A function in the place from where it was called.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    /// Its number in `Profile::functions`. The one of the root means nothing.
    pub function: usize,
    pub own: u64,
    pub total: u64,
    /// The longest first.
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    /// How long processors worked for the program. Waiting isn't part of it.
    pub worked: Duration,
    /// How often someone looked.
    pub looks: usize,
    /// It ran longer than there was room for, so its end is missing.
    pub is_full: bool,
    /// Those with the most time of their own first.
    pub functions: Vec<Function>,
    /// Everything that ran.
    pub root: Node,
    /// The samples in each line of the project, with what it called.
    pub lines: BTreeMap<PathBuf, BTreeMap<u32, u64>>,
}

impl Profile {
    /// The part of the whole time, from 0 to 1.
    pub fn share(&self, samples: u64) -> f64 {
        if self.root.total == 0 {
            return 0.0;
        }
        samples as f64 / self.root.total as f64
    }

    pub fn time(&self, samples: u64) -> Duration {
        self.worked.mul_f64(self.share(samples).clamp(0.0, 1.0))
    }
}
