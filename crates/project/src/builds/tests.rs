use std::fs;
use std::path::PathBuf;

use super::*;

struct Project {
    folder: tempfile::TempDir,
    files: Vec<PathBuf>,
    change: Move,
}

/// A project in which something moved.
fn moved(files: &[&str], from: &str, to: &str) -> Project {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name);
    for file in files {
        fs::create_dir_all(path(file).parent().unwrap()).unwrap();
        fs::write(path(file), "").unwrap();
    }
    let change = Move {
        from: path(from),
        to: path(to),
        before: Vec::new(),
        after: Vec::new(),
    };
    fs::create_dir_all(change.to.parent().unwrap()).unwrap();
    fs::rename(&change.from, &change.to).unwrap();
    Project {
        files: files.iter().map(|file| path(file)).collect(),
        change,
        folder,
    }
}

impl Project {
    fn repair(&self, file: &str, source: &str) -> Repaired {
        let root = self.folder.path();
        repair(&self.change, root, &self.files, &root.join(file), source)
    }

    fn becomes(&self, file: &str, source: &str, new: &str) {
        let repaired = self.repair(file, source);
        assert_eq!(repaired.text.as_deref().unwrap_or(source), new);
        assert!(!repaired.unclear, "{source}");
    }
}

#[test]
fn follows_a_source_in_cmake() {
    let project = moved(
        &[
            "CMakeLists.txt",
            "src/list.c",
            "src/list.h",
            "src/main.c",
            "list/a.c",
        ],
        "src/list.c",
        "src/chain.c",
    );
    project.becomes(
        "CMakeLists.txt",
        "# src/list.c\r\nadd_executable(list src/main.c\r\n  src/list.c src/list.h) # list.c\r\n",
        "# src/list.c\r\nadd_executable(list src/main.c\r\n  src/chain.c src/list.h) # list.c\r\n",
    );
    for (before, after) in [
        (
            "${CMAKE_CURRENT_SOURCE_DIR}/src/list.c",
            "${CMAKE_CURRENT_SOURCE_DIR}/src/chain.c",
        ),
        (
            "\"${PROJECT_SOURCE_DIR}/src/list.c\"",
            "\"${PROJECT_SOURCE_DIR}/src/chain.c\"",
        ),
        ("\"src/main.c;src/list.c\"", "\"src/main.c;src/chain.c\""),
        (
            "$<$<CONFIG:Debug>:src/list.c>",
            "$<$<CONFIG:Debug>:src/chain.c>",
        ),
        ("./src/list.c", "./src/chain.c"),
        // The build makes this one.
        (
            "${CMAKE_CURRENT_BINARY_DIR}/src/list.c",
            "${CMAKE_CURRENT_BINARY_DIR}/src/list.c",
        ),
        (
            "https://example.org/src/list.c",
            "https://example.org/src/list.c",
        ),
    ] {
        project.becomes(
            "CMakeLists.txt",
            &format!("target_sources(app PRIVATE {before})"),
            &format!("target_sources(app PRIVATE {after})"),
        );
    }
}

#[test]
fn follows_variables_with_one_value() {
    let project = moved(
        &["CMakeLists.txt", "src/list.c"],
        "src/list.c",
        "lib/chain.c",
    );
    project.becomes(
        "CMakeLists.txt",
        "set(SOURCES_AT ${CMAKE_SOURCE_DIR}/src)\nadd_library(a ${SOURCES_AT}/list.c)\n",
        "set(SOURCES_AT ${CMAKE_SOURCE_DIR}/src)\nadd_library(a ${SOURCES_AT}/../lib/chain.c)\n",
    );
    project.becomes(
        "Makefile",
        "SRC := src\nBUILD = build\napp: $(SRC)/list.c $(BUILD)/list.c\n",
        "SRC := src\nBUILD = build\napp: $(SRC)/../lib/chain.c $(BUILD)/list.c\n",
    );
    // Nobody can tell what this one holds.
    let repaired = project.repair("CMakeLists.txt", "add_library(a ${WHERE}/list.c)\n");
    assert_eq!(
        repaired,
        Repaired {
            text: None,
            unclear: true
        }
    );
}

