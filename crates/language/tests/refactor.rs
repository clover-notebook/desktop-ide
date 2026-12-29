//! Changes real programs with a real clangd, then builds and runs them before and
//! after, because a change that isn't about what a program does must not be seen there.

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::task::{Context, Poll, Waker};

use clover_language::convert::{self, Lines, apply};
use clover_language::lsp_types::notification::DidOpenTextDocument;
use clover_language::lsp_types::*;
use clover_language::refactor::signature::{self, Kind, Parameter, Site};
use clover_language::refactor::{self, Changed, Place, ReadTree, ReadTreeParams, Refusal};
use clover_language::server::Server;
use clover_language::{clangd, database, hierarchy, outline};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{self, Compiler};
use clover_toolchain::options::Options;

struct Bench {
    server: Server,
    compiler: Compiler,
    folder: PathBuf,
    _place: tempfile::TempDir,
}

type Change = fn(&Place, &str) -> Changed;

/// Linux systems without clangd are fine, but the app promises it everywhere else.
fn bench() -> Option<Bench> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let compiler = compiler::find_all(Path::new(&included), Path::new("")).remove(0);
    let Some(program) = clangd::find(&compiler) else {
        let is_checked = !included.is_empty();
        assert!(
            cfg!(target_os = "linux") && !is_checked,
            "clangd is missing"
        );
        eprintln!("no clangd here, so nothing was tried");
        return None;
    };
    let place = tempfile::tempdir().unwrap();
    let folder = place.path().canonicalize().unwrap().join("Clover été");
    let folder = PathBuf::from(folder.to_str().unwrap().trim_start_matches(r"\\?\"));
    fs::create_dir(&folder).unwrap();
    let data = place.path().join("data");
    let options = Options::default();
    database::write(&data, &compiler, &options, &folder, &[], &[]).unwrap();
    let server = clangd::start(&program, &compiler, &folder, &data, true, true, |_| {}).unwrap();
    Some(Bench {
        server,
        compiler,
        folder,
        _place: place,
    })
}

impl Bench {
    /// Changes a text at the place between `[[` and `]]`.
    fn change(&self, file: &str, marked: &str, change: Change, name: &str) -> (String, Changed) {
        let start = marked.find("[[").expect("a start");
        let end = marked.find("]]").expect("an end") - 2;
        let text = marked.replacen("[[", "", 1).replacen("]]", "", 1);
        let path = self.folder.join(file);
        fs::write(&path, &text).unwrap();
        let uri = clangd::uri(&path).unwrap();
        let is_cpp = file.ends_with(".cpp");
        let language = if is_cpp { "cpp" } else { "c" };
        self.server
            .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                text_document: TextDocumentItem::new(uri.clone(), language.into(), 1, text.clone()),
            });
        let changed = self.ask(&uri, &text, start..end, is_cpp, |place| change(place, name));
        (text, changed)
    }

    fn ask(
        &self,
        uri: &Uri,
        text: &str,
        selection: Range<usize>,
        is_cpp: bool,
        change: impl Fn(&Place) -> Changed,
    ) -> Changed {
        let names = self
            .server
            .request::<request::DocumentSymbolRequest>(DocumentSymbolParams {
                text_document: TextDocumentIdentifier::new(uri.clone()),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            });
        let names = outline::names(names.wait().unwrap());
        let at = Lines::new(text).position(selection.start);
        let range = hierarchy::around(&names, at).expect("a function");
        let tree = self.server.request::<ReadTree>(ReadTreeParams {
            text_document: TextDocumentIdentifier::new(uri.clone()),
            range,
        });
        let tree = tree.wait().unwrap().expect("a tree");
        change(&Place {
            text,
            function: &tree,
            selection,
            is_cpp,
            is_header: false,
        })
    }

    fn output(&self, file: &str, text: &str) -> String {
        let path = self.folder.join(file);
        fs::write(&path, text).unwrap();
        let built = build(&Request {
            compiler: &self.compiler,
            options: &Options::default(),
            main: &path,
            files: &[],
            folder: &self.folder,
            output: &self.folder.join("built"),
            stop: &AtomicBool::new(false),
        })
        .unwrap();
        let Outcome::Built {
            program, warnings, ..
        } = built
        else {
            panic!("{text}\n{built:#?}");
        };
        assert!(warnings.is_empty(), "{text}\n{warnings:#?}");
        let mut path = self.compiler.library_folders();
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        let run = Command::new(program)
            .env("PATH", std::env::join_paths(path).unwrap())
            .output()
            .unwrap();
        format!(
            "{:?} {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stdout)
        )
    }

    /// Changes a program, which then has all of these words and does the same.
    fn keeps(&self, file: &str, marked: &str, change: Change, words: &[&str]) {
        let (text, changed) = self.change(file, marked, change, "part");
        let edits = changed.unwrap_or_else(|why| panic!("{why:?}\n{marked}"));
        let new = apply(&text, &edits);
        for words in words {
            assert!(new.contains(words), "{words:?} is missing in\n{new}");
        }
        assert_eq!(self.output(file, &text), self.output(file, &new), "{new}");
    }

    fn refuses(&self, file: &str, marked: &str, change: Change, words: &str) {
        let (_, changed) = self.change(file, marked, change, "part");
        let Err(Refusal::Because(why)) = &changed else {
            panic!("{changed:?}\n{marked}");
        };
        assert!(why.contains(words), "{why}\n{marked}");
    }
}

