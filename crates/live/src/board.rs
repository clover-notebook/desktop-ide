//! The numbers that a running program looks at.

use std::fs::{File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::literal::Value;

/// Tells a program where its board is.
pub const VARIABLE: &str = "CLOVER_LIVE";
/// What `union clover_live_slot` takes.
const SLOT: u64 = 8;

pub struct Board {
    path: PathBuf,
    file: File,
}

impl Board {
    /// Makes a new file, because a program that still runs may have the one before.
    pub fn new(folder: &Path, values: &[Value]) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let mut number = 0;
        let (path, mut file) = loop {
            let path = folder.join(format!("live-{}-{number}.board", std::process::id()));
            let made = OpenOptions::new().write(true).create_new(true).open(&path);
            match made {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                made => break (path, made?),
            }
        };
        let mut bytes: Vec<u8> = values.iter().flat_map(|value| bytes_of(*value)).collect();
        // An empty file can't be in anyone's memory.
        bytes.resize(bytes.len().max(SLOT as usize), 0);
        file.write_all(&bytes)?;
        Ok(Self { path, file })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The program sees it the next time it looks.
    pub fn set(&mut self, slot: usize, value: Value) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(slot as u64 * SLOT))?;
        self.file.write_all(&bytes_of(value))
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        // Windows keeps it while the program runs, and the next start removes it.
        let _ = std::fs::remove_file(&self.path);
    }
}

fn bytes_of(value: Value) -> [u8; 8] {
    match value {
        Value::Whole(value) => value.to_ne_bytes(),
        Value::Real(value) => value.to_ne_bytes(),
    }
}