#[test]
fn follows_a_folder() {
    let files = [
        "CMakeLists.txt",
        "engine/CMakeLists.txt",
        "engine/include/e.h",
        "engine/a.c",
    ];
    let project = moved(&files, "engine", "parts/motor");
    project.becomes(
        "CMakeLists.txt",
        "project(engine)\nadd_subdirectory(engine)\nadd_subdirectory(engine/ out)\n\
         target_include_directories(engine PUBLIC engine/include engine)\n\
         target_link_libraries(app engine)\nfile(GLOB ALL engine/*.c)\n",
        "project(engine)\nadd_subdirectory(parts/motor)\nadd_subdirectory(parts/motor/ out)\n\
         target_include_directories(engine PUBLIC parts/motor/include parts/motor)\n\
         target_link_libraries(app engine)\nfile(GLOB ALL parts/motor/*.c)\n",
    );
    // Its own file moved with everything that it names.
    project.becomes(
        "parts/motor/CMakeLists.txt",
        "add_library(engine a.c)\ntarget_include_directories(engine PUBLIC include)\n",
        "add_library(engine a.c)\ntarget_include_directories(engine PUBLIC include)\n",
    );
    project.becomes(
        "parts/motor/CMakeLists.txt",
        "include(../CMakeLists.txt)\n",
        "include(../../CMakeLists.txt)\n",
    );
    project.becomes(
        "Makefile",
        "CFLAGS = -Iengine/include -Iengine \"-Lengine\"\nDIRS = engine\nNAME = engine\n\
         SRC = $(wildcard engine/*.c)\nOBJ = $(patsubst engine/%.c,build/%.o,$(SRC))\n\
         engine:\n\tcd engine && $(MAKE) -C engine all\n",
        "CFLAGS = -Iparts/motor/include -Iparts/motor \"-Lparts/motor\"\nDIRS = parts/motor\nNAME = engine\n\
         SRC = $(wildcard parts/motor/*.c)\nOBJ = $(patsubst parts/motor/%.c,build/%.o,$(SRC))\n\
         engine:\n\tcd parts/motor && $(MAKE) -C parts/motor all\n",
    );
    project.becomes(
        "Makefile",
        "E = engine\nall: $(E)/a.c \\\n  engine/a.c\n",
        "E = parts/motor\nall: $(E)/a.c \\\n  parts/motor/a.c\n",
    );
    project.becomes(
        "meson.build",
        "project('engine', 'c')\nsubdir('engine')\ninc = include_directories('engine/include')\n\
         executable('engine', ['engine/a.c'], include_directories: inc)\n",
        "project('engine', 'c')\nsubdir('parts/motor')\ninc = include_directories('parts/motor/include')\n\
         executable('engine', ['parts/motor/a.c'], include_directories: inc)\n",
    );
}

#[test]
fn follows_objects_in_makefiles() {
    let files = ["Makefile", "src/list.c", "src/main.c", "tool.c"];
    let project = moved(&files, "src/list.c", "src/chain.c");
    project.becomes(
        "Makefile",
        "VPATH = src\nOBJS = main.o list.o \\\n\tlist.o\nlist: $(OBJS) build/list.o build/src/list.o\n\
         list.o: list.c list.h\n$(OUT)/list.o: src/list.c\n\t$(CC) -c $< -o $@ # list.c\n-include list.d\n",
        "VPATH = src\nOBJS = main.o chain.o \\\n\tchain.o\nlist: $(OBJS) build/chain.o build/src/chain.o\n\
         chain.o: chain.c list.h\n$(OUT)/chain.o: src/chain.c\n\t$(CC) -c $< -o $@ # list.c\n-include chain.d\n",
    );
    let project = moved(&files, "tool.c", "src/tool.cpp");
    project.becomes(
        "Makefile",
        "tool: tool.o out/tool.o\ntool.o: tool.c\n",
        "tool: src/tool.o out/tool.o\nsrc/tool.o: src/tool.cpp\n",
    );
}

