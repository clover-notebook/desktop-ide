//! Follows macros of real files and compares the end with what the compilers here say.

use std::path::Path;

use clover_toolchain::compiler::{Compiler, Family, find_all};
use clover_toolchain::language::Language;
use clover_toolchain::macros::{Answer, Question, explain};
use clover_toolchain::options::Options;

fn compilers() -> Vec<Compiler> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let safe_box = std::env::var_os("CLOVER_SAFE_BOX").unwrap_or_default();
    find_all(Path::new(&included), Path::new(&safe_box))
}

/// The code of a file, with `[` and `]` in fancy form around what is selected, or one
/// `|` sign of them for the cursor.
fn ask(compiler: &Compiler, language: Language, marked: &str) -> Result<Answer, String> {
    let folder = tempfile::Builder::new()
        .prefix("un été ")
        .tempdir()
        .unwrap();
    std::fs::write(folder.path().join("size.h"), "#define SIZE 12\n").unwrap();
    let selected = match marked.find('¦') {
        Some(at) => at..at,
        None => marked.find('«').unwrap()..marked.find('»').unwrap() - '«'.len_utf8(),
    };
    let text = marked.replace(['¦', '«', '»'], "");
    explain(&Question {
        compiler: compiler.clone(),
        language,
        flags: Options::default().compile_flags(compiler, language),
        folder: folder.path().to_owned(),
        path: folder.path().join("main.c"),
        text,
        selected,
        place: folder.path().join("macros"),
    })
}

/// The code, what comes after each step, and the value.
fn told(answer: &Answer) -> (&str, Vec<&str>, Option<&str>) {
    let steps = answer.steps.iter().map(|step| step.text.as_str());
    (&answer.code, steps.collect(), answer.value.as_deref())
}

const C: &str = r##"#include <stdio.h>
#include "size.h"

#define BIT(n) (1u << (n))
#define MAX(a, b) \
    ((a) > (b) ? (a) : (b))
#define TEXT(x) #x
#define SHOW(x) TEXT(x)
#ifdef SIZE
#define FLAGS (BIT(2) | BIT(4))
#else
#define FLAGS 0
#endif

int main(void) {
    enum { STEP = 3 };
    int count = SIZE;
    for (int index = 0; index < MA¦X(BIT(STEP),
                                   SIZE); index++) {
        printf("%d %s\n", index, SHOW(SIZE));
    }
"##;

#[test]
fn follows_a_macro_in_c() {
    for compiler in compilers() {
        let ask = |text: &str| ask(&compiler, Language::C, text);
        let answer = ask(C).unwrap();
        let (code, steps, value) = told(&answer);
        assert!(code.starts_with("MAX(BIT(STEP),") && code.ends_with("SIZE)"));
        assert_eq!(
            steps,
            [
                "MAX((1u << (STEP)), SIZE)",
                "MAX((1u << (STEP)), 12)",
                "(((1u << (STEP))) > (12) ? ((1u << (STEP))) : (12))"
            ]
        );
        assert_eq!(answer.end, None);
        // The older GCC doesn't say it in C.
        if compiler.family == Family::Clang {
            assert_eq!(value, Some("12"), "{}", compiler.name());
        }

        let moved = |mark: &str, before: &str| {
            C.replace('¦', "")
                .replace(before, &before.replacen(mark, &format!("{mark}¦"), 1))
        };
        // Only what is at the cursor, not all around it.
        let answer = ask(&moved("BIT", "BIT(STEP)")).unwrap();
        assert_eq!(told(&answer).0, "BIT(STEP)");
        let answer = ask(&moved("SHOW", "SHOW(SIZE)")).unwrap();
        assert_eq!(told(&answer).1, ["SHOW(12)", "TEXT(12)", "\"12\""]);
        // A variable is no macro, and its value isn't known.
        let why = ask(&moved("count", "count = SIZE")).unwrap_err();
        assert!(why.contains("only known when the program runs"), "{why}");
    }
}

#[test]
fn knows_what_only_the_compiler_knows() {
    for compiler in compilers() {
        let ask = |text: &str| ask(&compiler, Language::C, text);
        let line = "#define HERE __FILE__, __LINE__\n\nvoid f(void) {\n    g(HE¦RE);\n}\n";
        let answer = ask(line).unwrap();
        assert_eq!(told(&answer).1, ["__FILE__, __LINE__"]);
        let end = answer.end.unwrap();
        assert!(end.ends_with("main.c\", 4"), "{end}");

        // A header with changes that nobody saved, and a selection.
        let header = "#ifndef A_H\n#define A_H\n#define TWO 2\nint all[«TWO * TWO + 1»];\n#endif\n";
        let answer = ask(header).unwrap();
        assert_eq!(told(&answer).1, ["2 * TWO + 1", "2 * 2 + 1"]);

        let left_out = "#if 0\n#define A 1\nint b = A¦;\n#endif\n";
        let why = ask(left_out).unwrap_err();
        assert!(why.contains("left out"), "{why}");
    }
}

#[test]
fn knows_the_value_of_constant_functions() {
    let code = "constexpr int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }\n\ntemplate <int N> struct Table { int all[N]; };\n\nint main() {\n    Table<f¦ib(10)> table;\n    return 0;\n}\n";
    for compiler in compilers() {
        let answer = ask(&compiler, Language::Cpp, code);
        match answer {
            Ok(answer) => assert_eq!(told(&answer), ("fib(10)", vec![], Some("55"))),
            // Older ones don't name the numbers.
            Err(why) => assert!(
                compiler.family == Family::Gcc && compiler.major < 13,
                "{why}"
            ),
        }
    }
}

/// Macros that call themselves again in a later round, the hardest ones to follow.
const ROUNDS: &str = "#define EMPTY()
#define DEFER(id) id EMPTY()
#define OBSTRUCT(...) __VA_ARGS__ DEFER(EMPTY)()
#define EXPAND(...) __VA_ARGS__
#define EAT(...)
#define EVAL(...) EVAL1(EVAL1(EVAL1(__VA_ARGS__)))
#define EVAL1(...) EVAL2(EVAL2(EVAL2(__VA_ARGS__)))
#define EVAL2(...) __VA_ARGS__
#define JOIN(a, ...) a##__VA_ARGS__
#define DEC(x) JOIN(DEC_, x)
#define DEC_1 0
#define DEC_2 1
#define DEC_3 2
#define WHEN(c) JOIN(WHEN_, c)
#define WHEN_0 EAT
#define WHEN_1 EXPAND
#define WHEN_2 EXPAND
#define WHEN_3 EXPAND
#define REPEAT(count, macro) \\
    WHEN(count)(OBSTRUCT(REPEAT_AGAIN)()(DEC(count), macro) OBSTRUCT(macro)(DEC(count)))
#define REPEAT_AGAIN() REPEAT
#define ITEM(i) i,
int all[] = {";

#[test]
fn agrees_with_the_compilers_on_macros_with_rounds() {
    for compiler in compilers() {
        for (code, end) in [
            ("EV¦AL(REPEAT(3, ITEM))", Some("0, 1, 2,")),
            ("REP¦EAT(3, ITEM)", None),
            ("EVAL1¦(REPEAT(2, ITEM))", Some("0, 1,")),
        ] {
            let answer = ask(&compiler, Language::C, &format!("{ROUNDS}{code}}};\n")).unwrap();
            // The compiler has nothing else to say about the end.
            assert_eq!(answer.end, None, "{code}");
            let last = &answer.steps.last().unwrap().text;
            if let Some(end) = end {
                assert_eq!(last.replace(' ', ""), end.replace(' ', ""), "{code}");
            }
        }
    }
}
