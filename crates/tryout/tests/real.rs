//! Calls functions of real files, with every compiler here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::options::Options;
use clover_tryout::{
    Answer, Changed, End, Given, NAME_C, NAME_CPP, Result, Session, function_at, write,
};

fn compilers() -> Vec<Compiler> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let safe_box = std::env::var_os("CLOVER_SAFE_BOX").unwrap_or_default();
    find_all(Path::new(&included), Path::new(&safe_box))
}

struct Trial {
    program: PathBuf,
    compiler: Compiler,
    folder: tempfile::TempDir,
}

impl Trial {
    fn new(compiler: &Compiler, name: &str, text: &str, word: &str) -> Self {
        let folder = tempfile::Builder::new().prefix("é try ").tempdir().unwrap();
        let is_cpp = name.ends_with("pp");
        let function = function_at(text, is_cpp, text.find(word).unwrap()).unwrap();
        let path = folder.path().join(name);
        let main = folder.path().join(if is_cpp { NAME_CPP } else { NAME_C });
        std::fs::write(&main, write(&path, text, is_cpp, &function)).unwrap();
        let outcome = build(&Request {
            compiler,
            options: &Options::default(),
            main: &main,
            files: &[],
            folder: folder.path(),
            output: &folder.path().join("out"),
            stop: &AtomicBool::new(false),
        });
        match outcome.unwrap() {
            Outcome::Built { program, .. } => Self {
                program,
                compiler: compiler.clone(),
                folder,
            },
            other => panic!("{other:?}"),
        }
    }

    fn start(&self) -> Session {
        let (program, arguments) = self.compiler.launch(&self.program, &BTreeMap::new());
        let mut command = Command::new(program);
        command.args(arguments);
        Session::start(command, &self.folder.path().join("place")).unwrap()
    }

    fn ask(&self, calls: &[Vec<Given>]) -> (Vec<Answer>, End) {
        self.start().ask(calls, Duration::from_secs(5))
    }

    fn one(&self, call: Vec<Given>) -> Answer {
        let (mut answers, end) = self.ask(&[call]);
        assert_eq!(end, End::Done);
        answers.remove(0)
    }
}

fn number(value: impl ToString) -> Given {
    Given::Number(value.to_string())
}

const C: &str = r#"#include <stdio.h>
#include <stdlib.h>
struct pair { int a, b; };
static double half(float x) { return x / 2; /* half */ }
unsigned long long large(unsigned long long x) { return x; /* large */ }
_Bool is_even(int x) { return x % 2 == 0; /* even */ }
char grade(int x) { return x > 5 ? 'A' : 'B'; /* grade */ }
void sort(int *values, int count) {
    for (int i = 0; i < count; i++)
        for (int j = i; j > 0 && values[j] < values[j - 1]; j--) {
            int kept = values[j]; values[j] = values[j - 1]; values[j - 1] = kept;
        }
}
char *shout(char *text) {
    printf("hello\n");
    for (char *at = text; *at; at++)
        if (*at >= 'a' && *at <= 'z') *at -= 32;
    return text;
}
struct pair both(int a) { return (struct pair){a, a}; }
int bad(int x) { if (x == 3) abort(); while (x == 4) putchar('.'); return x; /* bad */ }
int main(void) { return 0; }
"#;

#[test]
fn calls_functions_of_c() {
    for compiler in compilers() {
        println!("{}", compiler.name());
        let trial = |word: &str| Trial::new(&compiler, "code.c", C, word);
        let half = trial("/* half");
        let calls: Vec<_> = [1, 2, 5].map(|it| vec![number(it)]).into();
        let (answers, end) = half.ask(&calls);
        assert_eq!(end, End::Done);
        let results: Vec<_> = answers
            .iter()
            .map(|it| it.result.number().unwrap())
            .collect();
        assert_eq!(results, [0.5, 1., 2.5]);
        assert_eq!(half.one(vec![number("-1.5e1")]).result, Result::Real(-7.5));
        let most = trial("/* large").one(vec![number(u64::MAX)]);
        assert_eq!(most.result, Result::Whole(u64::MAX.into()));
        assert_eq!(
            trial("/* even").one(vec![number(-4)]).result,
            Result::Truth(true)
        );
        assert_eq!(
            trial("/* grade").one(vec![number(9)]).result,
            Result::Letter(b'A')
        );

        let list = Given::List(["3", "-1", "2"].map(str::to_owned).into());
        let sorted = trial("int kept").one(vec![list, number(3)]);
        assert_eq!(sorted.result, Result::Nothing);
        assert_eq!(sorted.changed, [Changed::List(vec![-1., 2., 3.])]);

        let shouted = trial("*at -=").one(vec![Given::Text("a é b".into())]);
        assert_eq!(shouted.result, Result::Text("A é B".into()));
        assert_eq!(shouted.changed, [Changed::Text("A é B".into())]);
        assert_eq!(shouted.printed.trim_end(), "hello");
        assert_eq!(trial("{a, a}").one(vec![number(1)]).result, Result::Other);
    }
}

#[test]
fn survives_what_goes_wrong() {
    for compiler in compilers() {
        let bad = Trial::new(&compiler, "code.c", C, "/* bad");
        let calls: Vec<_> = [1, 2, 3, 5].map(|it| vec![number(it)]).into();
        let (answers, end) = bad.ask(&calls);
        assert_eq!(answers.len(), 2);
        assert!(matches!(end, End::Stopped(_)), "{end:?}");
        let mut session = bad.start();
        let (answers, end) = session.ask(&[vec![number(4)]], Duration::from_millis(500));
        assert_eq!((answers.len(), end), (0, End::Late));
    }
}

const CPP: &str = r#"#include <string>
#include <vector>
#include <stdexcept>
enum class Color { red, green };
namespace shop {
static double mean(const std::vector<double> &values) {
    double sum = 0;
    for (double value : values) sum += value;
    return sum / values.size();
}
std::string twice(const std::string &text, int times = 2) { return text + text; }
std::vector<int> up_to(int count) {
    if (count < 0) throw std::invalid_argument("negative");
    std::vector<int> all;
    for (int i = 0; i < count; i++) all.push_back(i);
    return all;
}
Color other(bool is_red) { return is_red ? Color::red : Color::green; }
}
"#;

#[test]
fn calls_functions_of_cpp() {
    for compiler in compilers() {
        println!("{}", compiler.name());
        let trial = |word: &str| Trial::new(&compiler, "code.cpp", CPP, word);
        let values = Given::List(["1", "2", "4.5"].map(str::to_owned).into());
        let mean = trial("sum +=").one(vec![values]);
        assert_eq!(mean.result, Result::Real(2.5));
        let twice = trial("text + text").one(vec![Given::Text("ab".into()), number(2)]);
        assert_eq!(twice.result, Result::Text("abab".into()));
        let up_to = trial("all.push_back");
        assert_eq!(
            up_to.one(vec![number(3)]).result,
            Result::List(vec![0., 1., 2.])
        );
        let threw = up_to.one(vec![number(-1)]).result;
        assert_eq!(threw, Result::Threw("negative".into()));
        assert_eq!(
            trial("is_red ?").one(vec![number(0)]).result,
            Result::Whole(1)
        );
    }
}
