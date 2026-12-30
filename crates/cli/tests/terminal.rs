//! Real programs, built and started as someone would in a terminal.

use std::fs;
use std::io::Write;
use std::process::{Command, Output, Stdio};

/// Every test has a folder of its own for the project, and one for what the app keeps.
struct Try {
    root: tempfile::TempDir,
}

impl Try {
    fn new(files: &[(&str, &str)]) -> Self {
        let root = tempfile::Builder::new().prefix("été ").tempdir().unwrap();
        for (name, text) in files {
            let path = root.path().join("my project").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let home = root.path().join("home");
        fs::create_dir_all(&home).unwrap();
        let settings = r#"{"appearance": {"language": "en"}}"#;
        fs::write(home.join("settings.json"), settings).unwrap();
        Self { root }
    }

    fn command(&self, inner: &str, words: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clover"));
        command
            .args(words)
            .current_dir(self.root.path().join("my project").join(inner))
            .env("CLOVER_NOTEBOOK_HOME", self.root.path().join("home"))
            .stdin(Stdio::null());
        command
    }

    fn run(&self, inner: &str, words: &[&str]) -> (Option<i32>, String, String) {
        said(self.command(inner, words).output().unwrap())
    }
}

fn said(output: Output) -> (Option<i32>, String, String) {
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().replace("\r\n", "\n");
    let code = output.status.code();
    (code, text(output.stdout), text(output.stderr))
}

const SQUARE: &str = "int square(int side) { return side * side; }\n";
const MAIN: &str = r#"#include <stdio.h>
int square(int side);
int main(int count, char **words) {
    int side = 0;
    if (scanf("%d", &side) != 1) side = 3;
    printf("%d", square(side));
    for (int i = 1; i < count; i++) printf(" [%s]", words[i]);
    printf("\n");
    return count;
}
"#;

#[test]
fn runs_a_file_with_its_other_files() {
    let project = Try::new(&[("src/main.c", MAIN), ("src/square.c", SQUARE)]);
    let mut command = project.command("", &["run", "src/main.c", "--", "a b", "--fast"]);
    let running = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut running = running.spawn().unwrap();
    running.stdin.take().unwrap().write_all(b"5\n").unwrap();
    let (code, output, errors) = said(running.wait_with_output().unwrap());
    // Nothing but the program writes to the usual output, and its code comes back.
    assert_eq!(output, "25 [a b] [--fast]\n", "{errors}");
    assert_eq!((code, errors.as_str()), (Some(3), ""));
}

#[test]
fn starts_a_program_as_the_project_says() {
    let file = r#"{ "programs": [
        { "name": "with input", "main": "src/main.c", "arguments": "one 'two three'", "input": "number.txt" },
        { "name": "other", "main": "src/main.c" }
    ] }"#;
    let project = Try::new(&[
        ("clover-project.json", file),
        ("number.txt", "4\n"),
        ("src/main.c", MAIN),
        ("src/square.c", SQUARE),
    ]);
    // Also from a folder inside of it.
    let (code, output, errors) = project.run("src", &["run", "with input"]);
    assert_eq!(output, "16 [one] [two three]\n", "{errors}");
    assert_eq!(code, Some(3));
    let (code, output, _) = project.run("", &["list"]);
    assert_eq!((code, output.as_str()), (Some(0), "with input\nother\n"));
    let (code, output, errors) = project.run("", &["run"]);
    assert_eq!((code, output.as_str()), (Some(1), ""));
    assert!(errors.ends_with("\n  other\n  with input\n"), "{errors}");
}

#[test]
fn says_where_mistakes_are() {
    let project = Try::new(&[("main.c", "int main(void) {\n    return missing;\n}\n")]);
    let (code, _, errors) = project.run("", &["build"]);
    assert_eq!(code, Some(1));
    assert!(errors.starts_with("main.c:2:12: error: "), "{errors}");
    let (code, _, errors) = project.run("", &["run", "gone.c"]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("gone.c"), "{errors}");
    assert_eq!(project.run("", &["bild"]).0, Some(2));
}

