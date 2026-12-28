//! Which memory a program asked for, and what it gave back. `heap.c` is linked into the
//! program and notes it there.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::Language;
use clover_toolchain::process;

use crate::memory;

const SOURCE: &str = include_str!("heap.c");
/// Three numbers for each block, after two at the start.
const HEAD: usize = 16;
const ENTRY: usize = 24;

/// Builds what is linked into the program, see `Options::heap`. `output` is the folder
/// for the build of the program.
pub fn object(compiler: &Compiler, output: &Path) -> Result<PathBuf, String> {
    let folder = output.join("heap");
    let object = folder.join("heap.o");
    let source = folder.join("heap.c");
    if object.is_file() && fs::read_to_string(&source).is_ok_and(|known| known == SOURCE) {
        return Ok(object);
    }
    let failed = |why: &str| format!("What notes the memory can't be built. {}", why.trim());
    let _ = fs::remove_file(&object);
    fs::create_dir_all(&folder).map_err(|error| failed(&error.to_string()))?;
    fs::write(&source, SOURCE).map_err(|error| failed(&error.to_string()))?;
    let mut command = compiler.command(Language::C);
    // Without lines for the debugger, so that steps go past it. Exceptions of `new` pass
    // through it.
    command
        .args(["-std=gnu11", "-O2", "-w", "-fPIC", "-fexceptions"])
        .args(["-fno-builtin", "-c"])
        .arg(&source)
        .arg("-o")
        .arg(&object);
    match process::run(command, &AtomicBool::new(false)) {
        Ok(Some(done)) if done.status.success() => Ok(object),
        Ok(done) => {
            let _ = fs::remove_file(&object);
            let errors = done.map_or(String::new(), |done| done.errors);
            let first = errors.lines().find(|line| line.contains("error"));
            Err(failed(first.unwrap_or(&errors)))
        }
        Err(error) => Err(failed(&error.to_string())),
    }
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
