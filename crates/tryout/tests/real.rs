//! Calls functions of real files, with every compiler here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::language::Language;
use clover_toolchain::options::Options;
use clover_toolchain::preprocess::preprocess;
use clover_tryout::{
    Answer, Changed, End, Function, Given, NAME_C, NAME_CPP, Result, Session, Shape, Types,
    function, place_at, write,
};

fn compilers() -> Vec<Compiler> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let safe_box = std::env::var_os("CLOVER_SAFE_BOX").unwrap_or_default();
    find_all(Path::new(&included), Path::new(&safe_box))
}

struct Trial {
    program: PathBuf,
    function: Function,
    compiler: Compiler,
    folder: tempfile::TempDir,
}

impl Trial {
    fn new(compiler: &Compiler, name: &str, text: &str, word: &str) -> Self {
        let folder = tempfile::Builder::new().prefix("é try ").tempdir().unwrap();
        let is_cpp = name.ends_with("pp");
        let options = Options::default();
        let stop = AtomicBool::new(false);
        let look = folder.path().join(format!("look-{name}"));
        std::fs::write(&look, text).unwrap();
        let language = if is_cpp { Language::Cpp } else { Language::C };
        let all = preprocess(compiler, &options, language, &look, folder.path(), &stop);
        let types = Types::read(&all.unwrap().unwrap(), is_cpp);
        let place = place_at(text, is_cpp, text.find(word).unwrap()).unwrap();
        let function = function(text, &place, &types).unwrap().unwrap();
        let path = folder.path().join(name);
        let main = folder.path().join(if is_cpp { NAME_CPP } else { NAME_C });
        std::fs::write(&main, write(&path, text, &function, &types)).unwrap();
        let outcome = build(&Request {
            compiler,
            options: &options,
            main: &main,
            files: &[],
            folder: folder.path(),
            output: &folder.path().join("out"),
            stop: &stop,
        });
        match outcome.unwrap() {
            Outcome::Built { program, .. } => Self {
                program,
                function,
                compiler: compiler.clone(),
                folder,
            },
            other => panic!("{word}: {other:?}"),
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

    /// What it answers at first, before anyone typed.
    fn first(&self) -> Answer {
        let given = (0..self.function.leaves.len()).map(|index| {
            let words = self.function.beginning(index);
            match &self.function.leaves[index].shape {
                Shape::Text(_) => Given::Text(words),
                Shape::List { .. } => Given::List(words.split(", ").map(str::to_owned).collect()),
                _ => Given::Number(words),
            }
        });
        self.one(given.collect())
    }

    fn one(&self, call: Vec<Given>) -> Answer {
        let (mut answers, end) = self.ask(&[call]);
        assert_eq!(end, End::Done);
        answers.remove(0)
    }
}

fn changed(index: usize, before: Result, after: Result) -> Changed {
    Changed {
        index,
        before,
        after,
    }
}

fn whole(values: &[i128]) -> Result {
    Result::List(values.iter().map(|it| Result::Whole(*it)).collect())
}

/// A result in one line, as tests can read it.
fn short(result: &Result) -> String {
    let each = |all: Vec<String>| all.join(", ");
    match result {
        Result::Real(value) => value.to_string(),
        Result::Whole(value) => value.to_string(),
        Result::Truth(value) => value.to_string(),
        Result::Letter(value) => format!("'{}'", char::from(*value)),
        Result::Text(words) => format!("\"{words}\""),
        Result::Printed(words) => format!("<{words}>"),
        Result::Name(name, _) => name.clone(),
        Result::NullPointer => "NULL".into(),
        Result::Missing => "missing".into(),
        Result::Pointer(value) => format!("&{}", short(value)),
        Result::List(values) => format!("[{}]", each(values.iter().map(short).collect())),
        Result::Structure(fields) => {
            let fields = fields.iter();
            let fields = fields.map(|(name, value)| format!("{name}={}", short(value)));
            format!("{{{}}}", each(fields.collect()))
        }
        Result::Other => "?".into(),
        Result::Nothing => "nothing".into(),
        Result::Threw(words) => format!("threw {words}"),
    }
}

/// Each function is in a program of its own, and begins with the values that people see.
fn check(compiler: &Compiler, name: &str, before: &str, all: &[(&str, &str)]) {
    for (code, expected) in all {
        let text = format!("{before}\n{code}\n");
        let trial = Trial::new(compiler, name, &text, code.split_once(") {").unwrap().1);
        let answer = trial.first();
        let mut found = short(&answer.result);
        for changed in &answer.changed {
            let name = &trial.function.parameters[changed.index].name;
            found += &format!(
                "; {name}: {} -> {}",
                short(&changed.before),
                short(&changed.after)
            );
        }
        assert_eq!(found, *expected, "{code} with {}", compiler.name());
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
int bad(int x) { if (x == 3) abort(); if (x == 6) exit(7); while (x == 4) putchar('.'); return x; /* bad */ }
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
        assert_eq!(
            sorted.changed,
            [changed(0, whole(&[3, -1, 2]), whole(&[-1, 2, 3]))]
        );

        let shouted = trial("*at -=").one(vec![Given::Text("a é b".into())]);
        assert_eq!(shouted.result, Result::Text("A é B".into()));
        assert_eq!(
            shouted.changed,
            [changed(
                0,
                Result::Text("a é b".into()),
                Result::Text("A é B".into())
            )]
        );
        assert_eq!(shouted.printed.trim_end(), "hello");
        let both = trial("{a, a}").one(vec![number(1)]).result;
        assert_eq!(short(&both), "{a=1, b=1}");
    }
}

#[test]
fn survives_what_goes_wrong() {
    for compiler in compilers() {
        let bad = Trial::new(&compiler, "code.c", C, "/* bad");
        let calls: Vec<_> = [1, 2, 3, 5].map(|it| vec![number(it)]).into();
        let (answers, end) = bad.ask(&calls);
        assert_eq!(answers.len(), 2);
        assert_eq!(end, End::Crashed);
        assert_eq!(bad.ask(&[vec![number(6)]]).1, End::Exited(7));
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
        assert_eq!(up_to.one(vec![number(3)]).result, whole(&[0, 1, 2]));
        let threw = up_to.one(vec![number(-1)]).result;
        assert_eq!(threw, Result::Threw("negative".into()));
        assert_eq!(
            trial("is_red ?").one(vec![number(0)]).result,
            Result::Name("green".into(), 1)
        );
    }
}

const TYPES_OF_C: &str = r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdbool.h>
#include <stdint.h>
typedef struct { double x, y; } Point;
struct pair { int a, b; };
enum color { RED, GREEN = 5 };
typedef enum { LOW, HIGH } Level;
struct circle { Point center; float r; Level level; bool on; char name[8]; int row[3]; unsigned bits : 3; struct circle *next; };
struct matrix { double m[2][2]; };
typedef struct node { int value; struct node *next; } *List;
"#;

#[test]
fn knows_every_type_of_c() {
    for compiler in compilers() {
        check(
            &compiler,
            "types.c",
            TYPES_OF_C,
            &[
                ("bool f(int x) { return x > 3; }", "true"),
                ("int f(bool on) { return on ? 10 : 20; }", "10"),
                ("uint8_t f(uint8_t x) { return x + 255; }", "4"),
                (
                    "Point f(Point a, Point b) { return (Point){a.x + b.x, a.y + b.y}; }",
                    "{x=4, y=6}",
                ),
                ("int f(struct pair p) { return p.a * 10 + p.b; }", "12"),
                ("double f(const Point *p) { return p->y; }", "2"),
                (
                    "void f(struct pair *p) { int kept = p->a; p->a = p->b; p->b = kept; }",
                    "nothing; p: {a=1, b=2} -> {a=2, b=1}",
                ),
                ("enum color f(int x) { return x ? GREEN : RED; }", "GREEN"),
                ("enum color f(int x) { return (enum color)3; }", "3"),
                ("int f(Level level) { return level == LOW; }", "1"),
                (
                    "struct circle f(struct circle c) { c.bits = 5; return c; }",
                    "{center={x=1, y=2}, r=3, level=LOW, on=true, name=\"hello\", row=[1, 2, 3], bits=5, next=NULL}",
                ),
                (
                    "struct matrix f(struct matrix a) { a.m[1][1] = 9; return a; }",
                    "{m=[[1, 2], [3, 9]]}",
                ),
                (
                    "int f(List list) { int n = 0; for (; list; list = list->next) n++; return n; }",
                    "1",
                ),
                (
                    "List f(int x) { List n = calloc(1, sizeof *n); n->value = x; n->next = n; return n; }",
                    "&{value=5, next=?}",
                ),
                ("struct pair *f(int x) { return NULL; }", "NULL"),
                (
                    "int *f(int x) { static int kept; kept = x; return &kept; }",
                    "&5",
                ),
                ("void *f(int x) { return &free; }", "?"),
                ("void f(struct node *n) { free(n); }", "nothing"),
                (
                    "char *f(char *a) { a = realloc(a, 50); return strcat(a, \"!\"); }",
                    "\"hello!\"",
                ),
                ("div_t f(int a) { return div(a, 2); }", "{quot=2, rem=1}"),
                (
                    "double f(struct pair ps[], int count) { return count; }",
                    "1",
                ),
            ],
        );
    }
}

const TYPES_OF_CPP: &str = r#"#include <array>
#include <complex>
#include <map>
#include <memory>
#include <ostream>
#include <string>
#include <vector>
struct Point { double x, y; };
class Box { int a = 1; public: int area() const { return a; } };
class Money {
    long cents;
public:
    explicit Money(long cents) : cents(cents) {}
    long get() const { return cents; }
    friend std::ostream &operator<<(std::ostream &out, const Money &m) { return out << m.cents << " ct"; }
};
namespace art {
enum class Color { red, green };
enum Old { first, second };
struct Dot : Point { Color color = Color::green; std::string name; std::vector<int> values; };
struct Shape { virtual ~Shape() = default; int sides = 3; };
}
"#;

#[test]
fn knows_every_type_of_cpp() {
    for compiler in compilers() {
        check(
            &compiler,
            "types.cpp",
            TYPES_OF_CPP,
            &[
                (
                    "double f(const Point &a, Point *b) { b->x = 7; return a.x; }",
                    "1; b: {x=3, y=4} -> {x=7, y=4}",
                ),
                ("int f(Box b) { return b.area(); }", "1"),
                ("Box f(int x) { return {}; }", "?"),
                ("Money f(Money m) { return Money(m.get() * 2); }", "<2 ct>"),
                (
                    "namespace art { Dot f(Dot d, Color c) { d.color = c; return d; } }",
                    "{x=1, y=2, color=red, name=\"hello\", values=[5, 2, 8, 1, 9, 3]}",
                ),
                (
                    "namespace art { Old f(Old o) { return second; } }",
                    "second",
                ),
                ("art::Shape f(art::Shape s) { return s; }", "{sides=1}"),
                (
                    "auto f(int x) { return std::vector<Point>{{1, 2}, {3, 4}}; }",
                    "[{x=1, y=2}, {x=3, y=4}]",
                ),
                (
                    "std::map<std::string, art::Color> f(int x) { return {{\"a\", art::Color::red}}; }",
                    "[{first=\"a\", second=red}]",
                ),
                (
                    "std::unique_ptr<Point> f(double x) { return std::unique_ptr<Point>(new Point{x, x}); }",
                    "&{x=1.5, y=1.5}",
                ),
                ("std::shared_ptr<int> f(int x) { return nullptr; }", "NULL"),
                (
                    "std::complex<double> f(double x) { return {x, 2}; }",
                    "{real=1.5, imag=2}",
                ),
                (
                    "std::array<int, 3> f(std::array<int, 3> a) { a[0] = 9; return a; }",
                    "[9, 2, 3]",
                ),
                (
                    "std::vector<bool> f(int x) { return {true, false}; }",
                    "[true, false]",
                ),
                (
                    "void f(int &a, int &b) { a = 8; std::swap(a, b); }",
                    "nothing; b: 5 -> 8",
                ),
                (
                    "void f(std::string &text, std::vector<int> &all) { text += '!'; all.pop_back(); }",
                    "nothing; text: \"hello\" -> \"hello!\"; all: [5, 2, 8, 1, 9, 3] -> [5, 2, 8, 1, 9]",
                ),
                (
                    "std::string f(std::string &&text) { return std::move(text); }",
                    "\"hello\"",
                ),
                (
                    "const char *f(const char *text) { return text + 1; }",
                    "\"ello\"",
                ),
                (
                    "std::vector<std::string> f(int x) { return {\"a\", \"b\"}; }",
                    "[\"a\", \"b\"]",
                ),
            ],
        );
    }
}
