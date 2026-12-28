//! What the name of a project becomes where only some letters are allowed.

use crate::Kind;

/// Words of C and C++, and names of standard headers, which would be found first.
const TAKEN: &[&str] = &[
    "alignas",
    "alignof",
    "and",
    "asm",
    "assert",
    "auto",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "class",
    "complex",
    "concept",
    "const",
    "constexpr",
    "continue",
    "ctype",
    "decltype",
    "default",
    "delete",
    "do",
    "double",
    "else",
    "enum",
    "errno",
    "explicit",
    "export",
    "extern",
    "false",
    "fenv",
    "float",
    "for",
    "friend",
    "goto",
    "if",
    "inline",
    "int",
    "inttypes",
    "iso646",
    "limits",
    "locale",
    "long",
    "main",
    "math",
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
    "requires",
    "restrict",
    "return",
    "setjmp",
    "short",
    "signal",
    "signed",
    "sizeof",
    "static",
    "std",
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
    "struct",
    "switch",
    "template",
    "tgmath",
    "this",
    "threads",
    "throw",
    "time",
    "true",
    "try",
    "typedef",
    "typeof",
    "typename",
    "uchar",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "wchar",
    "wctype",
    "while",
    "xor",
];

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
        if TARGETS.contains(&words.as_str()) || TAKEN.contains(&words.as_str()) {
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