#[test]
fn measures_a_program() {
    let slow = r#"#include <stdio.h>
int main(void) {
    int size = 0;
    if (scanf("%d", &size) != 1) return 1;
    volatile int sum = 0;
    for (int i = 0; i < size * 1000; i++) sum += i % 7;
    return 0;
}
"#;
    let project = Try::new(&[("main.c", slow), ("main.inputs/small.in", "200\n")]);
    let (code, output, errors) = project.run("", &["time", "main.c", "--compare"]);
    assert_eq!(code, Some(0), "{errors}");
    let lines: Vec<_> = output.lines().collect();
    assert_eq!(lines.len(), 3, "{output}");
    assert!(lines[0].contains("runs, from ") && lines[1].starts_with("--fast: "));
    assert!(lines[2].contains("before"), "{output}");
    // Without its input it ends with 1, which says nothing about its speed.
    fs::remove_dir_all(project.root.path().join("my project/main.inputs")).unwrap();
    let (code, output, errors) = project.run("", &["time", "main.c"]);
    assert_eq!((code, output.as_str()), (Some(1), ""));
    assert!(errors.contains("Only a program that ends well"), "{errors}");
}

#[test]
fn runs_the_tasks_around_a_build() {
    let make = if cfg!(windows) {
        "echo int made = 7;> made.c"
    } else {
        "echo 'int made = 7;' > made.c"
    };
    let file = format!(
        r#"{{ "tasks": [
            {{ "name": "make", "command": "{make}", "when": "before-build" }},
            {{ "name": "after", "command": "exit 1", "when": "after-build" }}
        ] }}"#
    );
    let main = "extern int made;\nint main(void) { return made; }\n";
    let project = Try::new(&[("clover-project.json", &file), ("main.c", main)]);
    let (code, _, errors) = project.run("", &["run"]);
    // The file of the first was there in time, and the second stops what comes after it.
    assert_eq!(code, Some(1), "{errors}");
    assert!(errors.contains("“after” failed."), "{errors}");
    let path = project.root.path().join("my project/clover-project.json");
    fs::write(path, file.replace("exit 1", "exit 0")).unwrap();
    assert_eq!(project.run("", &["run"]).0, Some(7));
}

#[test]
fn builds_projects_of_cmake() {
    let cmake = Command::new("cmake").arg("--version").output();
    if cmake.is_err() && std::env::var_os("CI").is_none() {
        return;
    }
    let lists = "cmake_minimum_required(VERSION 3.20)\nproject(shapes C)\nadd_library(square src/square.c)\nadd_executable(shapes src/main.c)\ntarget_link_libraries(shapes square)\n";
    let project = Try::new(&[
        ("CMakeLists.txt", lists),
        ("src/main.c", MAIN),
        ("src/square.c", SQUARE),
        ("alone.c", "int main(void) { return 9; }\n"),
    ]);
    let (code, output, errors) = project.run("src", &["run", "--", "x"]);
    assert_eq!(output, "9 [x]\n", "{errors}");
    assert_eq!(code, Some(2));
    assert_eq!(project.run("", &["list"]).1, "shapes\n");
    assert_eq!(project.run("", &["build"]).0, Some(0));
    // A file that belongs to none of its programs is built without CMake.
    assert_eq!(project.run("src", &["run", "../alone.c"]).0, Some(9));
    let left = fs::read_dir(project.root.path().join("my project")).unwrap();
    assert_eq!(left.count(), 3);
}

#[test]
fn builds_projects_of_codeblocks() {
    let target = |title: &str, level: u8| {
        format!(
            r#"<Target title="{title}"><Option output="bin/{title}/shapes" /><Option type="1" />
            <Compiler><Add option="-DLEVEL={level}" /></Compiler></Target>"#
        )
    };
    let file = format!(
        r#"<CodeBlocks_project_file><Project><Option title="shapes" /><Build>{}{}</Build>
        <Compiler><Add directory="inner folder" /></Compiler>
        <Unit filename="main.c" /><Unit filename="inner folder\level.h" />
        </Project></CodeBlocks_project_file>"#,
        target("Debug", 2),
        target("Release", 7)
    );
    let project = Try::new(&[
        ("shapes.cbp", &file),
        (
            "main.c",
            "#include \"level.h\"\nint main(void) { return level; }\n",
        ),
        ("inner folder/level.h", "enum { level = LEVEL };\n"),
    ]);
    let (code, _, errors) = project.run("inner folder", &["run"]);
    assert_eq!(code, Some(2), "{errors}");
    assert_eq!(project.run("", &["run", "--fast", "shapes"]).0, Some(7));
    assert_eq!(project.run("", &["list"]).1, "shapes\n");
    assert_eq!(project.run("", &["build"]).0, Some(0));
}

