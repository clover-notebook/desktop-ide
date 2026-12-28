//! Which files each kind of project has. Paths can have the same marks as texts.

use crate::Kind;

type Set = &'static [(&'static str, &'static str)];

macro_rules! set {
    ($($path:literal from $template:literal),+ $(,)?) => {
        &[$(($path, include_str!(concat!("../files/", $template)))),+]
    };
}

/// The code and an example of what to do with it. The first file is the one to open.
pub fn code(kind: Kind, is_cpp: bool, has_example: bool) -> Set {
    match (kind, is_cpp, has_example) {
        (Kind::Program, false, true) => set![
            "src/main.c" from "program/c/main.c",
            "src/words.h" from "program/c/words.h",
            "src/words.c" from "program/c/words.c",
        ],
        (Kind::Program, true, true) => set![
            "src/main.cpp" from "program/cpp/main.cpp",
            "src/words.hpp" from "program/cpp/words.hpp",
            "src/words.cpp" from "program/cpp/words.cpp",
        ],
        (Kind::Program, false, false) => set!["src/main.c" from "program/c/plain.c"],
        (Kind::Program, true, false) => set!["src/main.cpp" from "program/cpp/plain.cpp"],
        (Kind::Game, false, true) => set![
            "src/main.c" from "game/c/main.c",
            "src/ball.h" from "game/c/ball.h",
            "src/ball.c" from "game/c/ball.c",
        ],
        (Kind::Game, true, true) => set![
            "src/main.cpp" from "game/cpp/main.cpp",
            "src/ball.hpp" from "game/cpp/ball.hpp",
            "src/ball.cpp" from "game/cpp/ball.cpp",
        ],
        (Kind::Game, false, false) => set!["src/main.c" from "game/c/plain.c"],
        (Kind::Game, true, false) => set!["src/main.cpp" from "game/cpp/plain.cpp"],
        (Kind::App, _, true) => set![
            "src/main.cpp" from "app/main.cpp",
            "src/tasks.hpp" from "app/tasks.hpp",
            "src/tasks.cpp" from "app/tasks.cpp",
            "src/window.hpp" from "app/window.hpp",
            "src/window.cpp" from "app/window.cpp",
        ],
        (Kind::App, _, false) => set![
            "src/main.cpp" from "app/plain.cpp",
            "src/window.hpp" from "app/window.hpp",
            "src/window.cpp" from "app/window.cpp",
        ],
        (Kind::Library, false, true) => set![
            "src/@id@.c" from "library/c/library.c",
            "include/@id@.h" from "library/c/library.h",
            "examples/example.c" from "library/c/example.c",
        ],
        (Kind::Library, true, true) => set![
            "src/@id@.cpp" from "library/cpp/library.cpp",
            "include/@id@.hpp" from "library/cpp/library.hpp",
            "examples/example.cpp" from "library/cpp/example.cpp",
        ],
        (Kind::Library, false, false) => set![
            "src/@id@.c" from "library/c/library.c",
            "include/@id@.h" from "library/c/library.h",
        ],
        (Kind::Library, true, false) => set![
            "src/@id@.cpp" from "library/cpp/library.cpp",
            "include/@id@.hpp" from "library/cpp/library.hpp",
        ],
        (Kind::Notebook, ..) => &[],
    }
}

pub fn tests(kind: Kind, is_cpp: bool, has_example: bool) -> Set {
    match (kind, is_cpp, has_example) {
        (Kind::Notebook, ..) => &[],
        (Kind::Library, false, _) => set![
            "tests/test.c" from "library/c/test.c",
            "tests/check.h" from "check.h",
        ],
        (Kind::Library, true, _) => set![
            "tests/test.cpp" from "library/cpp/test.cpp",
            "tests/check.h" from "check.h",
        ],
        (Kind::Program, false, true) => set![
            "tests/test.c" from "program/c/test.c",
            "tests/check.h" from "check.h",
        ],
        (Kind::Program, true, true) => set![
            "tests/test.cpp" from "program/cpp/test.cpp",
            "tests/check.h" from "check.h",
        ],
        (Kind::Game, false, true) => set![
            "tests/test.c" from "game/c/test.c",
            "tests/check.h" from "check.h",
        ],
        (Kind::Game, true, true) => set![
            "tests/test.cpp" from "game/cpp/test.cpp",
            "tests/check.h" from "check.h",
        ],
        (Kind::App, _, true) => set![
            "tests/test.cpp" from "app/test.cpp",
            "tests/check.h" from "check.h",
        ],
        (_, false, false) => set![
            "tests/test.c" from "plain-test.c",
            "tests/check.h" from "check.h",
        ],
        (_, true, false) => set![
            "tests/test.cpp" from "plain-test.cpp",
            "tests/check.h" from "check.h",
        ],
    }
}
