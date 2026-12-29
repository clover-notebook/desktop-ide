//! Writes the CMakeLists.txt of a new project.

use std::fmt::Write;

use clover_libraries::recipe;

use crate::names::Names;
use crate::{Kind, Wish};

/// The number of a standard, such as 17 of `gnu17`.
fn number(id: &str) -> &str {
    id.trim_start_matches(|letter: char| !letter.is_ascii_digit())
}

/// The number, raised to what the code needs.
fn at_least<'a>(id: &'a str, lowest: &'a str) -> &'a str {
    let number = number(id);
    let is_old = |number: &str| number.starts_with('9');
    // Years of two digits: 98 came before 11.
    let is_older = match (is_old(number), is_old(lowest)) {
        (true, false) => true,
        (false, true) => false,
        _ => number < lowest,
    };
    if is_older { lowest } else { number }
}

/// Where CMake gets a library: the same version that the app would build.
fn download(id: &str) -> String {
    let Some(library) = recipe::find(id) else {
        return String::new();
    };
    let (repository, commit) = (&library.source.repository, &library.source.commit);
    format!(
        "# {} {}\nFetchContent_Declare({id} URL https://github.com/{repository}/archive/{commit}.tar.gz)\n",
        library.name, library.version
    )
}

const RAYLIB: &str = "\
FetchContent_MakeAvailable(raylib)
";

/// Dear ImGui has no CMake files of its own.
const IMGUI: &str = "\
set(GLFW_BUILD_WAYLAND OFF CACHE BOOL \"\" FORCE)
set(GLFW_INSTALL OFF CACHE BOOL \"\" FORCE)
FetchContent_MakeAvailable(glfw imgui)
find_package(OpenGL REQUIRED)

add_library(imgui STATIC
    ${imgui_SOURCE_DIR}/imgui.cpp
    ${imgui_SOURCE_DIR}/imgui_demo.cpp
    ${imgui_SOURCE_DIR}/imgui_draw.cpp
    ${imgui_SOURCE_DIR}/imgui_tables.cpp
    ${imgui_SOURCE_DIR}/imgui_widgets.cpp
    ${imgui_SOURCE_DIR}/backends/imgui_impl_glfw.cpp
    ${imgui_SOURCE_DIR}/backends/imgui_impl_opengl3.cpp
    ${imgui_SOURCE_DIR}/misc/cpp/imgui_stdlib.cpp
)
target_include_directories(imgui SYSTEM PUBLIC
    ${imgui_SOURCE_DIR}
    ${imgui_SOURCE_DIR}/backends
    ${imgui_SOURCE_DIR}/misc/cpp
)
target_link_libraries(imgui PUBLIC glfw OpenGL::GL ${CMAKE_DL_LIBS})
";

/// `files` are the paths of the project.
pub fn lists(wish: &Wish, names: &Names, files: &[&str]) -> String {
    let is_cpp = wish.is_cpp();
    let target = &names.target;
    let is_library = wish.kind == Kind::Library;
    let ending = if is_cpp { ".cpp" } else { ".c" };
    let sources = |folder: &str| -> Vec<&str> {
        let here = files.iter().copied();
        here.filter(|path| path.starts_with(folder) && path.ends_with(ending))
            .collect()
    };
    let (language, standard) = if is_cpp {
        ("CXX", at_least(wish.cpp_standard.id(), "11"))
    } else {
        let lowest = if wish.kind == Kind::Game { "99" } else { "90" };
        ("C", at_least(wish.c_standard.id(), lowest))
    };
    let languages = match (is_cpp, wish.kind) {
        // Their libraries are written in C.
        (true, Kind::Game | Kind::App) => "C CXX",
        _ => language,
    };
    // The first version that knows the standard, with the behavior of newer ones.
    let version = if standard == "26" { "3.25" } else { "3.21" };
    let mut text = format!(
        "cmake_minimum_required(VERSION {version}...4.0)\nproject({target} LANGUAGES {languages})\n\n"
    );
    let kit = match wish.kind {
        Kind::Game => Some(download("raylib") + RAYLIB),
        Kind::App => Some(download("glfw") + &download("imgui") + IMGUI),
        _ => None,
    };
    if let Some(kit) = kit {
        text += "# Downloaded once, at the first build.\ninclude(FetchContent)\n";
        text += &kit;
        text += "\n";
    }
    let uses = match wish.kind {
        Kind::Game => Some("raylib"),
        Kind::App => Some("imgui"),
        _ => None,
    };
    let _ = write!(
        text,
        "set(CMAKE_{language}_STANDARD {standard})\nset(CMAKE_{language}_STANDARD_REQUIRED ON)\n"
    );
    let id = if is_cpp {
        wish.cpp_standard.id()
    } else {
        wish.c_standard.id()
    };
    if !id.starts_with("gnu") {
        // CMake allows them unless someone says no.
        let _ = writeln!(text, "set(CMAKE_{language}_EXTENSIONS OFF)");
    }
    text += "\n";
    // Visual Studio would read the files in the old encoding of the computer.
    text += "if(MSVC)\n    add_compile_options(/utf-8)\nendif()\n\n";
    let mut program = |name: &str, files: &[&str], uses: Option<&str>| {
        let _ = writeln!(
            text,
            "add_executable({name}\n    {}\n)",
            files.join("\n    ")
        );
        if let Some(uses) = uses {
            let _ = writeln!(text, "target_link_libraries({name} PRIVATE {uses})");
        }
    };
    if !is_library {
        program(target, &sources("src/"), uses);
    }
    let examples = sources("examples/");
    let mut tests = sources("tests/");
    if is_library {
        let code = sources("src/").join("\n    ");
        let _ = write!(
            text,
            "add_library({target}\n    {code}\n)\ntarget_include_directories({target} PUBLIC include)\n"
        );
        let mut inside = String::new();
        if !examples.is_empty() {
            let _ = write!(
                inside,
                "    add_executable(example {})\n    target_link_libraries(example PRIVATE {target})\n",
                examples.join(" ")
            );
        }
        if !tests.is_empty() {
            if !inside.is_empty() {
                inside += "\n";
            }
            let _ = write!(
                inside,
                "    enable_testing()\n    add_executable(tests {})\n    target_link_libraries(tests PRIVATE {target})\n    add_test(NAME tests COMMAND tests)\n",
                tests.join(" ")
            );
        }
        if !inside.is_empty() {
            let _ = write!(
                text,
                "\n# Not for the projects that only use the library.\nif(PROJECT_IS_TOP_LEVEL)\n{inside}endif()\n"
            );
        }
    } else if !tests.is_empty() {
        // Everything but what opens the window or has the other main.
        let is_testable = |path: &&str| !path.contains("/main.") && !path.contains("/window.");
        tests.extend(sources("src/").into_iter().filter(is_testable));
        text += "\nenable_testing()\n";
        let _ = writeln!(
            text,
            "add_executable(tests\n    {}\n)",
            tests.join("\n    ")
        );
        // Its tasks know nothing of a window.
        if wish.kind == Kind::Game && wish.has_example {
            text += "target_link_libraries(tests PRIVATE raylib)\n";
        }
        text += "add_test(NAME tests COMMAND tests)\n";
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_standard_is_never_older_than_the_code() {
        assert_eq!(at_least("c++98", "11"), "11");
        assert_eq!(at_least("gnu++26", "11"), "26");
        assert_eq!(at_least("c90", "99"), "99");
        assert_eq!(at_least("c90", "90"), "90");
        assert_eq!(at_least("gnu17", "99"), "17");
    }
}
