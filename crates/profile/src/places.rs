//! Finds the function and the line of an address.

use clover_words::t;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use addr2line::Loader;
use object::{Object, ObjectSegment, ObjectSymbol, ObjectSymbolTable, RelocationTarget};

use clover_toolchain::wsl::Wsl;

use crate::names::{readable, short};

/// The program or a library in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub start: u64,
    pub end: u64,
    /// How far it was moved from the place that its file names.
    pub slide: u64,
    pub path: PathBuf,
}

/// A function that was running. With optimization, several can share an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub name: String,
    pub place: Option<(PathBuf, u32)>,
    /// The file name of a library that doesn't say more about itself.
    pub library: Option<String>,
}

enum Known {
    Lines(Box<Loader>),
    /// The names that a library has for others, each with its address and its end, if it
    /// says so.
    Names(Vec<(u64, u64, String)>),
}

pub struct Places<'a> {
    modules: &'a [Module],
    /// Where the program ran, if that isn't this system itself.
    wsl: Option<&'a Wsl>,
    known: HashMap<usize, Known>,
    frames: HashMap<u64, Vec<Frame>>,
    called: HashMap<u64, Option<String>>,
}

impl<'a> Places<'a> {
    pub fn new(modules: &'a [Module], wsl: Option<&'a Wsl>) -> Self {
        Self {
            modules,
            wsl,
            known: HashMap::new(),
            frames: HashMap::new(),
            called: HashMap::new(),
        }
    }

    /// The outermost function first.
    pub fn frames(&mut self, address: u64) -> Vec<Frame> {
        if let Some(frames) = self.frames.get(&address) {
            return frames.clone();
        }
        let mut frames = self.find(address);
        for (file, _) in frames.iter_mut().filter_map(|frame| frame.place.as_mut()) {
            *file = file_of(file, self.wsl);
        }
        self.frames.insert(address, frames.clone());
        frames
    }

    fn known(&mut self, address: u64) -> Option<(&'a Module, &Known)> {
        let (modules, wsl) = (self.modules, self.wsl);
        let index = modules
            .iter()
            .position(|module| (module.start..module.end).contains(&address))?;
        let module = &modules[index];
        let known = self.known.entry(index).or_insert_with(|| {
            // Libraries of the system have no lines, and some are huge.
            let loader = (index == 0 || !is_of_system(&module.path))
                .then(|| Loader::new(file_of(&module.path, wsl)).ok())
                .flatten();
            match loader {
                Some(loader) => Known::Lines(Box::new(loader)),
                None => Known::Names(names(&file_of(&module.path, wsl))),
            }
        });
        Some((module, known))
    }

    fn find(&mut self, address: u64) -> Vec<Frame> {
        let Some((module, known)) = self.known(address) else {
            // Such as code that a graphics driver made while the program ran.
            return vec![Frame {
                name: t("unknown code").to_owned(),
                place: None,
                library: Some("unknown".to_owned()),
            }];
        };
        let library = module.path.file_name().unwrap_or_default();
        let library = library.to_string_lossy().into_owned();
        let inside = address - module.slide;
        let named = match known {
            Known::Lines(loader) => {
                let probe = inside + loader.relative_address_base();
                let frames = lines(loader, probe);
                if !frames.is_empty() {
                    return frames;
                }
                let Some(name) = loader.find_symbol(probe) else {
                    // The few steps from the program to a function of a library. They are a
                    // part of the call.
                    return Vec::new();
                };
                Some(name.to_owned())
            }
            Known::Names(names) => {
                let after = names.partition_point(|(start, ..)| *start <= inside);
                let last = after.checked_sub(1).map(|at| &names[at]);
                let last = last.filter(|(start, end, _)| inside < *end || start == end);
                last.map(|(_, _, name)| name.clone())
            }
        };
        let name = named.map(|name| short(&readable(without_mark(&name))));
        vec![Frame {
            name: name.unwrap_or(library.clone()),
            place: None,
            library: Some(library),
        }]
    }

    /// The name of the library's function that a call to this address reaches. Libraries
    /// often have several versions of one, for different processors, whose own names are
    /// secret, such as that of `pow`.
    pub fn called(&mut self, address: u64) -> Option<String> {
        let (modules, wsl) = (self.modules, self.wsl);
        let called = self.called.entry(address);
        let name = called.or_insert_with(|| {
            let is_inside = |module: &&Module| (module.start..module.end).contains(&address);
            let module = modules.iter().find(is_inside)?;
            called_through(&file_of(&module.path, wsl), address - module.slide)
        });
        name.clone()
    }

    /// Where the function around an address starts, if its module says so.
    pub fn start_of(&mut self, address: u64) -> Option<u64> {
        let (module, known) = self.known(address)?;
        let Known::Lines(loader) = known else {
            return None;
        };
        let moved = module.slide.wrapping_sub(loader.relative_address_base());
        let symbol = loader.find_symbol_info(address.wrapping_sub(moved))?;
        Some(symbol.address().wrapping_add(moved))
    }
}