#[test]
fn says_when_a_name_can_mean_several_files() {
    let files = ["Makefile", "a/list.c", "b/list.c", "c/main.c"];
    let project = moved(&files, "a/list.c", "a/chain.c");
    let source = "VPATH = a:b\napp: list.c main.c\n";
    assert_eq!(
        project.repair("Makefile", source),
        Repaired {
            text: None,
            unclear: true
        }
    );
    let objects = project.repair("Makefile", "app: build/list.o build/main.o\n");
    assert!(objects.unclear && objects.text.is_none());
    // The other one is meant for sure.
    project.becomes("b/Makefile", "app: list.c\n", "app: list.c\n");
    // The folder that make searches doesn't have it anymore.
    let project = moved(&files, "c/main.c", "b/main.c");
    assert_eq!(
        project.repair("Makefile", source),
        Repaired {
            text: None,
            unclear: true
        }
    );
}

#[test]
fn follows_the_build_file_itself() {
    let files = ["Makefile", "src/a.c", "src/inc/a.h"];
    let project = moved(&files, "Makefile", "build/linux/Makefile");
    project.becomes(
        "build/linux/Makefile",
        "SRC = src\nCFLAGS = -Isrc/inc -I. -O2\napp: src/a.c $(SRC)/a.c ./src/a.c\n",
        "SRC = ../../src\nCFLAGS = -I../../src/inc -I../.. -O2\napp: ../../src/a.c $(SRC)/a.c ../../src/a.c\n",
    );
}

#[test]
fn keeps_names_with_spaces_in_one_piece() {
    let files = ["CMakeLists.txt", "list.c", "my list.c"];
    let project = moved(&files, "list.c", "new list.c");
    project.becomes(
        "CMakeLists.txt",
        "add_executable(app list.c \"list.c\" ${CMAKE_SOURCE_DIR}/list.c)",
        "add_executable(app \"new list.c\" \"new list.c\" \"${CMAKE_SOURCE_DIR}/new list.c\")",
    );
    project.becomes(
        "Makefile",
        "app: list.c \"list.c\"\n",
        "app: new\\ list.c \"new list.c\"\n",
    );

    let project = moved(&files, "my list.c", "it's.c");
    project.becomes(
        "CMakeLists.txt",
        "add_executable(a \"my list.c\" my\\ list.c)",
        "add_executable(a \"it's.c\" it's.c)",
    );
    project.becomes(
        "Makefile",
        "app: my\\ list.c\n\techo don't\n",
        "app: it's.c\n\techo don't\n",
    );
    project.becomes(
        "meson.build",
        "executable('a', 'my list.c')",
        "executable('a', 'it\\'s.c')",
    );
}

#[test]
fn follows_cmake_files_that_are_included_by_name() {
    let files = ["CMakeLists.txt", "cmake/tools.cmake", "cmake/deep/x.cmake"];
    let project = moved(&files, "cmake/tools.cmake", "cmake/helpers.cmake");
    project.becomes(
        "CMakeLists.txt",
        "include(tools)\ninclude(cmake/tools.cmake)\nmessage(tools)\n",
        "include(helpers)\ninclude(cmake/helpers.cmake)\nmessage(tools)\n",
    );
    // A file of its own folder names things from the folder of the project too.
    project.becomes(
        "cmake/deep/x.cmake",
        "include(cmake/tools.cmake)",
        "include(cmake/helpers.cmake)",
    );
}

#[test]
fn keeps_the_slashes_of_windows() {
    let project = moved(&["Makefile", "src/list.c"], "src/list.c", "src/chain.c");
    project.becomes(
        "Makefile",
        "app: src\\list.c src\\list.o\n",
        "app: src\\chain.c src\\chain.o\n",
    );
}

#[test]
fn reads_anything_without_failing() {
    let project = moved(&["Makefile", "src/é.c"], "src/é.c", "src/ü.c");
    let source = "é$(é $\n\\\n\"é' ${ -I$(X) $(é)é \\é #é\n\t'src/é.c' é.o $ é\\";
    for name in ["Makefile", "CMakeLists.txt", "meson.build"] {
        for (at, _) in source.char_indices() {
            project.repair(name, &source[at..]);
            project.repair(name, &source[..at]);
        }
    }
}
