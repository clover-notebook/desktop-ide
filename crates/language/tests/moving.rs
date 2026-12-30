//! Moves code between the files of real programs with a real clangd, then builds and
//! runs them before and after.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, channel};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use clover_language::lsp_types::notification::DidOpenTextDocument;
use clover_language::lsp_types::*;
use clover_language::refactor::moving::{self, Files, Moving, Signs};
use clover_language::server::{Event, Server};
use clover_language::{clangd, database, origins::origins, outline};
use clover_project::includes::Graph;
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{self, Compiler};
use clover_toolchain::includes;
use clover_toolchain::language::{Language, is_header};
use clover_toolchain::options::Options;

/// Files that belong together, with a name and a text for each.
type Texts = BTreeMap<PathBuf, String>;

struct Project {
    server: Server,
    signs: Signs,
    compiler: Compiler,
    folder: PathBuf,
    texts: Texts,
    _place: tempfile::TempDir,
}

impl Files for Project {
    fn path(&self, uri: &Uri) -> Result<PathBuf, String> {
        clangd::path(uri).ok_or_else(|| "strange".into())
    }

    fn text(&self, path: &Path) -> Option<String> {
        self.texts.get(path).cloned()
    }

    fn is_ours(&self, path: &Path) -> bool {
        path.starts_with(&self.folder)
    }
}

fn next(events: &Receiver<Event>) -> Event {
    events
        .recv_timeout(Duration::from_secs(60))
        .expect("an event of clangd")
}

impl Project {
    /// Nothing on a Linux without clangd.
    fn new(files: &[(&str, &str)]) -> Option<Self> {
        let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
        let compiler = compiler::find_all(Path::new(&included), Path::new("")).remove(0);
        let Some(program) = clangd::find(&compiler) else {
            assert!(cfg!(target_os = "linux") && included.is_empty());
            eprintln!("no clangd here, so nothing was tried");
            return None;
        };
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().canonicalize().unwrap().join("Clover été");
        let folder = PathBuf::from(folder.to_str().unwrap().trim_start_matches(r"\\?\"));
        let mut texts = Texts::new();
        for (name, text) in files {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            texts.insert(path, (*text).to_owned());
        }
        let data = place.path().join("data");
        let options = Options::default();
        let sources: Vec<_> = texts.keys().filter(|it| !is_header(it)).cloned().collect();
        database::write(&data, &compiler, &options, &folder, &sources, &[]).unwrap();
        let (send, events) = channel();
        let on_event = move |event| drop(send.send(event));
        let server =
            clangd::start(&program, &compiler, &folder, &data, true, true, on_event).unwrap();
        let signs = loop {
            if let Event::Ready(capabilities) = next(&events) {
                break Signs::of(&capabilities);
            }
        };
        let mut left = HashSet::new();
        for (path, text) in &texts {
            let uri = clangd::uri(path).unwrap();
            let kind = if path.extension().unwrap().len() > 1 {
                "cpp"
            } else {
                "c"
            };
            let document = TextDocumentItem::new(uri.clone(), kind.into(), 1, text.clone());
            server.notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                text_document: document,
            });
            left.insert(path.clone());
        }
        // It knows who uses what once it has read each file.
        while !left.is_empty() {
            if let Event::Diagnostics(problems) = next(&events) {
                left.remove(&clangd::path(&problems.uri).unwrap());
            }
        }
        Some(Self {
            server,
            signs,
            compiler,
            folder,
            texts,
            _place: place,
        })
    }

    fn file(&self, name: &str) -> moving::File {
        let path = self.folder.join(name);
        let is_cpp = self
            .texts
            .keys()
            .any(|path| path.extension().unwrap().len() > 1);
        moving::File {
            text: self.texts.get(&path).cloned().unwrap_or_default(),
            is_header: is_header(&path),
            is_cpp,
            path,
        }
    }