/// The file as this system names it.
fn file_of(path: &Path, wsl: Option<&Wsl>) -> PathBuf {
    match wsl {
        Some(wsl) => wsl.file(&path.to_string_lossy()),
        None => path.to_owned(),
    }
}

/// How far from an instruction without a line one with a line can be. An unrolled loop
/// can have hundreds of bytes without any.
const NEAR: u64 = 2048;

fn lines(loader: &Loader, probe: u64) -> Vec<Frame> {
    let mut found = frames_at(loader, probe);
    // Compilers give no line to some of what they add. It belongs to the line before.
    if let Some(last) = found.last_mut().filter(|last| last.place.is_none()) {
        last.place = (1..=NEAR)
            .filter_map(|back| frames_at(loader, probe.checked_sub(back)?).pop())
            .take_while(|before| before.name == last.name)
            .find_map(|before| before.place);
    }
    found
}

fn frames_at(loader: &Loader, probe: u64) -> Vec<Frame> {
    let mut found = Vec::new();
    let Ok(mut frames) = loader.find_frames(probe) else {
        return found;
    };
    while let Ok(Some(frame)) = frames.next() {
        let Some(function) = frame.function else {
            continue;
        };
        let Ok(name) = function.raw_name() else {
            continue;
        };
        let place = frame
            .location
            .and_then(|at| Some((PathBuf::from(at.file?), at.line?)));
        found.push(Frame {
            name: short(&readable(&name)),
            place,
            library: None,
        });
    }
    found.reverse();
    found
}

/// Programs for Linux call a library through a few bytes of their own, which jump to an
/// address that the system fills in. The file says for which name.
fn called_through(path: &Path, address: u64) -> Option<String> {
    const MARK: &[u8] = &[0xf3, 0x0f, 0x1e, 0xfa];
    const JUMP: &[u8] = &[0xff, 0x25];
    let bytes = fs::read(path).ok()?;
    let file = object::File::parse(&*bytes).ok()?;
    if file.architecture() != object::Architecture::X86_64 {
        return None;
    }
    let code = |length| {
        let mut segments = file.segments();
        segments.find_map(|part| part.data_range(address, length).ok().flatten())
    };
    let skipped = match code(4)? == MARK {
        true => 4,
        false => 0,
    };
    let jump = code(skipped + 6)?.get(skipped as usize..)?;
    let distance = i32::from_le_bytes(jump.strip_prefix(JUMP)?.try_into().ok()?);
    let place = (address + skipped + 6).wrapping_add_signed(i64::from(distance));
    let (_, filled) = file.dynamic_relocations()?.find(|(at, _)| *at == place)?;
    let RelocationTarget::Symbol(index) = filled.target() else {
        return None;
    };
    let symbol = file.dynamic_symbol_table()?.symbol_by_index(index).ok()?;
    Some(symbol.name().ok()?.to_owned())
}

/// On a Mac, every name in a file starts with one more.
fn without_mark(name: &str) -> &str {
    match cfg!(target_os = "macos") {
        true => name.strip_prefix('_').unwrap_or(name),
        false => name,
    }
}

fn is_of_system(path: &Path) -> bool {
    const FOLDERS: &[&str] = &["/usr/", "/lib", "/System/", "/opt/", "/nix/"];
    let path = path.to_string_lossy();
    FOLDERS.iter().any(|folder| path.starts_with(folder))
        || path.to_lowercase().contains("\\windows\\")
}

fn names(path: &Path) -> Vec<(u64, u64, String)> {
    let Ok(bytes) = fs::read(path) else {
        // Those of a Mac are in no file of their own.
        return Vec::new();
    };
    let Ok(file) = object::File::parse(&*bytes) else {
        return Vec::new();
    };
    let base = file.relative_address_base();
    let mut names: Vec<_> = file
        .symbols()
        .chain(file.dynamic_symbols())
        .filter(|symbol| symbol.is_definition() && symbol.kind() == object::SymbolKind::Text)
        .filter_map(|symbol| {
            let start = symbol.address().checked_sub(base)?;
            Some((start, start + symbol.size(), symbol.name().ok()?.to_owned()))
        })
        .collect();
    for export in file.exports().unwrap_or_default() {
        if let Some(start) = export.address().checked_sub(base)
            && let Ok(name) = str::from_utf8(export.name())
            && names.is_empty()
        {
            names.push((start, start, name.to_owned()));
        }
    }
    // Of several names for one place, the plainest: `free` and not `__libc_free`.
    names.sort_by_key(|(start, _, name)| {
        (
            *start,
            std::cmp::Reverse(name.starts_with('_')),
            std::cmp::Reverse(name.len()),
        )
    });
    names
}
