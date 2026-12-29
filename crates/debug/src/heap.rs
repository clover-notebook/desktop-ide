//! Which memory a program asked for, and what it gave back. `heap.c` is linked into the
//! program and notes it there.

use std::path::{Path, PathBuf};

use clover_toolchain::compiler::Compiler;
use clover_toolchain::part;
use clover_words::t;

use crate::memory;

const SOURCE: &str = include_str!("heap.c");
/// Three numbers for each block, after two at the start.
const HEAD: usize = 16;
const ENTRY: usize = 24;

/// Builds what is linked into the program, see `Options::heap`. `output` is the folder
/// for the build of the program.
pub fn object(compiler: &Compiler, output: &Path) -> Result<PathBuf, String> {
    // Without lines for the debugger, so that steps go past it. Exceptions of `new` pass
    // through it.
    let options = ["-fexceptions", "-fno-builtin"];
    part::object(compiler, &output.join("heap"), "heap", SOURCE, &options)
        .map_err(|why| t!("What notes the memory can't be built. {why}", why))
}

/// Where the program notes it, as an expression for the debugger.
pub const PLACE: &str = "&clover_blocks";

/// How much to read of the notes at first.
pub const FIRST: usize = HEAD;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub place: u64,
    pub size: u64,
    /// It wasn't freed.
    pub is_there: bool,
}

impl Block {
    pub fn has(&self, address: u64) -> bool {
        address
            .checked_sub(self.place)
            .is_some_and(|after| after < self.size.max(1))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heap {
    pub changes: u64,
    pub blocks: Vec<Block>,
}

impl Heap {
    pub fn at(&self, address: u64) -> Option<&Block> {
        self.blocks.iter().find(|block| block.has(address))
    }
}

/// How often the notes changed, and how many bytes they have.
pub fn head(answer: &str) -> Option<(u64, usize)> {
    let bytes = memory::read(answer).ok()?.bytes;
    let count = usize::try_from(number(&bytes, 8)?).ok()?;
    Some((number(&bytes, 0)?, HEAD + count.min(1024) * ENTRY))
}

pub fn read(answer: &str) -> Option<Heap> {
    let bytes = memory::read(answer).ok()?.bytes;
    let (entries, _) = bytes.get(HEAD..)?.as_chunks::<ENTRY>();
    let blocks = entries.iter().filter_map(|entry| {
        Some(Block {
            place: number(entry, 0)?,
            size: number(entry, 8)?,
            is_there: number(entry, 16)? != 0,
        })
    });
    Some(Heap {
        changes: number(&bytes, 0)?,
        blocks: blocks.collect(),
    })
}

fn number(bytes: &[u8], at: usize) -> Option<u64> {
    let bytes = bytes.get(at..at + 8)?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}