    /// Moves what is called so to another file.
    fn change(&self, from: &str, names: &[&str], to: &str) -> Result<Texts, String> {
        let from = self.file(from);
        let uri = clangd::uri(&from.path).unwrap();
        let symbols = self
            .server
            .request::<request::DocumentSymbolRequest>(DocumentSymbolParams {
                text_document: TextDocumentIdentifier::new(uri.clone()),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            });
        let mut known = outline::names(symbols.wait().unwrap());
        outline::add_macros(&mut known, &from.text);
        let texts: Vec<_> = self.texts.clone().into_iter().collect();
        let mut moving = Moving {
            pieces: moving::pieces(&from.text, &known),
            from,
            graph: Graph::new(&texts, &[], |_| false),
            ..Moving::default()
        };
        for name in names {
            let piece = moving.pieces.iter().position(|piece| piece.name == *name);
            moving
                .chosen
                .insert(piece.unwrap_or_else(|| panic!("{name} in {known:#?}")));
        }
        moving.add_twins();
        wait(moving.read(&self.server, &self.signs, &uri, self))?;
        let header = Path::new(to).with_extension("h");
        let header = self.file(header.to_str().unwrap());
        let header = self.texts.contains_key(&header.path).then_some(&header);
        let others: HashMap<_, _> = self.texts.clone().into_iter().collect();
        let changes = moving.plan(&self.file(to), header, &others)?;
        let mut texts = self.texts.clone();
        texts.extend(changes);
        Ok(texts)
    }

