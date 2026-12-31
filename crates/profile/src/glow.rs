//! Which lines of a program run at this moment. `glow.c` is linked into the program and
//! counts in a file, which this reads again and again while the program runs.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use addr2line::Loader;
use object::{Object, ObjectSymbol};

/// What `Options::glow` links into a program.
pub const SOURCE: &str = include_str!("glow.c");
/// Tells a program where its file is.
pub const VARIABLE: &str = "CLOVER_GLOW";
const ANCHOR: &str = "clover_glow_anchor";

/// `struct board` in `glow.c`.
const HEAD: usize = 24;
const IS_READ: u64 = 4;
const PAUSE: u64 = 16;
const HERE: u64 = 20;
const HELD: u32 = u32::MAX;
/// A block has no end of its own. The last one of a file could reach far without this.
const LONGEST: u64 = 4096;

/// How fast the program goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    #[default]
    Full,
    /// It waits this long at each block of the project.
    Slow(Duration),
    Held,
}

impl Pace {
    fn pause(self) -> u32 {
        match self {
            Self::Full => 0,
            Self::Slow(pause) => {
                let most = u128::from(HELD) - 1;
                pause.as_micros().clamp(1, most) as u32
            }
            Self::Held => HELD,
        }
    }
}

/// The file that the program and the app share.
pub struct Board {
    path: PathBuf,
    file: File,
}

impl Board {
    /// Makes a new file, because a program that still runs may have the one before.
    pub fn new(folder: &Path, pace: Pace) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let mut number = 0;
        loop {
            let path = folder.join(format!("glow-{}-{number}.board", std::process::id()));
            let mut how = OpenOptions::new();
            match how.read(true).write(true).create_new(true).open(&path) {
                Ok(file) => {
                    file.set_len(HEAD as u64)?;
                    let mut board = Self { path, file };
                    board.set_pace(pace)?;
                    return Ok(board);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                Err(error) => return Err(error),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn set_pace(&mut self, pace: Pace) -> io::Result<()> {
        self.write(PAUSE, &pace.pause().to_ne_bytes())
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(at))?;
        self.file.write_all(bytes)
    }

    fn read(&mut self, at: u64, length: usize) -> io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(at))?;
        let mut bytes = vec![0; length];
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    /// The addresses of the program's blocks, once it has started.
    pub fn blocks(&mut self) -> io::Result<Option<Blocks>> {
        let head = self.read(0, HEAD)?;
        let count = u32::from_ne_bytes(head[..4].try_into().expect("four bytes")) as usize;
        if count == 0 {
            return Ok(None);
        }
        let anchor = u64::from_ne_bytes(head[8..16].try_into().expect("eight bytes"));
        let addresses = self.read(HEAD as u64, count * 8)?;
        let addresses = addresses
            .as_chunks()
            .0
            .iter()
            .map(|bytes| u64::from_ne_bytes(*bytes))
            .collect();
        Ok(Some(Blocks { anchor, addresses }))
    }

    /// Lets the program begin. It only goes slower in the blocks that have lines.
    pub fn begin(&mut self, lines: &Lines) -> io::Result<()> {
        let count = lines.of_blocks.len();
        let own: Vec<u8> = lines
            .of_blocks
            .iter()
            .map(|lines| u8::from(!lines.is_empty()))
            .collect();
        self.write((HEAD + count * 12) as u64, &own)?;
        self.write(IS_READ, &1u32.to_ne_bytes())
    }

    /// The block where a slow or held program is.
    pub fn here(&mut self) -> io::Result<Option<usize>> {
        let bytes = self.read(HERE, 4)?;
        let here = u32::from_ne_bytes(bytes.try_into().expect("four bytes"));
        Ok((here as usize).checked_sub(1))
    }

    /// How often each block ran.
    pub fn counts(&mut self, lines: &Lines) -> io::Result<Vec<u32>> {
        let count = lines.of_blocks.len();
        let bytes = self.read((HEAD + count * 8) as u64, count * 4)?;
        let counts = bytes.as_chunks().0.iter();
        Ok(counts.map(|bytes| u32::from_ne_bytes(*bytes)).collect())
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        // Windows keeps it while the program runs, and the next start removes it.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Where the blocks are in memory.
#[derive(Clone, Debug)]
pub struct Blocks {
    anchor: u64,
    addresses: Vec<u64>,
}

/// The lines that each block has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    pub files: Vec<PathBuf>,
    /// The number of a file and a line in it. Blocks of others have none.
    pub of_blocks: Vec<Vec<(usize, u32)>>,
}

impl Blocks {
    /// Finds their lines in the program, for files that `is_own` wants.
    pub fn lines(&self, program: &Path, is_own: &dyn Fn(&Path) -> bool) -> Result<Lines, String> {
        let bytes = std::fs::read(program).map_err(|error| error.to_string())?;
        let file = object::File::parse(&*bytes).map_err(|error| error.to_string())?;
        // macOS writes a line before the names of C.
        let anchor = file
            .symbols()
            .find(|symbol| {
                let name = symbol.name().unwrap_or_default();
                name.strip_prefix('_').unwrap_or(name) == ANCHOR || name == ANCHOR
            })
            .map(|symbol| symbol.address())
            .ok_or("the program has no names")?;
        let slide = self.anchor.wrapping_sub(anchor);
        let loader = Loader::new(program).map_err(|error| error.to_string())?;
        let mut order: Vec<usize> = (0..self.addresses.len()).collect();
        order.sort_by_key(|&block| self.addresses[block]);
        let mut known: BTreeMap<PathBuf, Option<usize>> = BTreeMap::new();
        let mut lines = Lines {
            files: Vec::new(),
            of_blocks: vec![Vec::new(); self.addresses.len()],
        };
        for (at, &block) in order.iter().enumerate() {
            let start = self.addresses[block].wrapping_sub(slide);
            let next = order.get(at + 1);
            let end = next.map_or(u64::MAX, |&next| self.addresses[next].wrapping_sub(slide));
            let end = end.min(start + LONGEST).max(start + 1);
            let Ok(places) = loader.find_location_range(start, end) else {
                continue;
            };
            for (_, _, place) in places {
                let (Some(path), Some(line)) = (place.file, place.line.filter(|it| *it > 0)) else {
                    continue;
                };
                let path = Path::new(path);
                let file = match known.get(path) {
                    Some(file) => *file,
                    None => {
                        let file = is_own(path).then(|| {
                            lines.files.push(path.to_owned());
                            lines.files.len() - 1
                        });
                        known.insert(path.to_owned(), file);
                        file
                    }
                };
                let of_block = &mut lines.of_blocks[block];
                if let Some(file) = file
                    && !of_block.contains(&(file, line))
                {
                    of_block.push((file, line));
                }
            }
        }
        Ok(lines)
    }
}
