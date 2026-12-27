//! What a compiled file defines and what it still needs, and the names inside a
//! symbol of C++.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use object::{Object, ObjectSymbol};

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
        if symbol.is_undefined() {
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

/// On Windows, shared definitions are ordinary symbols in a COMDAT section.
fn is_shared(file: &object::File, symbol: &object::Symbol) -> bool {
    use object::ObjectComdat;
    let Some(section) = symbol.section_index() else {
        return false;
    };
    file.format() == object::BinaryFormat::Coff
        && file
            .comdats()
            .any(|group| group.sections().any(|member| member == section))
}

/// The names a person wrote that a symbol is made of. For C that is the symbol
/// itself. Symbols of the C++ library give nothing, because no file of a
/// project defines them.
pub fn written_names(symbol: &str) -> Vec<&str> {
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
    }
}