    fn output(&self, texts: &Texts) -> String {
        for (path, text) in texts {
            fs::write(path, text).unwrap();
        }
        let shown = || {
            let shown = texts
                .iter()
                .map(|(path, text)| format!("== {}\n{text}", path.display()));
            shown.collect::<String>()
        };
        let is_main = |path: &&PathBuf| path.file_stem().unwrap() == "main";
        let main = texts.keys().find(is_main).unwrap();
        let files: Vec<_> = texts.keys().filter(|it| !is_header(it)).cloned().collect();
        let built = build(&Request {
            compiler: &self.compiler,
            options: &Options::default(),
            main,
            files: &files,
            folder: &self.folder,
            output: &self.folder.join("built"),
            stop: &AtomicBool::new(false),
        })
        .unwrap();
        let Outcome::Built {
            program, warnings, ..
        } = built
        else {
            panic!("{}\n{built:#?}", shown());
        };
        assert!(warnings.is_empty(), "{}\n{warnings:#?}", shown());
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

    /// The program does the same afterwards, and these files are exactly so.
    fn keeps(&self, from: &str, names: &[&str], to: &str, expected: &[(&str, &str)]) {
        let texts = self
            .change(from, names, to)
            .unwrap_or_else(|why| panic!("{why}"));
        for (name, text) in expected {
            assert_eq!(texts[&self.folder.join(name)], *text, "{name}");
        }
        assert_eq!(self.output(&self.texts), self.output(&texts));
    }

    fn refuses(&self, from: &str, names: &[&str], to: &str, words: &str) {
        match self.change(from, names, to) {
            Ok(texts) => panic!("{texts:#?}"),
            Err(why) => assert!(why.contains(words), "{why}"),
        }
    }
}

const BOATS: &[(&str, &str)] = &[
    (
        "main.c",
        "#include <stdio.h>\n#include <math.h>\n#include \"boat.h\"\n\n#define KNOTS 1.94\n#define LIMIT 9\n\n// The larger one.\nstatic int larger(int a, int b)\n{\n    return a > b ? a : b;\n}\n\n/* How fast it goes.\n\n   In knots. */\nstatic double speed(const Boat *boat)\n{\n    return sqrt(larger(boat->length, LIMIT)) * KNOTS;\n}\n\nstatic void hello(void);\n\nint main(void)\n{\n    Boat boat = {4, 2};\n    hello();\n    printf(\"%.2f %d\\n\", speed(&boat), LIMIT);\n    show(&boat);\n    return 0;\n}\n\nstatic void hello(void)\n{\n    puts(\"hello\");\n}\n",
    ),
    (
        "boat.h",
        "#ifndef BOAT_H\n#define BOAT_H\n\n/// A boat.\ntypedef struct {\n    int length;\n    int sails;\n} Boat;\n\nvoid show(const Boat *boat);\n\n#endif\n",
    ),
    (
        "boat.c",
        "#include \"boat.h\"\n\n#include <stdio.h>\n\nvoid show(const Boat *boat)\n{\n    printf(\"%d sails\\n\", boat->sails);\n}\n",
    ),
    ("tools.h", "#pragma once\n"),
    ("tools.c", "#include \"tools.h\"\n"),
    ("empty.c", ""),
    ("types.h", "#ifndef TYPES_H\n#define TYPES_H\n\n#endif\n"),
];

#[test]
fn moves_functions_to_a_source() {
    let Some(project) = Project::new(BOATS) else {
        return;
    };
    // Its helper comes along, the header beside it gets the declaration.
    project.keeps(
        "main.c",
        &["larger"],
        "tools.h",
        &[("tools.h", "#pragma once\n\n// The larger one.\nstatic inline int larger(int a, int b)\n{\n    return a > b ? a : b;\n}\n")],
    );
    project.refuses("main.c", &["speed"], "tools.c", "“speed” uses “LIMIT”");
    project.keeps(
        "main.c",
        &["hello"],
        "tools.c",
        &[
            ("tools.h", "#pragma once\n\nvoid hello(void);\n"),
            ("tools.c", "#include \"tools.h\"\n#include <stdio.h>\n\nvoid hello(void)\n{\n    puts(\"hello\");\n}\n"),
        ],
    );
    // Without a header, the declaration stays.
    let texts = project.change("main.c", &["hello"], "empty.c").unwrap();
    let main = &texts[&project.folder.join("main.c")];
    assert!(
        main.contains("}\n\nvoid hello(void);\n\nint main"),
        "{main}"
    );
    assert!(main.ends_with("return 0;\n}\n"), "{main}");
    project.keeps("main.c", &["hello"], "empty.c", &[]);
    // What a header declares needs nothing else.
    project.keeps(
        "boat.c",
        &["show"],
        "empty.c",
        &[
            ("empty.c", "#include <stdio.h>\n#include \"boat.h\"\n\nvoid show(const Boat *boat)\n{\n    printf(\"%d sails\\n\", boat->sails);\n}\n"),
            ("boat.c", "#include \"boat.h\"\n\n#include <stdio.h>\n"),
        ],
    );
    project.refuses("boat.c", &["show"], "types.h", "belongs in a source file");
}

#[test]
fn takes_helpers_along() {
    let mut files = BOATS.to_vec();
    let main = files[0].1.replace(", LIMIT);\n    show", ", 9);\n    show");
    files[0].1 = &main;
    let Some(project) = Project::new(&files) else {
        return;
    };
    project.keeps(
        "main.c",
        &["speed"],
        "tools.c",
        &[
            ("tools.h", "#pragma once\n\n#include \"boat.h\"\n\ndouble speed(const Boat *boat);\n"),
            ("tools.c", "#include \"tools.h\"\n#include <math.h>\n#include \"boat.h\"\n\n#define KNOTS 1.94\n#define LIMIT 9\n\n// The larger one.\nstatic int larger(int a, int b)\n{\n    return a > b ? a : b;\n}\n\n/* How fast it goes.\n\n   In knots. */\ndouble speed(const Boat *boat)\n{\n    return sqrt(larger(boat->length, LIMIT)) * KNOTS;\n}\n"),
        ],
    );
}

#[test]
fn moves_types_between_headers() {
    let Some(project) = Project::new(BOATS) else {
        return;
    };
    project.keeps(
        "boat.h",
        &["Boat"],
        "types.h",
        &[
            ("types.h", "#ifndef TYPES_H\n#define TYPES_H\n\n/// A boat.\ntypedef struct {\n    int length;\n    int sails;\n} Boat;\n\n#endif\n"),
            ("boat.h", "#ifndef BOAT_H\n#define BOAT_H\n\n#include \"types.h\"\n\nvoid show(const Boat *boat);\n\n#endif\n"),
        ],
    );
    project.refuses("boat.h", &["Boat"], "boat.c", "Choose a header");
    project.keeps("main.c", &["LIMIT"], "types.h", &[]);
}

#[test]
fn moves_code_of_cpp() {
    let files = [
        (
            "src/main.cpp",
            "#include \"world.hpp\"\n#include <iostream>\n#include <string>\n\nnamespace {\nint twice(int n) { return n * 2; }\n}\n\nnamespace game {\n\nenum class Kind { calm, wild };\n\n// Its name.\nstatic std::string name(Kind kind) {\n    return kind == Kind::calm ? \"calm\" : \"wild\";\n}\n\ntemplate <typename T>\nT most(T a, T b) {\n    return a > b ? a : b;\n}\n\nvoid World::grow() { size = most(size, 2) + 1; }\n\n} // namespace game\n\nint main() {\n    game::World world;\n    world.grow();\n    std::cout << game::name(game::Kind::wild) << twice(world.size) << '\\n';\n}\n",
        ),
        (
            "src/world.hpp",
            "#pragma once\n\nnamespace game {\n\nclass World {\n  public:\n    int size = 1;\n    void grow();\n};\n\n}\n",
        ),
        (
            "src/world.cpp",
            "#include \"world.hpp\"\n\nnamespace game {\n\n}\n",
        ),
        ("src/more.hpp", "#pragma once\n"),
    ];
    let Some(project) = Project::new(&files) else {
        return;
    };
    // A template that only it uses comes along.
    project.keeps(
        "src/main.cpp",
        &["World::grow"],
        "src/world.cpp",
        &[("src/world.cpp", "#include \"world.hpp\"\n\nnamespace game {\n\ntemplate <typename T>\nT most(T a, T b) {\n    return a > b ? a : b;\n}\n\nvoid World::grow() { size = most(size, 2) + 1; }\n\n}\n")],
    );
    project.keeps(
        "src/main.cpp",
        &["Kind", "name"],
        "src/more.hpp",
        &[("src/more.hpp", "#pragma once\n\n#include <string>\n\nnamespace game {\n\nenum class Kind { calm, wild };\n\n// Its name.\nstatic inline std::string name(Kind kind) {\n    return kind == Kind::calm ? \"calm\" : \"wild\";\n}\n\n}\n")],
    );
    project.refuses("src/main.cpp", &["twice"], "src/more.hpp", "without a name");
    project.refuses(
        "src/main.cpp",
        &["twice"],
        "src/world.cpp",
        "also used in main.cpp",
    );
}

#[test]
fn finds_the_right_place_or_refuses() {
    let files = [
        (
            "main.c",
            "#include \"all.h\"\n#include <stdio.h>\n\nint one = 1, two = 2;\n\n#if 1\nstatic int hidden(void) { return 1; }\n#endif\n\nstatic int count;\n\nstatic int counted(void) { return ++count; }\n\nstatic int clash(void) { return 5; }\n\nint main(void)\n{\n    printf(\"%d %d %d\\n\", used(), counted() + count, half(8));\n    return hidden() + clash() + one + two;\n}\n",
        ),
        (
            "all.h",
            "#ifndef ALL_H\n#define ALL_H\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n\n#define TWO 2\n\n// Only one file needs it.\nstruct Pair {\n    int a, b;\n};\n\nstatic inline int half(int n) { return n / TWO; }\n\nint used(void);\n\n#ifdef __cplusplus\n}\n#endif\n#endif\n",
        ),
        (
            "used.c",
            "#include \"all.h\"\n\n// clash is only a word here.\nint used(void)\n{\n    struct Pair pair = {1, 2};\n    return pair.a + pair.b;\n}\n",
        ),
        (
            "other.c",
            "static int clash = 3;\nint other(void) { return clash; }\n",
        ),
        ("low.h", "#pragma once\n"),
    ];
    let Some(project) = Project::new(&files) else {
        return;
    };
    // Its only user needs it above.
    project.keeps(
        "all.h",
        &["Pair"],
        "used.c",
        &[("used.c", "#include \"all.h\"\n\n// Only one file needs it.\nstruct Pair {\n    int a, b;\n};\n\n// clash is only a word here.\nint used(void)\n{\n    struct Pair pair = {1, 2};\n    return pair.a + pair.b;\n}\n")],
    );
    // A function of a header becomes one of a source file, and the header still has it.
    project.keeps("all.h", &["half"], "used.c", &[]);
    let texts = project.change("all.h", &["half"], "used.c").unwrap();
    let header = &texts[&project.folder.join("all.h")];
    assert!(
        header.contains("};\n\nint half(int n);\n\nint used"),
        "{header}"
    );
    // Its macro stays in the old header, which nobody includes from there.
    project.keeps("all.h", &["half"], "low.h", &[]);
    let texts = project.change("main.c", &["count", "counted"], "low.h");
    assert!(texts.unwrap_err().contains("“count” is a variable"));
    project.refuses("main.c", &["counted"], "used.c", "uses “count”");
    project.refuses("main.c", &["one"], "used.c", "shares a line");
    project.refuses("main.c", &["hidden"], "used.c", "“#if”");
    project.refuses("main.c", &["clash"], "other.c", "already uses the name");
    project.refuses("main.c", &["clash"], "main.c", "already");
    project.keeps("main.c", &["clash"], "all.h", &[]);
    let texts = project.change("main.c", &["clash"], "all.h").unwrap();
    let header = &texts[&project.folder.join("all.h")];
    assert!(
        header.contains("static inline int clash(void) { return 5; }\n\n#ifdef __cplusplus\n}"),
        "{header}"
    );
}

#[test]
fn never_makes_headers_need_each_other() {
    let files = [
        (
            "main.c",
            "#include \"b.h\"\n\nint main(void)\n{\n    Outer outer = {{SIZE}};\n    return outer.inner.size;\n}\n",
        ),
        (
            "a.h",
            "#pragma once\n\n#define SIZE 4\n\ntypedef struct {\n    int size;\n} Inner;\n\nstatic const int big[SIZE] = {1};\n",
        ),
        (
            "b.h",
            "#pragma once\n\n#include \"a.h\"\n\ntypedef struct {\n    Inner inner;\n} Outer;\n",
        ),
        ("c.h", "#pragma once\n"),
    ];
    let Some(project) = Project::new(&files) else {
        return;
    };
    // The one below would have to include the one above.
    project.refuses("a.h", &["SIZE"], "b.h", "would need each other");
    project.keeps("b.h", &["Outer"], "a.h", &[]);
    project.keeps("b.h", &["Outer"], "c.h", &[]);
    project.keeps("a.h", &["SIZE"], "c.h", &[]);
}

#[test]
fn keeps_the_names_of_cpp_open() {
    let files = [
        (
            "main.cpp",
            "#include <iostream>\nusing namespace std;\n\nvoid say(const string &words) { cout << words << endl; }\n\nint plain(int n) { return n + 1; }\n\nint main() {\n    say(\"hello\");\n    return plain(1);\n}\n",
        ),
        ("say.cpp", ""),
        ("say.hpp", "#pragma once\n"),
    ];
    let Some(project) = Project::new(&files) else {
        return;
    };
    project.keeps("main.cpp", &["say"], "say.cpp", &[]);
    let texts = project.change("main.cpp", &["say"], "say.cpp").unwrap();
    let source = &texts[&project.folder.join("say.cpp")];
    assert!(
        source.contains("\n\nusing namespace std;\n\nvoid say("),
        "{source}"
    );
    project.keeps("main.cpp", &["plain"], "say.cpp", &[]);
}

fn wait<T>(work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(done) = work.as_mut().poll(&mut context) {
            return done;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Which headers go, and what is left above the code.
fn tidied(project: &Project, name: &str) -> (Vec<String>, String) {
    let file = project.file(name);
    let uri = clangd::uri(&file.path).unwrap();
    let found = wait(origins(&project.server, &project.signs, &uri, &file.text)).unwrap();
    let names: Vec<_> = found
        .into_iter()
        .map(|it| includes::Name {
            word: it.word,
            header: it.header,
            places: it.places,
        })
        .collect();
    let language = if file.is_cpp {
        Language::Cpp
    } else {
        Language::C
    };
    let answer = includes::tidy(
        &includes::Question {
            compiler: project.compiler.clone(),
            language,
            flags: Options::default().compile_flags(&project.compiler, language),
            folder: project.folder.clone(),
            path: file.path,
            text: file.text,
            place: project._place.path().join("includes"),
        },
        &names,
    );
    let answer = answer.unwrap();
    let above = answer.text.split("\n\n").next().unwrap().to_owned();
    (answer.removed, above)
}

#[test]
fn finds_headers_that_nothing_needs() {
    let Some(project) = Project::new(&[
        (
            "shape.h",
            "#pragma once\n#include <math.h>\nstruct Shape { double side; };\ndouble area(struct Shape shape);\n",
        ),
        ("old.h", "#pragma once\nint old(void);\n"),
        ("limits_of_us.h", "#pragma once\n#define MOST 12\n"),
        ("changes.h", "#pragma once\n#pragma pack(1)\n"),
        (
            "system.c",
            "#include <string.h>\n#include <time.h>\n\n#ifdef NOWHERE\nint how_long(void) { return (int)strlen(\"a\"); }\n#endif\nint one;\n",
        ),
        (
            "shape.c",
            "#include \"shape.h\"\n#include \"old.h\"\n\ndouble area(struct Shape shape) { return shape.side * shape.side; }\n",
        ),
        (
            "main.c",
            "#include <string.h>\n#include <stdlib.h>\n#include <stdio.h>\n#include <time.h>\n#include <stdio.h>\n#include \"shape.h\"\n#include \"old.h\"\n#include \"limits_of_us.h\"\n#include \"changes.h\"\n\nstruct Pair { char one; double two; };\n\nint main(void) {\n    struct Shape all[MOST] = {{2}};\n    size_t count = sizeof all / sizeof *all;\n    if (sizeof(struct Pair) != 9) return EXIT_FAILURE;\n    printf(\"%f %zu\\n\", area(all[0]), count);\n    return EXIT_SUCCESS;\n}\n",
        ),
    ]) else {
        return;
    };
    let (removed, above) = tidied(&project, "main.c");
    assert_eq!(
        removed,
        ["<string.h>", "<time.h>", "<stdio.h>", "\"old.h\""]
    );
    assert_eq!(
        above,
        "#include <stdio.h>\n#include <stdlib.h>\n#include \"shape.h\"\n#include \"limits_of_us.h\"\n#include \"changes.h\""
    );
    assert_eq!(tidied(&project, "shape.c").0, ["\"old.h\""]);
    // Code for another system may need what nothing needs here.
    assert_eq!(tidied(&project, "system.c").0, ["<time.h>"]);
}

#[test]
fn finds_headers_that_nothing_needs_in_cpp() {
    let Some(project) = Project::new(&[
        (
            "point.hpp",
            "#pragma once\n#include <iostream>\nstruct Point { int x; };\ninline std::ostream& operator<<(std::ostream& to, Point it) { return to << it.x; }\n",
        ),
        (
            "main.cpp",
            "#include <vector>\n#include <string>\n#include <iostream>\n#include <map>\n#include <algorithm>\n#include <iomanip>\n#include <functional>\n#include <memory>\n#include \"point.hpp\"\n\nint main() {\n    std::vector<std::string> names{\"b\", \"a\"};\n    std::sort(names.begin(), names.end());\n    auto one = std::make_unique<Point>(Point{3});\n    std::cout << std::setw(4) << names[0] << *one << \"\\n\";\n}\n",
        ),
        (
            "list.cpp",
            "#include <list>\n#include <set>\n#include <iostream>\n\nstd::size_t count(const std::list<int>& all) { return all.size(); }\n",
        ),
    ]) else {
        return;
    };
    let (removed, above) = tidied(&project, "main.cpp");
    assert_eq!(removed, ["<map>", "<functional>"]);
    assert_eq!(
        above,
        "#include <algorithm>\n#include <iomanip>\n#include <iostream>\n#include <memory>\n#include <string>\n#include <vector>\n#include \"point.hpp\""
    );
    assert_eq!(tidied(&project, "list.cpp").0, ["<set>", "<iostream>"]);
}
