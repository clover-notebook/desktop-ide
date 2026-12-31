//! Watches a real program while it runs.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use clover_profile::glow::{Board, Lines, Pace, SOURCE, VARIABLE};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, Family, find_all};
use clover_toolchain::options::Options;
use clover_toolchain::part;

fn clang() -> Option<Compiler> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let mut all = find_all(Path::new(&included), Path::new("")).into_iter();
    all.find(|it| it.family == Family::Clang && !it.boxed && it.wsl.is_none())
}

const MAIN: &str = r#"#include <stdio.h>
#include "count.h"
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    puts("ready");
    while (getchar() != EOF) {
        int sum = count(3);
        printf("%d\n", sum);
    }
    if (count(0) > 5)
        puts("never");
    return 0;
}
"#;
const COUNT: &str = r#"#include "count.h"
int count(int most) {
    int sum = 0;
    for (int i = 0; i < most; i++) {
        sum +=
            i;
    }
    return sum;
}
"#;

fn wait<T>(mut what: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(answer) = what() {
            return answer;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "it never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The lines of a file whose blocks ran more often than before.
fn new_lines(lines: &Lines, file: &str, before: &[u32], now: &[u32]) -> BTreeSet<u32> {
    let is_new = |block: &usize| now[*block] > before[*block];
    let blocks = (0..now.len()).filter(is_new);
    let places = blocks.flat_map(|block| &lines.of_blocks[block]);
    let of_file = places.filter(|(at, _)| lines.files[*at].ends_with(file));
    of_file.map(|(_, line)| *line).collect()
}

#[test]
fn shows_which_lines_run() {
    let Some(compiler) = clang() else { return };
    let folder = tempfile::Builder::new()
        .prefix("é glow ")
        .tempdir()
        .unwrap();
    let folder = folder.path().canonicalize().unwrap();
    let shown = folder.to_string_lossy().into_owned();
    let folder = PathBuf::from(shown.strip_prefix(r"\\?\").unwrap_or(&shown));
    let (main, count) = (folder.join("main.c"), folder.join("count.c"));
    std::fs::write(&main, MAIN).unwrap();
    std::fs::write(&count, COUNT).unwrap();
    std::fs::write(folder.join("count.h"), "int count(int most);\n").unwrap();
    let output = folder.join("out");
    let options = Options {
        glow: Some(part::object(&compiler, &output, "glow", SOURCE, &[]).unwrap()),
        ..Options::default()
    };
    let outcome = build(&Request {
        compiler: &compiler,
        options: &options,
        main: &main,
        files: &[main.clone(), count.clone()],
        folder: &folder,
        output: &output,
        stop: &AtomicBool::new(false),
    });
    let program = match outcome.unwrap() {
        Outcome::Built { program, .. } => program,
        other => panic!("{other:?}"),
    };

    let mut board = Board::new(&output, Pace::Full).unwrap();
    let mut child = Command::new(&program)
        .env(VARIABLE, board.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut answers = BufReader::new(child.stdout.take().unwrap()).lines();
    let blocks = wait(|| board.blocks().unwrap());
    let lines = blocks
        .lines(&program, &|path| path.starts_with(&folder))
        .unwrap();
    assert_eq!(lines.files.len(), 2, "{:?}", lines.files);
    let nothing = board.counts(&lines).unwrap();
    assert!(nothing.iter().all(|count| *count == 0));
    board.begin(&lines).unwrap();
    assert_eq!(answers.next().unwrap().unwrap(), "ready");
    let ready = board.counts(&lines).unwrap();
    let first = new_lines(&lines, "main.c", &nothing, &ready);
    assert!(first.contains(&4) && first.contains(&5), "{first:?}");
    assert!(!first.contains(&7), "{first:?}");
    assert!(new_lines(&lines, "count.c", &nothing, &ready).is_empty());

    input.write_all(b"1").unwrap();
    assert_eq!(answers.next().unwrap().unwrap(), "3");
    let now = board.counts(&lines).unwrap();
    let main_lines = new_lines(&lines, "main.c", &ready, &now);
    assert!(main_lines.contains(&7) && main_lines.contains(&8));
    assert!(!main_lines.contains(&11), "{main_lines:?}");
    let count_lines = new_lines(&lines, "count.c", &ready, &now);
    assert!([3, 4, 5, 8].iter().all(|line| count_lines.contains(line)));

    // Slowly: at least 3 rounds with 3 blocks each.
    let pause = Duration::from_millis(20);
    board.set_pace(Pace::Slow(pause)).unwrap();
    let start = Instant::now();
    input.write_all(b"1").unwrap();
    assert_eq!(answers.next().unwrap().unwrap(), "3");
    assert!(start.elapsed() > pause * 9, "{:?}", start.elapsed());

    // Held, nothing goes on until it may.
    board.set_pace(Pace::Held).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let before = board.counts(&lines).unwrap();
    input.write_all(b"1").unwrap();
    std::thread::sleep(Duration::from_millis(150));
    let held = board.counts(&lines).unwrap();
    let ran = |counts: &[u32]| counts.iter().map(|it| u64::from(*it)).sum::<u64>();
    assert!(ran(&held) - ran(&before) <= 1);
    let here = board.here().unwrap().unwrap();
    assert!(!lines.of_blocks[here].is_empty());
    board.set_pace(Pace::Full).unwrap();
    assert_eq!(answers.next().unwrap().unwrap(), "3");
    drop(input);
    assert!(child.wait().unwrap().success());
    let end = board.counts(&lines).unwrap();
    let all = new_lines(&lines, "main.c", &nothing, &end);
    assert!(!all.contains(&11) && all.contains(&12), "{all:?}");
}
