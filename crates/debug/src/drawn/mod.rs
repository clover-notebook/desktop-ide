//! The memory of a stopped program as something that can be drawn: functions with their
//! variables, and everything that their pointers lead to.

mod collect;
pub mod layout;
mod read;
pub mod svg;

use std::path::PathBuf;

pub use collect::{Project, Watcher, prepare};
pub use read::{Leads, Thing};

/// A function that is running, or the global variables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub name: String,
    pub file: PathBuf,
    /// The line that runs next, or 0 for global variables.
    pub line: u32,
    pub things: Vec<Thing>,
}

/// What a pointer leads to, if it isn't a variable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub address: u64,
    /// The type of one element.
    pub kind: String,
    /// How many bytes the program asked for, if it did.
    pub size: Option<u64>,
    /// The elements. A single one has no name.
    pub things: Vec<Thing>,
    /// Elements that aren't shown.
    pub more: u64,
    /// How many pointers it takes to get there.
    pub level: usize,
    /// It wasn't freed, but nothing leads to it any more.
    pub is_lost: bool,
}

/// Everything at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    /// The first function is the outermost. Global variables come before.
    pub areas: Vec<Area>,
    /// Functions that are left out, because there are too many.
    pub left_out: usize,
    pub blocks: Vec<Block>,
    /// There is more than what is shown.
    pub is_cut: bool,
}

impl Moment {
    /// The function that is running.
    pub fn here(&self) -> Option<&Area> {
        self.areas.last()
    }

    /// Everything with an address, also inside of others.
    pub fn each<'a>(&'a self, see: &mut dyn FnMut(&'a Thing)) {
        fn go<'a>(things: &'a [Thing], see: &mut dyn FnMut(&'a Thing)) {
            for thing in things {
                see(thing);
                go(&thing.parts, see);
            }
        }
        for area in &self.areas {
            go(&area.things, see);
        }
        for block in &self.blocks {
            go(&block.things, see);
        }
    }
}