const UNITY: &str = r#"#define TEST_ASSERT_EQUAL_INT(a, b) check(a, b, __LINE__)
#include <stdio.h>
int square(int side);
static int failed;
static void check(int wanted, int found, int line) {
    if (wanted == found) return;
    printf("tests/test_square.c:%d: expected %d, not %d\n", line, wanted, found);
    failed = 1;
}
int main(void) {
    TEST_ASSERT_EQUAL_INT(9, square(3));
    return failed;
}
"#;

#[test]
fn runs_tests_and_says_how_they_went() {
    let project = Try::new(&[
        ("src/square.c", SQUARE),
        ("src/main.c", MAIN),
        ("tests/test_square.c", UNITY),
        ("tests/test_other.c", "int main(void) { return 0; }\n"),
        ("vendor/test_theirs.c", "int main(void) { return 1; }\n"),
    ]);
    let (code, output, errors) = project.run("", &["test"]);
    assert_eq!(code, Some(0), "{output}{errors}");
    assert!(output.contains("\n2 passed ("), "{output}");
    // By a folder, a file and a part of a name.
    assert!(
        project
            .run("", &["test", "tests"])
            .1
            .contains("\n2 passed (")
    );
    let one = project.run("", &["test", "tests/test_square.c"]).1;
    assert!(one.contains("\n1 passed ("), "{one}");
    let one = project.run("", &["test", "other"]).1;
    assert!(one.contains("\n1 passed ("), "{one}");
    let (code, _, errors) = project.run("", &["test", "nothing like it"]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("nothing like it"), "{errors}");

    let square = project.root.path().join("my project/src/square.c");
    fs::write(square, SQUARE.replace('*', "+")).unwrap();
    let (code, output, _) = project.run("", &["test"]);
    assert_eq!(code, Some(1));
    assert!(output.contains("expected 9, not 6"), "{output}");
    assert!(output.contains("\n1 failed, 1 passed ("), "{output}");
}

const SUM: &str = r#"#include <stdio.h>
#include <stdlib.h>
int main(int count, char **words) {
    int factor = count > 1 ? atoi(words[1]) : 1, sum = 0, next;
    while (scanf("%d", &next) == 1) sum += next;
    if (sum == 13) for (;;) printf("again and again\n");
    if (sum == 99) abort();
    fprintf(stderr, "summed up\n");
    printf("Sum:\n%d\n", sum * factor);
    return sum < 0;
}
"#;

#[test]
fn tries_a_program_with_inputs() {
    let project = Try::new(&[
        ("src/sum.c", SUM),
        ("src/sum.inputs/small.in", "1 2\r\n3"),
        ("src/sum.inputs/small.out", "Sum:\r\n6"),
        ("src/sum.inputs/nothing.out", "Sum:\n0\n\n"),
        ("src/sum.inputs/twice.in", "4"),
        ("src/sum.inputs/twice.args", "2"),
        ("src/sum.inputs/twice.out", "Sum:\n8\n"),
        // The number at its end says something, but the output is right.
        ("src/sum.inputs/less.in", "-1"),
        ("src/sum.inputs/less.out", "Sum:\n-1\n"),
    ]);
    let (code, output, errors) = project.run("", &["test"]);
    assert_eq!(code, Some(0), "{output}{errors}");
    assert!(output.contains("\n4 passed ("), "{output}");
    let one = project.run("", &["test", "twice"]).1;
    assert!(one.contains("\n1 passed ("), "{one}");
    let own = project.run("", &["test", "src/sum.c"]).1;
    assert!(own.contains("\n4 passed ("), "{own}");

    let folder = project.root.path().join("my project/src/sum.inputs");
    fs::write(folder.join("small.out"), "Sum:\n7\n").unwrap();
    fs::write(folder.join("endless.in"), "13").unwrap();
    fs::write(folder.join("crash.in"), "99").unwrap();
    fs::write(folder.join("new.in"), "7").unwrap();
    // Nobody said what it has to print, so only its end counts.
    fs::write(folder.join("less.in"), "-2").unwrap();
    fs::remove_file(folder.join("less.out")).unwrap();
    let (code, output, _) = project.run("", &["test"]);
    assert_eq!(code, Some(1));
    assert!(
        output.contains("small.out:2: error: Expected: 7"),
        "{output}"
    );
    assert!(output.contains("without end"), "{output}");
    assert!(
        output.contains("\n4 failed, 2 passed, 1 skipped ("),
        "{output}"
    );
}

