//! Asks every compiler of this computer for real machine code.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use clover_assembly::{Function, Line, Mistake, Question, ask};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::language::Language;
use clover_toolchain::options::{Optimization, Options};

fn compilers() -> Vec<Compiler> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let safe_box = std::env::var_os("CLOVER_SAFE_BOX").unwrap_or_default();
    let all = find_all(Path::new(&included), Path::new(&safe_box));
    assert!(!all.is_empty(), "no compiler here");
    all
}

fn try_it(
    compiler: &Compiler,
    language: Language,
    text: &str,
    speed: Option<Optimization>,
) -> Result<Vec<Function>, Mistake> {
    let folder = tempfile::Builder::new()
        .prefix("un été ")
        .tempdir()
        .unwrap();
    std::fs::write(folder.path().join("size.h"), "#define SIZE 12\n").unwrap();
    let question = Question {
        compiler: compiler.clone(),
        language,
        flags: Options::default().compile_flags(compiler, language),
        folder: folder.path().to_owned(),
        path: folder.path().join("main.c"),
        text: text.to_owned(),
        speed,
        place: folder.path().join("assembly"),
    };
    let answer = ask(&question, &AtomicBool::new(false));
    answer.map(|answer| answer.expect("nobody stops it"))
}

const C: &str = r#"#include <stdio.h>
#include "size.h"

int sum(const int *all, int count) {
    int total = 0;
    for (int at = 0; at < count; at++)
        total += all[at];
    return total;
}

int main(void) {
    int all[SIZE] = {1, 2, 3};
    printf("The sum is %d\n", sum(all, SIZE));
    return 0;
}
"#;

const CPP: &str = r#"#include <vector>

namespace shop {
struct Till {
    std::vector<int> coins;
    long worth() const;
};
long Till::worth() const {
    long all = 0;
    for (int coin : coins) all += coin;
    return all;
}
}

long twice(const shop::Till &till) { return 2 * till.worth(); }
"#;

fn sources(function: &Function) -> Vec<u32> {
    let lines = function.lines.iter().filter_map(|line| match line {
        Line::Instruction { source, .. } => *source,
        Line::Label { .. } => None,
    });
    let mut lines: Vec<_> = lines.collect();
    lines.sort_unstable();
    lines.dedup();
    lines
}

#[test]
fn shows_a_program_in_c() {
    for compiler in compilers() {
        let name = compiler.name();
        let functions = try_it(&compiler, Language::C, C, None).unwrap();
        let names: Vec<_> = functions.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names[0], "sum", "{name}: {names:?}");
        assert!(names[1].contains("main"), "{name}: {names:?}");
        let sum = &functions[0];
        assert!(sources(sum).contains(&7), "{name}: {sum:?}");
        assert!(sources(&functions[1]).contains(&13), "{name}");
        if compiler.boxed {
            continue;
        }
        let labels = sum.lines.iter();
        let labels = labels
            .filter(|line| matches!(line, Line::Label { .. }))
            .count();
        assert!(labels > 0, "{name}: {sum:?}");
        let calls = functions[1]
            .lines
            .iter()
            .any(|line| matches!(line, Line::Instruction { parts, .. } if parts.contains("sum")));
        assert!(calls, "{name}: {:?}", functions[1]);
        // The text is far away in memory, but the reader wants it here.
        let text = functions[1].lines.iter().any(
            |line| matches!(line, Line::Instruction { note, .. } if note.contains("The sum is")),
        );
        assert!(text, "{name}: {:?}", functions[1]);
        // Nothing is left of what only the assembler needs.
        let strange = functions.iter().flat_map(|it| &it.lines).find(|line| {
            matches!(line, Line::Instruction { name, parts, .. }
                if name.starts_with('.') || parts.contains(".L"))
        });
        assert_eq!(strange, None, "{name}");
    }
}

#[test]
fn faster_programs_have_other_code() {
    for compiler in compilers() {
        let count = |speed| {
            let functions = try_it(&compiler, Language::C, C, Some(speed)).unwrap();
            let main = functions
                .iter()
                .find(|it| it.name.contains("main"))
                .unwrap();
            let calls = main.lines.iter().any(
                |line| matches!(line, Line::Instruction { parts, .. } if parts.contains("sum")),
            );
            (main.count(), calls)
        };
        assert!(count(Optimization::None).1, "{}", compiler.name());
        assert!(!count(Optimization::Fast).1, "{}", compiler.name());
    }
}

#[test]
fn names_of_cpp_are_readable() {
    for compiler in compilers() {
        let name = compiler.name();
        let speed = Some(Optimization::Fast);
        let functions = try_it(&compiler, Language::Cpp, CPP, speed).unwrap();
        let names: Vec<_> = functions.iter().map(|it| it.name.as_str()).collect();
        let expected = ["shop::Till::worth() const", "twice(shop::Till const&)"];
        // Visual Studio has more functions of its headers in each program.
        assert_eq!(names[..2], expected, "{name}");
        assert!(
            names.len() == 2 || compiler.visual_studio.is_some(),
            "{name}"
        );
        // The loop is in a header, but belongs to a line here.
        assert!(sources(&functions[0]).contains(&10), "{name}");
        assert!(
            sources(&functions[0]).iter().all(|line| *line < 13),
            "{name}"
        );
    }
}

#[test]
fn a_mistake_says_where_it_is() {
    for compiler in compilers() {
        let problem = try_it(
            &compiler,
            Language::C,
            "int main(void) {\n  retrun 0;\n}\n",
            None,
        );
        assert_eq!(problem.unwrap_err().line, Some(2), "{}", compiler.name());
    }
}
