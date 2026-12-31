//! Builds real programs and changes their numbers while they run.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

use clover_live::{Board, Build, Literal, SOURCE, VARIABLE};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, Family, find_all};
use clover_toolchain::options::Options;
use clover_toolchain::part;

fn clang() -> Option<Compiler> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let included = PathBuf::from(included);
    let mut all = find_all(&included, Path::new("")).into_iter();
    all.find(|it| it.family == Family::Clang && !it.boxed && it.wsl.is_none())
}

fn built(compiler: &Compiler, folder: &Path, main: &str) -> (Build, PathBuf) {
    let main = folder.join(main);
    let files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|it| it.unwrap().path())
        .filter(|path| path.is_file())
        .collect();
    let output = folder.join("out");
    let mut live = Build::new(files.iter().map(PathBuf::as_path), &output.join("live"));
    let part = part::object(compiler, &output, "live", SOURCE, &[]).unwrap();
    for _ in 0..12 {
        let options = Options {
            extra: live.write().unwrap(),
            live: Some(part.clone()),
            ..Options::default()
        };
        let outcome = build(&Request {
            compiler,
            options: &options,
            main: &main,
            files: &files,
            folder,
            output: &output,
            stop: &AtomicBool::new(false),
        });
        match outcome.unwrap() {
            Outcome::Built { program, .. } => return (live, program),
            Outcome::Failed { problems, details } => {
                println!("{problems:?} {details}");
                assert!(live.give_up(&problems), "nothing left");
            }
            other => panic!("{other:?}"),
        }
    }
    panic!("never built");
}

/// Reads one line, then changes a number and asks for another line.
#[test]
fn changes_a_program_while_it_runs() {
    let Some(compiler) = clang() else { return };
    let folder = tempfile::Builder::new()
        .prefix("é live ")
        .tempdir()
        .unwrap();
    let folder = folder.path().canonicalize().unwrap();
    std::fs::write(
        folder.join("main.c"),
        r#"#include <stdio.h>
#include "speed.h"
#define SIZE 4
#define GRAVITY 9.5f
static const float WIND = 2;
static const int LINES = 3;
int table[LINES + SIZE];

int main(void) {
    switch (getchar()) { case SIZE: return 5; }
    do {
        int local[SIZE] = {0};
        printf("%d %.2f %.2f %.2f %d %d\n", 12 - 5, GRAVITY, WIND, speed(), __LINE__,
               (int)(sizeof table / sizeof *table) + local[0]);
        fflush(stdout);
    } while (getchar() != EOF);
}
"#,
    )
    .unwrap();
    std::fs::write(folder.join("speed.h"), "float speed(void);\n").unwrap();
    std::fs::write(
        folder.join("speed.c"),
        "#include \"speed.h\"\nfloat speed(void) { return 0.25f * 2; }\n",
    )
    .unwrap();
    let (live, program) = built(&compiler, &folder, "main.c");
    let slot = |file: &str, text: &str| {
        let source = live.sources.iter().find(|it| it.path.ends_with(file));
        let source = source.unwrap();
        let mut all = source.numbers.iter();
        all.find(|(_, number)| &source.text[number.range.clone()] == text)
            .map(|(slot, number)| (*slot, number.literal.kind))
    };
    // The compiler needs these two.
    assert_eq!(slot("main.c", "4"), None);
    assert_eq!(slot("main.c", "3"), None);

    let mut board = Board::new(&folder, &live.values).unwrap();
    let mut running = Command::new(&program)
        .env(VARIABLE, board.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = running.stdin.take().unwrap();
    let mut output = BufReader::new(running.stdout.take().unwrap());
    let mut line = || {
        input.write_all(b"x").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        line.trim_end().to_owned()
    };
    assert_eq!(line(), "7 9.50 2.00 0.50 13 7");
    for (file, text, new) in [
        ("main.c", "5", "-5"),
        ("main.c", "9.5f", "-1.25f"),
        ("main.c", "2", "8"),
        ("speed.c", "0.25f", "3.f"),
    ] {
        let (slot, kind) = slot(file, text).unwrap();
        let value = Literal::read(new).unwrap().for_kind(kind).unwrap();
        board.set(slot, value).unwrap();
    }
    assert_eq!(line(), "17 -1.25 8.00 6.00 13 7");
    drop(line);
    drop(input);
    assert!(running.wait().unwrap().success());
    // Without the app, it is an ordinary program.
    let alone = Command::new(&program)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&alone.stdout).trim_end(),
        "7 9.50 2.00 0.50 13 7"
    );
}

#[test]
fn builds_cpp_that_needs_some_numbers_early() {
    let Some(compiler) = clang() else { return };
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().canonicalize().unwrap();
    std::fs::write(
        folder.join("main.cpp"),
        r#"#include <algorithm>
#include <array>
#include <cstdio>
struct Color { unsigned char r, g, b, a; };
struct Ball {
    float speed = 3.5f;
    int *next = 0;
};
constexpr int count = 3;
constexpr double ratio = 0.5;
static_assert(count == 3);
template <int N> int twice() { return N * 2; }
int main() {
    const int size = 6;
    std::array<int, count> all{1, 2, 3};
    int more[size] = {4};
    Color color{255, 20, 30, 40};
    Ball ball;
    auto biggest = std::max(4, all[1]);
    int *nothing = nullptr;
    nothing = 0;
    std::printf("%d %d %d %.1f %d %.2f\n", twice<4>(), color.r, more[0], ball.speed, biggest,
                ratio * 3);
    return nothing != nullptr;
}
"#,
    )
    .unwrap();
    let (live, program) = built(&compiler, &folder, "main.cpp");
    let left: Vec<_> = live.sources[0]
        .numbers
        .iter()
        .map(|(_, number)| &live.sources[0].text[number.range.clone()])
        .collect();
    assert!(
        left.contains(&"3.5f") && left.contains(&"255") && left.contains(&"0.5"),
        "{left:?}"
    );
    let ran = Command::new(program).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "8 255 4 3.5 4 1.50\n");
}
