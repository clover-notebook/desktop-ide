//! What a compiled file defines and what it still needs, and the names inside a
//! symbol of C++.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use object::{Object, ObjectSection, ObjectSymbol, SectionFlags, pe};
use wasmparser::{KnownCustom, Linking, Payload, SymbolFlags, SymbolInfo};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Symbols {
    /// Only this file may define these.
    pub defined: HashSet<String>,
    /// Several files may define these, such as inline functions of C++.
    pub shared: HashSet<String>,
    pub needed: HashSet<String>,
    pub has_main: bool,
}

pub fn read(path: &Path) -> Option<Symbols> {
    let bytes = fs::read(path).ok()?;
    if bytes.starts_with(b"\0asm") {
        return read_wasm(&bytes);
    }
    let file = object::File::parse(&*bytes).ok()?;
    let underscore = file.format() == object::BinaryFormat::MachO;
    let mut symbols = Symbols::default();
    for symbol in file.symbols() {
        let Ok(name) = symbol.name() else { continue };
        if name.is_empty() || !symbol.is_global() {
            continue;
        }
        let name = if underscore {
            name.strip_prefix('_').unwrap_or(name)
        } else {
            name
        };
        // Linkers join common symbols, such as a mark that the checks of Clang leave.
        if symbol.is_common() {
            symbols.shared.insert(name.to_owned());
        } else if symbol.is_undefined() {
            symbols.needed.insert(name.to_owned());
        } else if symbol.is_weak() || is_shared(&file, &symbol) {
            symbols.shared.insert(name.to_owned());
        } else {
            symbols.defined.insert(name.to_owned());
        }
    }
    symbols.has_main = ["main", "WinMain", "wWinMain", "wmain"]
        .iter()
        .any(|name| symbols.defined.contains(*name));
    Some(symbols)
}

