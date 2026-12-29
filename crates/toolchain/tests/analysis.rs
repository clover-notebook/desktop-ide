//! Looks for deep mistakes in real programs, with every compiler of this computer.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use clover_toolchain::analysis::{Answer, Question, look, problem_with};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::language::{self, Language};

const FREED: &str = "\
#include <stdlib.h>

static int *make(int count) { return calloc(count, sizeof(int)); }

int main(int argc, char **argv) {
    int *values = make(8);
    if (!values)
        return 1;
    if (argc > 2)
        free(values);
    /* é */ values[0] = argc;
    free(argc > 2 ? 0 : values);
    return 0;
}
";

fn compilers() -> Vec<Compiler> {
    let nowhere = Path::new("/nowhere");
    let included = std::env::var_os("CLOVER_TOOLCHAIN").map(std::path::PathBuf::from);
    find_all(included.as_deref().unwrap_or(nowhere), nowhere)
}

fn question(compiler: &Compiler, folder: &Path, name: &str, text: &str) -> Question {
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    Question {
        compiler: compiler.clone(),
        language: language::of_source(&path).unwrap(),
        flags: vec!["-Wall".into(), "-Werror".into()],
        folder: folder.to_owned(),
        path,
        text: None,
        place: folder.join("cache"),
    }
}

fn found(question: &Question) -> Vec<Diagnostic> {
    match look(question, &AtomicBool::new(false)).unwrap() {
        Answer::Found(found) => found,
        other => panic!("{other:?} by {}", question.compiler.name()),
    }
}

#[test]
fn shows_the_way_to_memory_that_was_freed() {
    for compiler in compilers() {
        if problem_with(&compiler, Language::C).is_some() {
            continue;
        }
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("mes données");
        std::fs::create_dir(&folder).unwrap();
        let question = question(&compiler, &folder, "main.c", FREED);
        let found = found(&question);
        let problem = found.iter().find(|it| it.line == 11);
        let problem = problem.unwrap_or_else(|| panic!("{found:?} by {}", compiler.name()));
        assert_eq!(problem.file, question.path);
        // Newer versions of Clang say "after it is released".
        let words = ["free", "released"];
        assert!(
            words.iter().any(|word| problem.message.contains(word)),
            "{problem:?}"
        );
        // Behind the é, which is two bytes.
        assert!((14..=24).contains(&problem.column), "{problem:?}");
        assert!(problem.option.is_some());
        let steps = &problem.notes;
        assert!(steps.iter().any(|step| step.line == 10), "{steps:?}");
        assert!(steps[0].message.starts_with("1. "), "{steps:?}");
        assert!(steps.iter().all(|step| step.file == question.path));
    }
}

#[test]
fn follows_objects_in_cpp() {
    for compiler in compilers() {
        if problem_with(&compiler, Language::Cpp).is_some() {
            continue;
        }
        let folder = tempfile::tempdir().unwrap();
        let text = "struct Ship { int length; };\n\
                    int main(int argc, char**) {\n\
                    Ship* ship = argc > 3 ? new Ship{4} : nullptr;\n\
                    int length = ship->length;\n\
                    delete ship;\n\
                    return length;\n}\n";
        let found = found(&question(&compiler, folder.path(), "a.cpp", text));
        assert!(found.iter().any(|it| it.line == 4), "{found:?}");
    }
}

#[test]
fn says_nothing_about_good_code_and_code_that_does_not_compile() {
    for compiler in compilers() {
        if problem_with(&compiler, Language::C).is_some() {
            continue;
        }
        let folder = tempfile::tempdir().unwrap();
        let text = "int main(void) { return 0; }\n";
        assert!(found(&question(&compiler, folder.path(), "a.c", text)).is_empty());
        let broken = question(
            &compiler,
            folder.path(),
            "b.c",
            "int main(void) { return x; }\n",
        );
        let answer = look(&broken, &AtomicBool::new(false)).unwrap();
        assert_eq!(answer, Answer::Unreadable, "{}", compiler.name());
        let stopped = look(&broken, &AtomicBool::new(true)).unwrap();
        assert!(matches!(stopped, Answer::Stopped | Answer::Unreadable));
    }
}

#[test]
fn reads_a_program_that_is_in_no_file() {
    for compiler in compilers() {
        if problem_with(&compiler, Language::C).is_some() {
            continue;
        }
        let folder = tempfile::tempdir().unwrap();
        let mut question = question(&compiler, folder.path(), "old.c", "int main(void) {}\n");
        question.path = question.place.join("cells.c");
        question.text = Some(FREED.to_owned());
        // Also when the program of an earlier question is still there.
        for _ in 0..2 {
            let found = found(&question);
            assert!(found.iter().any(|it| it.line == 11), "{found:?}");
        }
    }
}
