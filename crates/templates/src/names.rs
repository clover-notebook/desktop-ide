//! What the name of a project becomes where only some letters are allowed.

use crate::Kind;

/// Words that C or C++ keep for themselves.
const KEYWORDS: &[&str] = &[
    "alignas",
    "alignof",
    "and",
    "asm",
    "auto",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "char16_t",
    "char32_t",
    "char8_t",
    "class",
    "co_await",
    "co_return",
    "co_yield",
    "concept",
    "const",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "continue",
    "decltype",
    "default",
    "delete",
    "do",
    "double",
    "dynamic_cast",
    "else",
    "enum",
    "explicit",
    "export",
    "extern",
    "false",
    "float",
    "for",
    "friend",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "main",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "nullptr",
    "operator",
    "or",
    "private",
    "protected",
    "public",
    "register",
    "reinterpret_cast",
    "requires",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "static_assert",
    "static_cast",
    "std",
    "struct",
    "switch",
    "template",
    "this",
    "thread_local",
    "throw",
    "true",
    "try",
    "typedef",
    "typeid",
    "typename",
    "typeof",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "wchar_t",
    "while",
    "xor",
];

/// Standard headers without `.h`. One of a project would be found in their place.
const HEADERS: &[&str] = &[
    "assert",
    "complex",
    "ctype",
    "errno",
    "fenv",
    "float",
    "inttypes",
    "iso646",
    "limits",
    "locale",
    "math",
    "setjmp",
    "signal",
    "stdalign",
    "stdarg",
    "stdatomic",
    "stdbit",
    "stdbool",
    "stdckdint",
    "stddef",
    "stdint",
    "stdio",
    "stdlib",
    "stdnoreturn",
    "string",
    "tgmath",
    "threads",
    "time",
    "uchar",
    "wchar",
    "wctype",
];

pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

pub fn is_standard_header(stem: &str) -> bool {
    HEADERS.contains(&stem.to_lowercase().as_str())
}

/// Something that C can call a name.
pub fn is_word(word: &str) -> bool {
    word.chars()
        .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
        && word.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
}

/// What CMake or our own templates already call something.
const TARGETS: &[&str] = &[
    "all", "clean", "example", "glfw", "help", "imgui", "install", "package", "raylib", "test",
    "tests",
];

pub struct Names {
    /// As the person wrote it.
    pub name: String,
    /// For CMake and for the file of the program, such as `my-game`.
    pub target: String,
    /// For functions, such as `my_game`.
    pub id: String,
}

impl Names {
    pub fn of(name: &str, kind: Kind) -> Self {
        let mut words = String::new();
        for letter in name.chars() {
            if letter.is_ascii_alphanumeric() {
                words.push(letter.to_ascii_lowercase());
            } else if !words.is_empty() && !words.ends_with(' ') {
                words.push(' ');
            }
        }
        let words = words.trim();
        let other = if kind == Kind::Library {
            "library"
        } else {
            "program"
        };
        let mut words = match words.chars().next() {
            None => other.to_owned(),
            Some(first) if first.is_ascii_digit() => format!("{other} {words}"),
            Some(_) => words.to_owned(),
        };
        if TARGETS.contains(&words.as_str()) || is_keyword(&words) || is_standard_header(&words) {
            words = format!("{words} {other}");
        }
        Self {
            name: name.to_owned(),
            target: words.replace(' ', "-"),
            id: words.replace(' ', "_"),
        }
    }

    /// Puts them in the places of a template.
    pub fn fill(&self, template: &str) -> String {
        template
            // Git on Windows may have changed the files that we are built from.
            .replace('\r', "")
            .replace("@ID@", &self.id.to_uppercase())
            .replace("@id@", &self.id)
            .replace("@target@", &self.target)
            // The last, because only this one can have anything in it.
            .replace("@name@", &self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_names_that_c_and_cmake_allow() {
        for (name, target, id) in [
            ("particles", "particles", "particles"),
            ("My Game 2", "my-game-2", "my_game_2"),
            ("  a -- b!", "a-b", "a_b"),
            ("3D", "program-3d", "program_3d"),
            ("test", "test-program", "test_program"),
            ("Math", "math-program", "math_program"),
            ("été", "t", "t"),
            ("游戏", "program", "program"),
        ] {
            let names = Names::of(name, Kind::Program);
            assert_eq!((names.target.as_str(), names.id.as_str()), (target, id));
        }
        assert_eq!(Names::of("string", Kind::Library).id, "string_library");
    }

    #[test]
    fn a_name_is_never_read_as_a_template() {
        let names = Names::of("a @id@", Kind::Program);
        assert_eq!(names.fill("@name@ @id@\r\n"), "a @id@ a_id\n");
    }
}
