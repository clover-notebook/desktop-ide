//! Which language a file is, by its name and, for `.h`, by its contents.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Language {
    C,
    Cpp,
}

fn extension(path: &Path) -> Option<&str> {
    path.extension()?.to_str()
}

/// The language of a file that gets compiled, or `None` for any other file.
pub fn of_source(path: &Path) -> Option<Language> {
    match extension(path)? {
        "c" => Some(Language::C),
        // An upper case .C is C++ by an old Unix habit.
        "cpp" | "cc" | "cxx" | "c++" | "C" | "cppm" | "ixx" | "CPP" => Some(Language::Cpp),
        _ => None,
    }
}

pub fn is_header(path: &Path) -> bool {
    matches!(
        extension(path),
        Some("h" | "hpp" | "hh" | "hxx" | "h++" | "H" | "inl" | "ipp" | "tpp")
    )
}

/// Words that no C header has at the start of a line.
const CPP_ONLY: [&str; 9] = [
    "class ",
    "namespace ",
    "template",
    "using ",
    "public:",
    "private:",
    "protected:",
    "constexpr auto ",
    "export module ",
];

pub fn of_header(path: &Path, text: &str) -> Language {
    if extension(path) != Some("h") {
        return Language::Cpp;
    }
    let mut inside_cpp_part = false;
    for line in text.lines().map(str::trim_start) {
        // C headers have parts for C++ behind this condition.
        if line.starts_with("#if") && line.contains("__cplusplus") {
            inside_cpp_part = true;
        } else if line.starts_with("#endif") || line.starts_with("#else") {
            inside_cpp_part = false;
        } else if !inside_cpp_part && CPP_ONLY.iter().any(|word| line.starts_with(word)) {
            return Language::Cpp;
        }
    }
    Language::C
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_c_from_cpp() {
        assert_eq!(of_source(Path::new("a.c")), Some(Language::C));
        assert_eq!(of_source(Path::new("a.C")), Some(Language::Cpp));
        assert_eq!(of_source(Path::new("a.h")), None);
        let header = Path::new("a.h");
        assert_eq!(of_header(header, "struct point { int x; };"), Language::C);
        assert_eq!(of_header(header, "  class Shape {"), Language::Cpp);
        let shared = "#ifdef __cplusplus\nnamespace x {}\n#endif\nint a;";
        assert_eq!(of_header(header, shared), Language::C);
        assert_eq!(of_header(Path::new("a.hpp"), ""), Language::Cpp);
    }
}