#[test]
fn runs_the_tests_that_cmake_lists() {
    let cmake = Command::new("cmake").arg("--version").output();
    if cmake.is_err() && std::env::var_os("CI").is_none() {
        return;
    }
    let lists = "cmake_minimum_required(VERSION 3.20)\nproject(shapes C)\nenable_testing()\nadd_executable(tool tool.c)\nadd_test(NAME fine COMMAND tool)\nadd_test(NAME wrong COMMAND tool 1)\n";
    let tool = "int main(int count, char **words) { (void)words; return count - 1; }\n";
    let project = Try::new(&[("CMakeLists.txt", lists), ("tool.c", tool)]);
    let (code, output, errors) = project.run("", &["test"]);
    assert_eq!(code, Some(1), "{output}{errors}");
    assert!(output.contains("✓ fine\n"), "{output}");
    assert!(output.contains("✗ wrong"), "{output}");
    assert!(output.contains("\n1 failed, 1 passed ("), "{output}");
    let (code, output, _) = project.run("", &["test", "fine"]);
    assert_eq!(code, Some(0), "{output}");
    assert!(output.contains("\n1 passed ("), "{output}");
}

#[test]
fn runs_a_notebook() {
    let cell = |kind: &str, source: &str| {
        let source = source
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n");
        format!(r#"{{"kind": "{kind}", "source": "{source}"}}"#)
    };
    let notebook = |cells: &[String]| {
        let cells = cells.join(", ");
        format!(r#"{{"format": "clover-c-notebook", "version": 1, "cells": [{cells}]}}"#)
    };
    let good = notebook(&[
        cell("markdown", "# Squares"),
        cell("declarations", "#include \"list.h\"\nint square(int side);"),
        cell(
            "code",
            "int side = 0;\nscanf(\"%d\", &side);\nprintf(\"%d\\n\", square(side));",
        ),
        cell("code", "printf(\"%d\\n\", side + ONE);"),
    ]);
    let bad = notebook(&[cell("code", "int a = 1;"), cell("code", "return b;")]);
    let left = notebook(&[cell(
        "code",
        "#include <stdlib.h>\nprintf(\"x\\n\");\nexit(7);",
    )]);
    let place = Try::new(&[
        ("notes/good.ccnb", &good),
        ("notes/list.h", "#define ONE 1\n"),
        ("square.c", SQUARE),
        ("bad.ccnb", &bad),
        ("left.ccnb", &left),
    ]);
    let mut command = place.command("", &["run", "notes/good.ccnb"]);
    let mut program = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    program.stdin.take().unwrap().write_all(b"5\n").unwrap();
    let (code, output, errors) = said(program.wait_with_output().unwrap());
    assert_eq!((code, output.as_str()), (Some(0), "25\n6\n"), "{errors}");

    let (code, output, errors) = place.run("", &["run", "bad.ccnb"]);
    assert_eq!((code, output.as_str()), (Some(1), ""));
    assert!(errors.contains("cell-2.c:1:8: error: "), "{errors}");
    assert_eq!(place.run("", &["run", "left.ccnb"]).0, Some(7));
    let (code, output, _) = place.run("", &["build", "left.ccnb"]);
    assert_eq!((code, output.as_str()), (Some(0), ""));
}