/// The safe box makes WebAssembly, whose list of symbols is made for linkers and
/// unknown to the `object` crate.
fn read_wasm(bytes: &[u8]) -> Option<Symbols> {
    let mut symbols = Symbols::default();
    // A function from elsewhere has its name only in the list of imports.
    let mut imports = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        match payload.ok()? {
            Payload::ImportSection(section) => {
                for import in section.into_imports() {
                    let import = import.ok()?;
                    if matches!(import.ty, wasmparser::TypeRef::Func(_)) {
                        imports.push(import.name);
                    }
                }
            }
            Payload::CustomSection(section) => {
                let KnownCustom::Linking(parts) = section.as_known() else {
                    continue;
                };
                for part in parts {
                    let Linking::SymbolTable(list) = part.ok()? else {
                        continue;
                    };
                    for symbol in list {
                        let (flags, name) = match symbol.ok()? {
                            SymbolInfo::Func { flags, index, name } => {
                                (flags, name.or(imports.get(index as usize).copied()))
                            }
                            SymbolInfo::Data { flags, name, .. } => (flags, Some(name)),
                            _ => continue,
                        };
                        let Some(name) = name.map(str::to_owned) else {
                            continue;
                        };
                        if flags.contains(SymbolFlags::BINDING_LOCAL) {
                            continue;
                        } else if flags.contains(SymbolFlags::UNDEFINED) {
                            symbols.needed.insert(name);
                        } else if flags.contains(SymbolFlags::BINDING_WEAK) {
                            symbols.shared.insert(name);
                        } else {
                            symbols.defined.insert(name);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Clang names main after the parameters that it has.
    symbols.has_main = ["main", "__main_argc_argv", "__main_void", "__original_main"]
        .iter()
        .any(|name| symbols.defined.contains(*name) || symbols.shared.contains(*name));
    Some(symbols)
}

/// On Windows, shared definitions are ordinary symbols in a COMDAT section. The
/// section itself says so. Asking which COMDAT it belongs to would read all symbols
/// for each of them, which takes minutes for large libraries of C++.
fn is_shared(file: &object::File, symbol: &object::Symbol) -> bool {
    let section = symbol.section_index();
    let section = section.and_then(|index| file.section_by_index(index).ok());
    section.is_some_and(|section| {
        matches!(section.flags(), SectionFlags::Coff { characteristics }
            if characteristics & pe::IMAGE_SCN_LNK_COMDAT != 0)
    })
}

/// The names a person wrote that a symbol is made of. For C that is the symbol
/// itself. Symbols of the C++ library give nothing, because no file of a
/// project defines them.
pub fn written_names(symbol: &str) -> Vec<&str> {
    if let Some(rest) = symbol.strip_prefix('?') {
        return names_of_visual_studio(rest);
    }
    let Some(mut rest) = symbol.strip_prefix("_Z") else {
        return vec![symbol];
    };
    let library = [
        "NSt",
        "NKSt",
        "St",
        "Sa",
        "Ss",
        "N9__gnu_cxx",
        "N10__cxxabiv",
        "Zn",
        "dl",
        "nw",
        "na",
        "da",
    ];
    if library.iter().any(|start| rest.starts_with(start)) {
        return Vec::new();
    }
    let mut names = Vec::new();
    while let Some(start) = rest.find(|char: char| char.is_ascii_digit()) {
        rest = &rest[start..];
        let digits = rest
            .find(|char: char| !char.is_ascii_digit())
            .unwrap_or(rest.len());
        let length: usize = rest[..digits].parse().unwrap_or(0);
        rest = &rest[digits..];
        // Digits that are not a length, as in "S0_".
        if let Some(name) = rest.get(..length).filter(|name| !name.is_empty()) {
            names.push(name);
            rest = &rest[length..];
        }
    }
    names
}

/// `?draw@shape@@YAXH@Z` is `shape::draw`: its names from the inside out, and then its type.
fn names_of_visual_studio(symbol: &str) -> Vec<&str> {
    let whole = symbol.split("@@").next().unwrap_or_default();
    let is_template = whole.starts_with("?$");
    let inside = match whole.strip_prefix('?') {
        // `??2` and `??3` ask for memory, and those with `_` are made by the compiler.
        Some(rest) if rest.starts_with(['2', '3', '_']) => return Vec::new(),
        Some(rest) if is_template => &rest[1..],
        // A constructor, or an operator with one letter.
        Some(rest) => rest.get(1..).unwrap_or_default(),
        None => whole,
    };
    let mut names: Vec<_> = inside.split('@').collect();
    if is_template {
        // What follows is what the template is made for.
        names.truncate(1);
    }
    if names.last() == Some(&"std") || symbol.contains("@std@@Y") {
        return Vec::new();
    }
    names.retain(|name| {
        let mut letters = name.chars();
        letters
            .next()
            .is_some_and(|it| it.is_alphabetic() || it == '_')
            && letters.all(|it| it.is_alphanumeric() || it == '_')
    });
    names.reverse();
    names
}

#[cfg(test)]
mod tests {
    use super::written_names;

    #[test]
    fn finds_the_names_in_a_symbol() {
        assert_eq!(written_names("area"), ["area"]);
        assert_eq!(written_names("_Z4areai"), ["area"]);
        assert_eq!(
            written_names("_ZN5shape4drawERNS_6CanvasE"),
            ["shape", "draw", "Canvas"]
        );
        assert_eq!(written_names("_ZNSt6vectorIiE4sizeEv"), Vec::<&str>::new());
        assert_eq!(written_names("_Z3fooS0_"), ["foo"]);
        assert_eq!(written_names("_Z9999x"), Vec::<&str>::new());
        assert_eq!(written_names("?area@@YANN@Z"), ["area"]);
        assert_eq!(
            written_names("?draw@Shape@world@@QEAAXH@Z"),
            ["world", "Shape", "draw"]
        );
        assert_eq!(written_names("??0Shape@@QEAA@XZ"), ["Shape"]);
        assert_eq!(written_names("??HShape@@QEAA?AV0@AEBV0@@Z"), ["Shape"]);
        assert_eq!(written_names("??$twice@H@@YAHH@Z"), ["twice"]);
        for own in ["??2@YAPEAX_K@Z", "?_Xlength_error@std@@YAXPEBD@Z"] {
            assert_eq!(written_names(own), Vec::<&str>::new(), "{own}");
        }
    }
}