const FUNCTION: Change = refactor::extract_function;
const VARIABLE: Change = refactor::extract_variable;
const INLINE: Change = |place, _| refactor::inline_variable(place);
const CREATE: Change = |place, _| refactor::create_function(place);

#[test]
fn offers_what_clangd_can_do() {
    let Some(bench) = bench() else { return };
    let text = "enum class Color { red, green };\n\nint number(Color color) {\n    switch (color) {\n    case Color::red: return 1;\n    }\n    return 0;\n}\n";
    let path = bench.folder.join("switch.cpp");
    let uri = clangd::uri(&path).unwrap();
    let document = TextDocumentItem::new(uri.clone(), "cpp".into(), 1, text.into());
    let opened = DidOpenTextDocumentParams {
        text_document: document,
    };
    bench.server.notify::<DidOpenTextDocument>(opened);
    let at = Position::new(3, 6);
    let answer = bench
        .server
        .request::<request::CodeActionRequest>(CodeActionParams {
            text_document: TextDocumentIdentifier::new(uri),
            range: lsp_types::Range::new(at, at),
            context: CodeActionContext::default(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
    let offers = refactor::known::offers(answer.wait().unwrap().unwrap());
    let titles: Vec<_> = offers.iter().map(|offer| offer.title.as_str()).collect();
    assert_eq!(titles, ["Add the missing cases"]);
    let mut change = pin!(bench.server.change_of(offers[0].command.clone().unwrap()));
    let edit = loop {
        let mut context = Context::from_waker(Waker::noop());
        if let Poll::Ready(edit) = change.as_mut().poll(&mut context) {
            break edit.unwrap().unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let changes = convert::changes(edit).unwrap();
    let (changed, edits) = changes.into_iter().next().unwrap();
    assert_eq!(changed, path);
    assert!(apply(text, &edits).contains("case Color::green:"));
}

#[test]
fn turns_lines_of_c_into_a_function() {
    let Some(bench) = bench() else { return };
    let c = |name: &str, body: &str, words: &[&str]| {
        let text = format!("#include <stdio.h>\n\nstruct point {{ int x, y; }};\n\n{body}");
        bench.keeps(name, &text, FUNCTION, words);
    };
    // One variable changes, so its new value is the result.
    c(
        "one.c",
        "int main(void)\n{\n    int total = 0;\n    int most = 4;\n    [[for (int i = 0; i < most; i++) {\n        // Only odd ones.\n        if (i % 2) continue;\n        total += i;\n    }]]\n    printf(\"%d\\n\", total);\n    return 0;\n}\n",
        &[
            "static int part(int total, int most)\n{\n    for (int i",
            "\n        // Only odd ones.\n",
            "    return total;\n}\n\nint main(void)\n{\n",
            "    total = part(total, most);\n    printf",
        ],
    );
    // Two change, and one of them through a structure.
    c(
        "two.c",
        "/* Starts\n * here. */\nint main(void) {\n  struct point p = {1, 2};\n  int n, sum = 1;\n  [[n = p.x;\n  p.y += n;\n  p.x++;\n  sum *= p.y;\n  scanf(\"%d\", &n);]]\n  printf(\"%d %d %d %d\\n\", p.x, p.y, sum, n);\n  return 0;\n}\n",
        &[
            "static void part(struct point *p, int *n, int *sum) {\n  *n = p->x;\n  p->y += *n;\n  p->x++;\n  *sum *= p->y;\n  scanf(\"%d\", n);\n}\n\n/* Starts",
            "\n  part(&p, &n, &sum);\n",
        ],
    );
    // What is declared in the lines comes back.
    c(
        "new.c",
        "int main(void)\n{\n    int cells[3] = {1, 2, 3};\n    [[const int last = cells[2];\n    cells[0] = last;\n]]    printf(\"%d %d\\n\", cells[0], last);\n    return 0;\n}\n",
        &[
            "static int part(int cells[])\n",
            "    return last;\n}",
            "    const int last = part(cells);\n    printf",
        ],
    );
    // The end of a function, with its results.
    c(
        "ends.c",
        "static char *name(int number)\n{\n    static int asked;\n    asked++;\n    [[if (number > asked)\n        return \"large\";\n    return \"small\";]]\n}\n\nint main(void)\n{\n    puts(name(1));\n    puts(name(5));\n}\n",
        &[
            "static char *part(int number, int asked)\n",
            "    return part(number, asked);\n}",
        ],
    );
    c(
        "void.c",
        "static void tell(int n)\n{\n    if (n < 0)\n        return;\n    [[if (n == 0) {\n        puts(\"none\");\n        return;\n    }\n    printf(\"%d\\n\", n);]]\n}\n\nint main(void)\n{\n    tell(0);\n    tell(2);\n    tell(-1);\n}\n",
        &[
            "static void part(int n)\n",
            "        return;\n    part(n);\n}",
        ],
    );
    // One value, a variable that lives on, and one that only changes inside.
    c(
        "value.c",
        "int main(void)\n{\n    double a = 3, b = 4;\n    printf(\"%g\\n\", [[a * a + b * b]] - 1);\n    return 0;\n}\n",
        &[
            "static double part(double a, double b)\n{\n    return a * a + b * b;\n}",
            "part(a, b) - 1",
        ],
    );
    c(
        "static.c",
        "static int next(void)\n{\n    static int last = 3;\n    [[last++;\n    puts(\"next\");]]\n    return 1;\n}\n\nint main(void)\n{\n    next();\n    return next();\n}\n",
        &[
            "static void part(int *last)\n",
            "    (*last)++;",
            "part(&last);",
        ],
    );
    c(
        "inner.c",
        "int main(void)\n{\n    for (int i = 0; i < 3; i++) {\n        int left = i * 2;\n        [[while (left > 0) {\n            printf(\"%d\", left);\n            left--;\n        }\n        puts(\"\");]]\n    }\n}\n",
        &[
            "static void part(int left)\n{\n    while (left > 0) {\n        printf",
            "        part(left);\n    }",
        ],
    );
}

#[test]
fn turns_lines_of_cpp_into_a_function() {
    let Some(bench) = bench() else { return };
    let start = "#include <iostream>\n#include <string>\n#include <vector>\n\nenum class Color { red, green };\n\n";
    let cpp = |name: &str, body: &str, words: &[&str]| {
        bench.keeps(name, &format!("{start}{body}"), FUNCTION, words);
    };
    cpp(
        "lists.cpp",
        "int main() {\n    std::vector<int> all{1, 2, 3};\n    std::string name = \"list\";\n    Color color = Color::red;\n    int count = 0;\n    [[for (int one : all)\n        if (color == Color::red) count += one;\n    all.push_back(static_cast<int>(name.size()));]]\n    std::cout << count << all.size() << name << '\\n';\n}\n",
        &[
            "static void part(std::vector<int> &all, const std::string &name, Color color, int &count) {",
            "    part(all, name, color, count);\n",
        ],
    );
    cpp(
        "auto.cpp",
        "int main() {\n    const auto text = std::string(\"ab\");\n    [[auto twice = text + text;]]\n    std::cout << twice << '\\n';\n}\n",
        &[
            "static std::string part(const std::string &text) {",
            "auto twice = part(text);",
        ],
    );
    // In a class, it becomes a part of the class.
    cpp(
        "inside.cpp",
        "class Lamp {\n    int watts = 3;\n    static int all;\n\n  public:\n    int more(int by) const {\n        int sum = watts;\n        [[sum += by * watts;]]\n        return sum + all;\n    }\n};\nint Lamp::all = 4;\n\nint main() { return Lamp{}.more(2); }\n",
        &[
            "    int part(int by, int sum) const {\n        sum += by * watts;\n        return sum;\n    }\n\n    int more(",
            "sum = part(by, sum);",
        ],
    );
    cpp(
        "shared.cpp",
        "class Lamp {\n    static int all;\n\n  public:\n    int more() {\n        [[all++;]]\n        return all;\n    }\n};\nint Lamp::all = 4;\n\nint main() { return Lamp{}.more(); }\n",
        &["    static void part() {\n        all++;\n    }\n\n    int more("],
    );
    let class = "struct Lamp {\n    int watts = 3;\n    int more();\n};\nint Lamp::more() {\n    [[watts++;]]\n    return watts;\n}\n\nint main() { return Lamp{}.more(); }\n";
    let (_, changed) = bench.change("class.cpp", class, FUNCTION, "part");
    assert_eq!(changed, Err(Refusal::InClass));
}

#[test]
fn says_why_lines_stay_where_they_are() {
    let Some(bench) = bench() else { return };
    let inside = |name: &str, body: &str, words: &str| {
        let text = format!(
            "#include <stdio.h>\nint main(void)\n{{\n    int n = 1;\n{body}\n    return n;\n}}\n"
        );
        bench.refuses(name, &text, FUNCTION, words);
    };
    inside(
        "a.c",
        "    [[if (n) return 3;\n    n++;]]",
        "“return” in the middle",
    );
    inside("b.c", "    while (n) { [[n--; break;]] }", "“break”");
    inside(
        "c.c",
        "    [[int a = n, b = n;]]\n    n = a + b;",
        "more than one variable: a, b".split(':').next().unwrap(),
    );
    inside(
        "d.c",
        "    int a[4] = {0};\n    [[n = sizeof a;]]",
        "sizeof a",
    );
    inside("e.c", "    n = 1 + [[2 * n +]] 3;", "Select whole lines");
    inside(
        "f.c",
        "    struct own { int a; } one = {1};\n    [[n = one.a;]]",
        "“own” is only known",
    );
    inside(
        "g.c",
        "    int part = 2;\n    [[n = part;]]",
        "already uses the name",
    );
}

#[test]
fn names_a_value() {
    let Some(bench) = bench() else { return };
    bench.keeps(
        "value.c",
        "#include <stdio.h>\n\nint main(void)\n{\n    int a = 2;\n    if (a > 1)\n        a += 1;\n    printf(\"%d %s\\n\", [[a * 3]] + 1, \"end\");\n    return 0;\n}\n",
        VARIABLE,
        &["    int part = a * 3;\n    printf(\"%d %s\\n\", part + 1, \"end\");"],
    );
    bench.keeps(
        "text.c",
        "#include <stdio.h>\nint main(void) { puts([[\"hello\"]]); return 0; }\n",
        VARIABLE,
        &["{ const char *part = \"hello\"; puts(part); return 0; }"],
    );
    bench.keeps(
        "auto.cpp",
        "#include <iostream>\n#include <string>\nint main() {\n    std::string a = \"x\";\n    std::cout << ([[a + \"y\"]]).size();\n}\n",
        VARIABLE,
        &["    auto part = a + \"y\";\n    std::cout << (part).size();"],
    );
    let refuses = |name: &str, line: &str, words: &str| {
        let text = format!(
            "int ask(int a);\nint main(void)\n{{\n    int n = 1;\n    {line}\n    return n;\n}}\nint ask(int a) {{ return a; }}\n"
        );
        bench.refuses(name, &text, VARIABLE, words);
    };
    refuses("a.c", "while ([[n < 3]]) n++;", "each time");
    refuses("b.c", "switch (n) { case [[1 + 1]]: n = 2; }", "“case”");
    refuses(
        "b2.c",
        "switch (n) { case 1: n = [[n + 2]]; int own = n; n++; case 2: own = 3; n += own; }",
        "braces",
    );
    refuses("c.c", "n = n && [[ask(n)]];", "sometimes");
    refuses("d.c", "[[n]] = 3;", "no value");
    refuses(
        "e.c",
        "int a = 1, b = [[a + 1]]; n = b;",
        "same line declares",
    );
}

#[test]
fn adds_braces_below_a_label() {
    let Some(bench) = bench() else { return };
    let keeps = |file: &str, lines: &str, words: &str| {
        let text = format!(
            "#include <stdio.h>\n\nint main(void) {{\n    for (int n = 0; n < 4; n++) {{\n        int sum = 0;\n{lines}\n        printf(\"%d %d\\n\", n, sum);\n    }}\n    return 0;\n}}\n"
        );
        bench.keeps(file, &text, VARIABLE, &[words]);
    };
    let lines = "        switch (n) {\n        case 0:\n        case 1:\n            sum = [[n + 5]] - 1;\n            sum++; // more\n            break;\n        default:\n            sum = 9;\n        }";
    let words = "        case 1: {\n            int part = n + 5;\n            sum = part - 1;\n            sum++; // more\n            break;\n        }\n        default:";
    keeps("case.c", lines, words);
    keeps("case.cpp", lines, &words.replace("int part", "auto part"));
    keeps(
        "one.c",
        "        switch (n) { case 1: sum = [[n + 5]] - 1; break; case 2: sum = 2; }",
        "case 1: { int part = n + 5; sum = part - 1; break; } case 2:",
    );
    // Only C++ forbids to jump over a variable.
    let later = "        switch (n) {\n        case 1:\n            sum++;\n            sum = [[n + 5]] - 1;\n            break;\n        case 2:\n            sum = 9;\n        }";
    keeps(
        "later.cpp",
        later,
        "        case 1: {\n            sum++;\n            auto part = n + 5;\n            sum = part - 1;\n            break;\n        }\n        case 2:",
    );
    keeps(
        "later.c",
        later,
        "        case 1:\n            sum++;\n            int part = n + 5;\n            sum = part - 1;",
    );
    keeps(
        "last.cpp",
        "        switch (n) {\n        case 1: sum = 2; break;\n        default:\n            sum = [[n + 5]] - 1;\n        }",
        "        default: {\n            auto part = n + 5;\n            sum = part - 1;\n        }\n        }",
    );
    keeps(
        "goto.c",
        "    again:\n        sum += [[n + 5]] - 1;\n        if (sum < 20) goto again;",
        "    again: {\n        int part = n + 5;\n        sum += part - 1;\n    }\n        if (sum < 20) goto again;",
    );
}

#[test]
fn adds_braces_where_a_named_value_needs_them() {
    let Some(bench) = bench() else { return };
    let keeps = |file: &str, start: &str, lines: &str, words: &str| {
        let text = format!(
            "#include <stdio.h>\n\nint main(void){start}    int n = 1, sum = 0;\n{lines}\n    printf(\"%d %d\\n\", n, sum);\n    return 0;\n}}\n"
        );
        bench.keeps(file, &text, VARIABLE, &[words]);
    };
    let beside = " {\n";
    let below = "\n{\n";
    keeps(
        "one.c",
        beside,
        "    if (n) n = [[n + 2]];",
        "    if (n) { int part = n + 2; n = part; }\n",
    );
    keeps(
        "beside.c",
        beside,
        "    if (n > 3)\n        n = [[n + 2]] - 1; // twice\n    else\n        n = 7;",
        "    if (n > 3) {\n        int part = n + 2;\n        n = part - 1; // twice\n    } else\n        n = 7;\n",
    );
    keeps(
        "below.c",
        below,
        "    for (int i = 0; i < 3; i++)\n        sum += [[i * 2]];",
        "    for (int i = 0; i < 3; i++)\n    {\n        int part = i * 2;\n        sum += part;\n    }\n    printf",
    );
    // The braces of the function stand alone, but not those of the other loop.
    keeps(
        "mixed.c",
        below,
        "    while (n < 3) {\n        n++;\n    }\n    do\n        sum += [[n * 2]];\n    while (sum < 9);",
        "    do {\n        int part = n * 2;\n        sum += part;\n    } while (sum < 9);",
    );
    keeps(
        "comment.c",
        beside,
        "    if (n) // always\n        n = [[n + 2]];",
        "    if (n) // always\n    {\n        int part = n + 2;\n        n = part;\n    }\n",
    );
    // The value is only asked for when the first choice was no.
    keeps(
        "else.c",
        beside,
        "    if (n > 3)\n        n = 4;\n    else if ([[n + 2]] > 2)\n        n = 5;\n    else\n        n = 6;",
        "    else { int part = n + 2; if (part > 2)\n        n = 5;\n    else\n        n = 6; }\n",
    );
    keeps(
        "inside.c",
        beside,
        "    for (int i = 0; i < 3; i++)\n        if ([[i * 2]] > 1)\n            sum++;",
        "    for (int i = 0; i < 3; i++) {\n        int part = i * 2;\n        if (part > 1)\n            sum++;\n    }\n",
    );
}

#[test]
fn puts_a_value_in_place_of_its_variable() {
    let Some(bench) = bench() else { return };
    let start = "#include <stdio.h>\n\nstatic int ask(int a) { return a + 1; }\n\nint main(void)\n{\n    int n = 3;\n";
    let c = |name: &str, body: &str, words: &[&str]| {
        bench.keeps(
            name,
            &format!("{start}{body}    return 0;\n}}\n"),
            INLINE,
            words,
        );
    };
    c(
        "a.c",
        "    int sum = n + 2;\n    printf(\"%d %d\\n\", 2 * s[[]]um, sum);\n",
        &["int n = 3;\n    printf(\"%d %d\\n\", 2 * (n + 2), n + 2);"],
    );
    c(
        "b.c",
        "    double [[]]half = n;\n    printf(\"%g\\n\", half / 2);\n",
        &["(double)n / 2"],
    );
    c(
        "c.c",
        "    int [[]]got = ask(n);\n    printf(\"%d\\n\", got * 2);\n",
        &["ask(n) * 2"],
    );
    let refuses = |name: &str, body: &str, words: &str| {
        bench.refuses(
            name,
            &format!("{start}{body}    return 0;\n}}\n"),
            INLINE,
            words,
        );
    };
    refuses(
        "d.c",
        "    int [[]]a = n;\n    n = 4;\n    printf(\"%d\\n\", a);\n",
        "“n” changes before",
    );
    refuses("e.c", "    int [[]]a = n;\n    a++;\n", "changes later");
    refuses(
        "f.c",
        "    int [[]]a = ask(n);\n    printf(\"%d %d\\n\", a, a);\n",
        "could be another",
    );
    refuses(
        "g.c",
        "    int [[]]a = n;\n    for (int i = 0; i < 3; i++) {\n        printf(\"%d\", a);\n        n++;\n    }\n",
        "“n” changes before",
    );
    refuses(
        "h.c",
        "    int [[]]a;\n    a = n;\n",
        "gets its value later",
    );
}

#[test]
fn writes_the_start_of_a_missing_function() {
    let Some(bench) = bench() else { return };
    let created = |name: &str, text: &str| {
        let (text, changed) = bench.change(name, text, CREATE, "");
        let edits = changed.unwrap_or_else(|why| panic!("{why:?}\n{text}"));
        let new = apply(&text, &edits);
        // It has to be a program now.
        bench.output(name, &new);
        new
    };
    let new = created(
        "far.c",
        "struct point { double x, y; };\n\nint main(void)\n{\n    struct point p = { 1, 2 };\n    int cells[3] = { 0 };\n    double far = [[]]distance(p, 3 + cells[0], \"hi\", &p.x, cells);\n    return far > 2;\n}\n",
    );
    assert!(
        new.contains("static double distance(struct point p, int value, const char *text, double *x, int *cells)\n{\n    return 0;\n}\n\nint main"),
        "{new}"
    );
    let new = created(
        "tell.cpp",
        "#include <string>\n\nint main() {\n    std::string name = \"a\";\n    if ([[]]is_known(name, 2.5))\n        return 1;\n}\n",
    );
    assert!(
        new.contains("static bool is_known(const std::string &name, double value) {\n    return {};\n}\n\nint main"),
        "{new}"
    );
}

/// Gives the function at `[[` other parameters, everywhere in the file.
fn with_parameters(
    bench: &Bench,
    file: &str,
    marked: &str,
    new: &[(&str, Option<usize>, &str)],
) -> Result<String, String> {
    let at = marked.find("[[").expect("a place");
    let text = marked.replacen("[[", "", 1);
    let path = bench.folder.join(file);
    let uri = clangd::uri(&path).unwrap();
    let is_cpp = file.ends_with(".cpp");
    let language = if is_cpp { "cpp" } else { "c" };
    let document = TextDocumentItem::new(uri.clone(), language.into(), 1, text.clone());
    let opened = DidOpenTextDocumentParams {
        text_document: document,
    };
    bench.server.notify::<DidOpenTextDocument>(opened);
    let lines = Lines::new(&text);
    let document = TextDocumentIdentifier::new(uri);
    let place = TextDocumentPositionParams::new(document.clone(), lines.position(at));
    let found = bench
        .server
        .request::<request::References>(ReferenceParams {
            text_document_position: place,
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: ReferenceContext {
                include_declaration: true,
            },
        });
    let mut sites = Vec::new();
    for place in found.wait().unwrap().unwrap() {
        let tree = bench.server.request::<ReadTree>(ReadTreeParams {
            text_document: document.clone(),
            range: place.range,
        });
        let name = lines.offset(place.range.start)..lines.offset(place.range.end);
        sites.push(signature::site(
            &text,
            name,
            &tree.wait().unwrap().unwrap(),
        )?);
    }
    let read = |site: &Site| signature::read(&text, site.name.end).unwrap();
    let of = |kind: Kind| sites.iter().filter(move |site| site.kind == kind).map(read);
    let mut old = of(Kind::Definition).next().expect("a definition");
    if let Some(declared) = of(Kind::Declaration).next() {
        old.defaults = declared.defaults;
    }
    let new = new.iter().map(|(text, from, value)| Parameter {
        text: (*text).into(),
        from: *from,
        value: (*value).into(),
    });
    let new: Vec<_> = new.collect();
    let after = signature::change(&text, &sites, &old, &new, is_cpp)?;
    assert_eq!(
        bench.output(file, &text),
        bench.output(file, &after),
        "{after}"
    );
    Ok(after)
}

#[test]
fn changes_the_parameters_of_a_function() {
    let Some(bench) = bench() else { return };
    let c = "#include <stdio.h>\n\nstatic int [[mix(int a, const char *, int);\n\nstatic int mix(int a, const char *text, int b)\n{\n    int sum = a * 10 + b;\n    if (b > 0)\n        return mix(sum, text, b - 1);\n    puts(text);\n    return sum;\n}\n\nint main(void)\n{\n    printf(\"%d\\n\", mix(mix(1, \"in, side\", 0), \"out\", 2));\n    return 0;\n}\n";
    let new = [
        ("const char *text", Some(1), ""),
        ("int rest", Some(2), ""),
        ("int a", Some(0), ""),
        ("double scale", None, "1.5"),
    ];
    let after = with_parameters(&bench, "mix.c", c, &new).unwrap();
    for words in [
        "mix(const char *, int, int a, double scale);",
        "mix(const char *text, int rest, int a, double scale)\n{\n    int sum = a * 10 + rest;\n    if (rest > 0)",
        "mix(text, rest - 1, sum, 1.5);",
        "mix(\"out\", 2, mix(\"in, side\", 0, 1, 1.5), 1.5)",
    ] {
        assert!(after.contains(words), "{words:?} is missing in\n{after}");
    }
    let gone = with_parameters(&bench, "mix.c", c, &new[..1]).unwrap_err();
    assert!(gone.contains("still used"), "{gone}");

    let cpp = "#include <iostream>\n#include <map>\n#include <string>\n\nnamespace sea {\nclass Boat {\n    int speed = 2;\n\n  public:\n    int go(int hours, std::map<int, int> stops = {}, int wind = 1) const;\n};\n} // namespace sea\n\nint sea::Boat::go(int hours, std::map<int, int> stops, int wind) const {\n    auto slower = [&](int hours) { return hours - wind; };\n    return slower(speed * hours) - static_cast<int>(stops.size());\n}\n\nint main() {\n    sea::Boat boat;\n    const auto *same = &boat;\n    std::cout << boat.[[go(3) << same->go(4, {{1, 2}}) << boat.go(5, {}, 3) << '\\n';\n}\n";
    let new = [
        ("int time", Some(0), ""),
        ("int wind", Some(2), ""),
        ("std::map<int, int> stops", Some(1), ""),
    ];
    let after = with_parameters(&bench, "boat.cpp", cpp, &new).unwrap();
    for words in [
        "go(int time, int wind = 1, std::map<int, int> stops = {}) const;",
        "[&](int hours) { return hours - wind; };\n    return slower(speed * time)",
        "boat.go(3) << same->go(4, 1, {{1, 2}}) << boat.go(5, 3, {})",
    ] {
        assert!(after.contains(words), "{words:?} is missing in\n{after}");
    }
    for (text, words) in [
        (
            "static int [[one(int a) { return a; }\nint main(void) { int (*f)(int) = one; return f(1); }\n",
            "without calling",
        ),
        (
            "#define ONE one(1)\nstatic int [[one(int a) { return a; }\nint main(void) { return ONE; }\n",
            "",
        ),
    ] {
        let why = with_parameters(&bench, "bad.c", text, &[("int b", Some(0), "")]);
        println!("{why:?} {words}");
        assert!(why.unwrap_err().contains(words));
    }
}
