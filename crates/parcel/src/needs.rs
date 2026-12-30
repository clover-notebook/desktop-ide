//! The libraries that a program loads when it starts.

use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use object::read::elf::{Dyn, ElfFile64};
use object::read::macho::MachOFile64;
use object::read::pe::PeFile64;
use object::{Endianness, FileKind, elf};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// Those that were found, to put beside the program.
    pub libraries: Vec<PathBuf>,
    /// Names of others that not every computer has.
    pub missing: Vec<String>,
}

/// Follows a program and its libraries. `folders` have those that belong to it.
pub fn needs(program: &Path, folders: &[PathBuf]) -> Needs {
    let mut waiting = VecDeque::from([program.to_owned()]);
    let mut seen = BTreeSet::new();
    let mut needs = Needs::default();
    while let Some(file) = waiting.pop_front() {
        let bytes = fs::read(&file).unwrap_or_default();
        for name in names(&bytes).unwrap_or_default() {
            // Windows doesn't care about large and small letters here.
            if !seen.insert(name.to_lowercase()) {
                continue;
            }
            // On a Mac it can be a whole path, or `@rpath/` before the name.
            let short = name.rsplit('/').next().unwrap_or(&name);
            let own = || {
                let beside = program.parent().map(Path::to_owned);
                let mut all = folders.iter().cloned().chain(beside);
                all.find_map(|folder| Some(folder.join(short)).filter(|path| path.is_file()))
            };
            if is_everywhere(&name) {
                continue;
            } else if let Some(path) = own() {
                needs.libraries.push(path.clone());
                waiting.push_back(path);
            } else if !cfg!(windows) || !is_of_windows(short) {
                needs.missing.push(short.to_owned());
            }
        }
    }
    needs.libraries.sort();
    needs.missing.sort();
    needs
}

fn names(bytes: &[u8]) -> Option<Vec<String>> {
    let text = |name: &[u8]| String::from_utf8_lossy(name).into_owned();
    match FileKind::parse(bytes).ok()? {
        FileKind::Pe64 => {
            let file = PeFile64::parse(bytes).ok()?;
            let table = file.import_table().ok()??;
            let mut found = Vec::new();
            let mut all = table.descriptors().ok()?;
            while let Some(one) = all.next().ok()? {
                let name = one.name.get(object::LittleEndian);
                found.push(text(table.name(name).ok()?));
            }
            Some(found)
        }
        FileKind::Elf64 => {
            let file = ElfFile64::<Endianness>::parse(bytes).ok()?;
            let endian = file.endian();
            let sections = file.elf_section_table();
            let (entries, link) = sections.dynamic(endian, bytes).ok()??;
            let strings = sections.strings(endian, bytes, link).ok()?;
            let needed = entries
                .iter()
                .filter(|entry| entry.d_tag(endian) == elf::DT_NEEDED)
                .filter_map(|entry| entry.string(endian, strings).ok());
            Some(needed.map(text).collect())
        }
        FileKind::MachO64 => {
            let file = MachOFile64::<Endianness>::parse(bytes).ok()?;
            let endian = file.endian();
            let mut found = Vec::new();
            let mut all = file.macho_load_commands().ok()?;
            while let Some(one) = all.next().ok()? {
                if let Some(library) = one.dylib().ok()? {
                    found.push(text(one.string(endian, library.dylib.name).ok()?));
                }
            }
            Some(found)
        }
        _ => None,
    }
}

/// What every system of this kind brings, by the names on Linux and the folders on a Mac.
fn is_everywhere(name: &str) -> bool {
    const LINUX: &[&str] = &[
        "libc.so",
        "libm.so",
        "libdl.so",
        "librt.so",
        "libpthread.so",
        "libgcc_s.so",
        "libstdc++.so",
        "libresolv.so",
        "libutil.so",
        "ld-linux",
        "ld64.so",
        // Every computer that shows windows has these.
        "libX11.so",
        "libGL.so",
        "libasound.so",
    ];
    LINUX.iter().any(|known| name.starts_with(known))
        || name.starts_with("/usr/lib/")
        || name.starts_with("/System/")
}

/// Whether Windows has this library itself. Those with `api-ms-win` in front exist only as
/// a name.
fn is_of_windows(name: &str) -> bool {
    let system = std::env::var_os("SystemRoot").map(PathBuf::from);
    let is_there = system.is_some_and(|system| system.join("System32").join(name).is_file());
    is_there || name.to_lowercase().starts_with("api-ms-win-")
}
