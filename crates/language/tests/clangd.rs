//! Asks a real clangd about a small project, in a folder with a space and accents.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use clover_language::advice::{self, Rules, Topic};
use clover_language::format::{Style, stand_in};
use clover_language::hierarchy::{self, Signs};
use clover_language::meaning::{Legend, Meaning};
use clover_language::outline::{self, Kind};
use clover_language::server::{Event, Failure, Server};
use clover_language::{clangd, convert, database};
use clover_toolchain::compiler;
use clover_toolchain::language::Language;
use clover_toolchain::options::Options;
use lsp_types::notification::{DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument};
use lsp_types::*;

const MAIN: &str = "#include <vector>\n#include \"shape.h\"\n\nint main() {\n    std::vector<int> été{1, 2};\n    return area(été.size(), 3);\n}\n";
const HEADER: &str =
    "#pragma once\n\n/// How large a rectangle is.\nint area(int width, int height);\n";
const SHAPE: &str =
    "#include \"shape.h\"\n\nint area(int width, int height) {\n    return width * height;\n}\n";

struct Project {
    server: Server,
    events: mpsc::Receiver<Event>,
    folder: PathBuf,
    _place: tempfile::TempDir,
}

/// Linux systems without clangd are fine, but the app promises it everywhere else.
fn open() -> Option<Project> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let compilers = compiler::find_all(Path::new(&included), Path::new(""));
    let compiler = compilers.first().expect("a compiler");
    let Some(program) = clangd::find(compiler) else {
        if !cfg!(target_os = "linux") {
            panic!("clangd is missing");
        }
        eprintln!("no clangd here, so nothing was tried");
        return None;
    };
    let place = tempfile::tempdir().unwrap();
    let folder = place.path().canonicalize().unwrap().join("Clover été");
    // Windows writes such paths with a start that no other program understands.
    let folder = PathBuf::from(folder.to_str().unwrap().trim_start_matches(r"\\?\"));
    fs::create_dir(&folder).unwrap();
    let files: Vec<_> = [
        ("main.cpp", MAIN),
        ("shape.cpp", SHAPE),
        ("shape.h", HEADER),
    ]
    .map(|(name, text)| {
        fs::write(folder.join(name), text).unwrap();
        folder.join(name)
    })
    .into();
    let data = place.path().join("data");
    let options = Options::default();
    assert!(database::write(&data, compiler, &options, &folder, &files, &[]).unwrap());
    assert!(!database::write(&data, compiler, &options, &folder, &files, &[]).unwrap());
    let (send, events) = mpsc::channel();
    let server = clangd::start(
        &program,
        compiler,
        &folder,
        &data,
        true,
        true,
        move |event| {
            let _ = send.send(event);
        },
    )
    .unwrap();
    let project = Project {
        server,
        events,
        folder,
        _place: place,
    };
    project.show("main.cpp", "cpp", MAIN);
    Some(project)
}

impl Project {
    fn uri(&self, name: &str) -> Uri {
        clangd::uri(&self.folder.join(name)).unwrap()
    }

    fn show(&self, name: &str, language: &str, text: &str) {
        self.server
            .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                text_document: TextDocumentItem::new(
                    self.uri(name),
                    language.into(),
                    1,
                    text.into(),
                ),
            });
    }

    fn at(&self, name: &str, line: u32, character: u32) -> TextDocumentPositionParams {
        TextDocumentPositionParams {
            text_document: TextDocumentIdentifier::new(self.uri(name)),
            position: Position::new(line, character),
        }
    }

    fn capabilities(&self) -> ServerCapabilities {
        loop {
            match self.events.recv_timeout(Duration::from_secs(60)) {
                Ok(Event::Ready(capabilities)) => return *capabilities,
                Ok(_) => {}
                Err(_) => panic!("clangd said nothing"),
            }
        }
    }

    fn mistakes(&self, version: i32) -> Vec<Diagnostic> {
        loop {
            match self.events.recv_timeout(Duration::from_secs(60)) {
                Ok(Event::Diagnostics(found)) if found.version == Some(version) => {
                    return found.diagnostics;
                }
                Ok(Event::Ended) | Err(_) => panic!("clangd said nothing"),
                Ok(_) => {}
            }
        }
    }
}

#[test]
fn finds_mistakes_and_knows_names() {
    let Some(project) = open() else { return };
    assert_eq!(project.mistakes(1), []);

    // What was written above a function in a header comes once clangd has read the
    // project in the background. The position counts letters: é is one.
    let started = Instant::now();
    loop {
        let hover = project
            .server
            .request::<request::HoverRequest>(HoverParams {
                text_document_position_params: project.at("main.cpp", 5, 13),
                work_done_progress_params: Default::default(),
            })
            .wait()
            .unwrap()
            .expect("an explanation");
        let HoverContents::Markup(text) = hover.contents else {
            panic!("{hover:?}")
        };
        assert!(text.value.contains("int area(int width, int height)"));
        if text.value.contains("How large a rectangle is") {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "{}",
            text.value
        );
        std::thread::sleep(Duration::from_millis(200));
    }

    let wrong = MAIN.replace("3)", "wrong)");
    project
        .server
        .notify::<DidChangeTextDocument>(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier::new(project.uri("main.cpp"), 2),
            content_changes: vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: wrong,
            }],
        });
    let mistakes = project.mistakes(2);
    assert_eq!(mistakes.len(), 1, "{mistakes:?}");
    assert!(mistakes[0].message.contains("wrong"));
    assert_eq!(mistakes[0].range.start, Position::new(5, 28));
}

#[test]
fn completes_and_finds_and_renames_in_other_files() {
    let Some(project) = open() else { return };
    project.mistakes(1);
    let answer = project
        .server
        .request::<request::Completion>(CompletionParams {
            text_document_position: project.at("main.cpp", 5, 22),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: None,
        })
        .wait()
        .unwrap();
    let Some(CompletionResponse::List(list)) = answer else {
        panic!("{answer:?}")
    };
    assert!(
        list.items.iter().any(|item| item.label.contains("size")),
        "{:?}",
        list.items
    );

    // The definition is in a file that isn't open, which clangd reads in the background.
    let started = Instant::now();
    loop {
        let found = project
            .server
            .request::<request::GotoDefinition>(GotoDefinitionParams {
                text_document_position_params: project.at("main.cpp", 5, 13),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            })
            .wait()
            .unwrap();
        let Some(GotoDefinitionResponse::Array(places)) = found else {
            panic!("{found:?}")
        };
        if clangd::path(&places[0].uri) == Some(project.folder.join("shape.cpp")) {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{places:?}");
        std::thread::sleep(Duration::from_millis(200));
    }

    let edit = project
        .server
        .request::<request::Rename>(RenameParams {
            text_document_position: project.at("main.cpp", 5, 13),
            new_name: "surface".into(),
            work_done_progress_params: Default::default(),
        })
        .wait()
        .unwrap()
        .expect("changes");
    let changed = match edit.document_changes {
        Some(DocumentChanges::Edits(edits)) => edits.len(),
        _ => edit.changes.unwrap_or_default().len(),
    };
    assert_eq!(changed, 3);
    let refused = project
        .server
        .request::<request::Rename>(RenameParams {
            text_document_position: project.at("main.cpp", 5, 13),
            new_name: "int".into(),
            work_done_progress_params: Default::default(),
        })
        .wait();
    assert!(matches!(refused, Err(Failure::Refused(_))), "{refused:?}");
    // Nothing of ours is left in the project.
    assert_eq!(fs::read_dir(&project.folder).unwrap().count(), 3);
}

#[test]
fn notices_files_that_changed_on_the_disk() {
    let Some(project) = open() else { return };
    project.mistakes(1);
    let uses = || {
        let answer = project
            .server
            .request::<request::References>(ReferenceParams {
                text_document_position: project.at("main.cpp", 5, 13),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
                context: ReferenceContext {
                    include_declaration: true,
                },
            });
        let mut lines: Vec<_> = answer.wait().unwrap().unwrap_or_default();
        lines.sort_by_key(|place| place.uri.to_string());
        let lines = lines.into_iter().map(|place| place.range.start.line);
        lines.collect::<Vec<_>>()
    };
    let wait_for = |lines: &[u32]| {
        let started = Instant::now();
        while uses() != lines {
            assert!(started.elapsed() < Duration::from_secs(60), "{:?}", uses());
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let line = |text: &str| {
        text.lines()
            .position(|line| line.contains("area("))
            .unwrap() as u32
    };
    let (main, shape, header) = (line(MAIN), line(SHAPE), line(HEADER));
    wait_for(&[main, shape, header]);
    // It only looks at a closed file once, so the app opens those that changed.
    fs::write(project.folder.join("shape.h"), "\n".to_owned() + HEADER).unwrap();
    fs::write(project.folder.join("shape.cpp"), "\n\n".to_owned() + SHAPE).unwrap();
    project.show("shape.h", "cpp", &("\n".to_owned() + HEADER));
    project.show("shape.cpp", "cpp", &("\n\n".to_owned() + SHAPE));
    wait_for(&[main, shape + 2, header + 1]);
}

#[test]
fn says_when_a_program_is_no_server() {
    let (send, events) = mpsc::channel();
    let program = if cfg!(windows) { "whoami" } else { "true" };
    let server = Server::start(
        std::process::Command::new(program),
        serde_json::to_value(InitializeParams::default()).unwrap(),
        move |event| {
            let _ = send.send(event);
        },
    )
    .unwrap();
    let event = events.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(matches!(event, Event::Ended), "{event:?}");
    let answer = server.request::<request::Shutdown>(()).wait();
    assert_eq!(answer, Err(Failure::Gone));
}

#[test]
fn ends_at_once_when_it_is_busy() {
    let Some(project) = open() else { return };
    // Reading this takes seconds.
    let text = "#include <iostream>\n#include <regex>\n#include <map>\nint x;\n";
    project.show("busy.cpp", "cpp", text);
    let started = std::time::Instant::now();
    project.server.end();
    assert!(started.elapsed() < Duration::from_secs(2));
    loop {
        match project.events.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Ended) => break,
            Ok(_) => {}
            Err(_) => panic!("clangd goes on"),
        }
    }
}

#[test]
fn explains_the_parameters_of_a_call() {
    let Some(project) = open() else { return };
    let text = MAIN.replace("int main() {", "int main() {\n    area(1, ");
    project.show("call.cpp", "cpp", &text);
    let row = text[..text.find("area(1, ").unwrap()].matches('\n').count() as u32;
    let ask = || {
        project
            .server
            .request::<request::SignatureHelpRequest>(SignatureHelpParams {
                context: None,
                text_document_position_params: project.at("call.cpp", row, 12),
                work_done_progress_params: Default::default(),
            })
    };
    let found = convert::signatures(ask().wait().unwrap().expect("an answer"));
    assert_eq!(found.len(), 1, "{found:?}");
    let parameter = found[0].parameter.clone().expect("a parameter");
    assert_eq!(&found[0].text[parameter], "int height");
}

#[test]
fn formats_with_our_style_or_that_of_the_project() {
    let Some(project) = open() else { return };
    let code = "#include <stdio.h>\n#include <assert.h>\nint  main( ){\nif(1){puts(\"é\");}\n}\n";
    let format = |file: &Path| {
        let document = || TextDocumentIdentifier::new(clangd::uri(file).unwrap());
        let uri = document().uri;
        let shown = TextDocumentItem::new(uri, "c".into(), 1, code.into());
        project
            .server
            .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                text_document: shown,
            });
        let answer = project
            .server
            .request::<request::Formatting>(DocumentFormattingParams {
                text_document: document(),
                options: Default::default(),
                work_done_progress_params: Default::default(),
            });
        project
            .server
            .notify::<DidCloseTextDocument>(DidCloseTextDocumentParams {
                text_document: document(),
            });
        convert::apply(code, &answer.wait().unwrap().unwrap_or_default())
    };
    let body = |indent: &str| {
        format!(
            "#include <stdio.h>\n#include <assert.h>\nint main() {{\n{indent}if (1) {{\n\
             {indent}{indent}puts(\"é\");\n{indent}}}\n}}\n"
        )
    };
    let data = project.folder.with_file_name("data");
    for (tabs, indent) in [(false, "    "), (true, "\t")] {
        let style = Style { width: 4, tabs };
        let file = stand_in(&data, style, false).unwrap();
        // Twice, because the second time clangd knows the name.
        assert_eq!(format(&file), body(indent));
        assert_eq!(format(&file), body(indent));
    }
    let style = "BasedOnStyle: LLVM\nIndentWidth: 1\nSortIncludes: Never\n";
    fs::write(project.folder.join(".clang-format"), style).unwrap();
    assert_eq!(format(&project.folder.join("other.c")), body(" "));
}

/// The program of a notebook is on no disk and on no list.
#[test]
fn reads_a_program_that_is_only_told() {
    let Some(project) = open() else { return };
    assert_eq!(project.mistakes(1), []);
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let compilers = compiler::find_all(Path::new(&included), Path::new(""));
    let options = Options {
        defines: vec!["WIDTH=7".into()],
        extra: vec![format!("-iquote{}", project.folder.display())],
        ..Options::default()
    };
    let name = "nowhere/notebook.cpp";
    let file = project.folder.join(name);
    database::tell(
        &project.server,
        &compilers[0],
        &options,
        &project.folder,
        &file,
    );
    let text = "#include \"shape.h\"\nint main() { return area(WIDTH, 2); }\n";
    let shown = TextDocumentItem::new(project.uri(name), "cpp".into(), 5, text.into());
    let open = DidOpenTextDocumentParams {
        text_document: shown,
    };
    project.server.notify::<DidOpenTextDocument>(open);
    assert_eq!(project.mistakes(5), []);

    // Files of the project change with it.
    let started = Instant::now();
    loop {
        let edit = project.server.request::<request::Rename>(RenameParams {
            text_document_position: project.at(name, 1, 21),
            new_name: "space".into(),
            work_done_progress_params: Default::default(),
        });
        let changes = convert::changes(edit.wait().unwrap().unwrap()).unwrap();
        let mut names: Vec<_> = changes
            .iter()
            .map(|(path, _)| path.file_name().unwrap().to_string_lossy())
            .collect();
        names.sort();
        // The other files are read in the background.
        if names == ["main.cpp", "notebook.cpp", "shape.cpp", "shape.h"] {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{names:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A header that no source file is like.
#[test]
fn reads_a_header_with_the_options_it_was_told() {
    let Some(project) = open() else { return };
    assert_eq!(project.mistakes(1), []);
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let compilers = compiler::find_all(Path::new(&included), Path::new(""));
    let options = Options {
        defines: vec!["WIDTH=7".into()],
        ..Options::default()
    };
    let file = project.folder.join("alone.h");
    let (server, folder) = (&project.server, &project.folder);
    database::tell_as(
        server,
        &compilers[0],
        &options,
        folder,
        &file,
        Language::Cpp,
    );
    let text = "#pragma once\n#include <compare> // IWYU pragma: keep\nstruct A {\n    int x = WIDTH;\n    auto operator<=>(const A &) const = default;\n};\n";
    let shown = TextDocumentItem::new(project.uri("alone.h"), "cpp".into(), 5, text.into());
    let open = DidOpenTextDocumentParams {
        text_document: shown,
    };
    server.notify::<DidOpenTextDocument>(open);
    assert_eq!(project.mistakes(5), []);
}

#[test]
fn gives_the_advice_that_a_project_chose() {
    let Some(project) = open() else { return };
    project.mistakes(1);
    let code = "#include <cstdlib>\n\ndouble half(int n) { return n / 2; }\nvoid drop(char* p) { if (p != NULL) free(p); }\n";
    let found = |name: &str| {
        project.show(name, "cpp", code);
        let found = project.mistakes(1);
        let rules = found.iter().filter_map(advice::rule);
        rules.map(str::to_owned).collect::<Vec<_>>()
    };
    // The usual one, without a file.
    assert_eq!(found("first.cpp"), ["bugprone-integer-division"]);

    let mut rules = Rules::default();
    rules.choose(Topic::Modern, true);
    let file = project.folder.join("modern").join(advice::FILE_NAME);
    fs::create_dir(file.parent().unwrap()).unwrap();
    fs::write(&file, rules.put("")).unwrap();
    assert_eq!(found("modern/second.cpp"), ["modernize-use-nullptr"]);
    assert_eq!(
        advice::own_file(&file.with_file_name("second.cpp")),
        Some(file)
    );
}

#[test]
fn lists_the_names_of_a_file_and_of_the_project() {
    let Some(project) = open() else { return };
    let code = "namespace deep {\ntypedef struct {\n    int a;\n} Pair;\ntypedef struct Node {\n    struct Node *next;\n} Node;\nenum Color { Red };\nclass Ship {\n    void sail();\n};\n}\nstatic int helper(int a) { return a; }\n";
    project.show("names.cpp", "cpp", code);
    let uri = clangd::uri(&project.folder.join("names.cpp")).unwrap();
    let answer = project
        .server
        .request::<request::DocumentSymbolRequest>(DocumentSymbolParams {
            text_document: TextDocumentIdentifier::new(uri),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
    let names = outline::names(answer.wait().unwrap());
    let found: Vec<_> = names
        .iter()
        .map(|it| (it.depth, it.kind, it.name.as_str(), it.place.start.line))
        .collect();
    let expected = [
        (0, Kind::Namespace, "deep", 0),
        (1, Kind::Type, "Pair", 3),
        (2, Kind::Field, "a", 2),
        (1, Kind::Type, "Node", 4),
        (2, Kind::Field, "next", 5),
        (1, Kind::Enum, "Color", 7),
        (2, Kind::Value, "Red", 7),
        (1, Kind::Type, "Ship", 8),
        (2, Kind::Function, "sail", 9),
        (0, Kind::Function, "helper", 12),
    ];
    assert_eq!(found, expected);
    assert_eq!(names[9].detail, "int (int)");

    let until = Instant::now() + Duration::from_secs(60);
    let find = || {
        let wanted = outline::Wanted {
            query: "area".to_owned(),
            limit: 0,
        };
        let answer = project.server.request::<outline::FindNames>(wanted);
        let found = answer.wait().unwrap().unwrap_or_default().into_iter();
        let own = found.filter_map(|it| clangd::path(&it.location.uri));
        own.filter(|path| path.starts_with(&project.folder)).count()
    };
    // It reads the project in the background.
    while find() == 0 {
        assert!(Instant::now() < until, "area was never found");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn knows_what_a_function_calls() {
    let Some(project) = open() else { return };
    let capabilities = project.capabilities();
    let document = || TextDocumentIdentifier::new(project.uri("main.cpp"));
    let tokens = project
        .server
        .request::<request::SemanticTokensFullRequest>(SemanticTokensParams {
            text_document: document(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
    let names = project
        .server
        .request::<request::DocumentSymbolRequest>(DocumentSymbolParams {
            text_document: document(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
    let Some(SemanticTokensResult::Tokens(tokens)) = tokens.wait().unwrap() else {
        panic!("no tokens");
    };
    let names = outline::names(names.wait().unwrap());
    let body = hierarchy::body(&names, Position::new(3, 4)).unwrap();
    // The size of a vector is no function of the project.
    let calls = Signs::of(&capabilities).calls(&tokens, body);
    assert_eq!(calls, [Position::new(5, 11)]);
}

#[test]
fn knows_how_types_lie_in_the_memory() {
    use clover_language::layout::{self, Owner, Which};
    let Some(project) = open() else { return };
    let text = "struct Base { virtual ~Base(); int id; };\nstruct Ship : Base {\n    char kind;\n    double speed;\n    bool docked;\n    static int count;\n    unsigned a : 3, : 2, b : 7;\n    struct { int x; char y; } pos;\n    union { int i; double d; };\n    int crew[3];\n    void sail();\n};\ntypedef struct { char c; double d; char e; } Pair;typedef Pair Two;\ntemplate <class T> struct Box { T v; };\nunion Any { int n; char c[9]; };\nstruct Text { int size; char letters[]; };\nTwo pair;\nBox<int> box;\nShip *ship;\nAny any;\nText *text;\nint number;\n";
    project.show("ship.cpp", "cpp", text);
    let wait = async |line, column| {
        let mut at = project.at("ship.cpp", line, column);
        let found = loop {
            let found = layout::find(&project.server, at.clone()).await.unwrap()?;
            if found.range.start == at.position {
                break found;
            }
            at.position = found.range.start;
        };
        Some(layout::read(&project.server, Which::In(found)).await)
    };
    let read = |line, column| block_on(wait(line, column));
    let names = |layout: &layout::Layout| -> Vec<_> {
        let parts = layout.parts.iter();
        parts
            .map(|part| (part.name.clone(), part.bits.start))
            .collect()
    };

    let ship = read(18, 7).unwrap().unwrap();
    assert_eq!((ship.name.as_str(), ship.size % 64), ("Ship", 0));
    let found = names(&ship);
    let only: Vec<_> = found.iter().map(|(name, _)| name.as_str()).collect();
    let expected = [
        "kind", "speed", "docked", "a", "unnamed", "b", "pos", "i, d", "crew",
    ];
    assert_eq!(only, expected);
    assert_eq!(ship.pieces()[0].owner, Owner::Parents);
    // Known again by its name, once the text around it is another.
    let known = Which::Known(project.uri("ship.cpp"), "Ship".into());
    assert_eq!(block_on(layout::read(&project.server, known)), Ok(ship));

    let pair = read(16, 6).unwrap().unwrap();
    assert_eq!((pair.name.as_str(), pair.size), ("Pair", 24 * 8));
    assert_eq!(pair.better_order(), Some((vec![1, 0, 2], 16 * 8)));
    let any = read(19, 5).unwrap().unwrap();
    assert_eq!(names(&any), [("n".into(), 0), ("c".into(), 0)]);
    let text = read(20, 7).unwrap().unwrap();
    assert_eq!((text.size, text.parts[1].bits.clone()), (32, 32..32));
    let why = read(17, 10).unwrap().unwrap_err();
    assert!(why.contains("depends on the types"), "{why}");
    assert_eq!(read(21, 5), None);
}

fn block_on<T>(work: impl Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(done) = work.as_mut().poll(&mut context) {
            return done;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn tells_what_an_if_leaves_out() {
    let Some(project) = open() else { return };
    let text = "#define FAST 1\n#if FAST\nint quick;\n#else\nint slow;\nint slower;\n#endif\n";
    project.show("choice.c", "c", text);
    let found = loop {
        match project.events.recv_timeout(Duration::from_secs(60)) {
            Ok(Event::LeftOut(found)) if found.text_document.uri == project.uri("choice.c") => {
                break found;
            }
            Ok(Event::Ended) | Err(_) => panic!("clangd said nothing"),
            Ok(_) => {}
        }
    };
    let lines: Vec<_> = found
        .regions
        .iter()
        .map(|it| (it.start.line, it.end.line))
        .collect();
    assert_eq!(lines, [(4, 5)]);
}

#[test]
fn knows_what_every_name_is() {
    let Some(project) = open() else { return };
    let legend = Legend::of(&project.capabilities());
    let text = "#define TWICE 2\nenum Kind { small };\nstruct Été { int size; };\n\
        int grow(struct Été *it, int by) {\n    auto more = by;\n    \
        return it->size * TWICE + more + small;\n}\n";
    project.show("names.cpp", "cpp", text);
    let tokens = project
        .server
        .request::<request::SemanticTokensFullRequest>(SemanticTokensParams {
            text_document: TextDocumentIdentifier::new(project.uri("names.cpp")),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
    let Some(SemanticTokensResult::Tokens(tokens)) = tokens.wait().unwrap() else {
        panic!("no tokens");
    };
    let lines: Vec<_> = text.lines().collect();
    let names = legend.names(&tokens);
    let named: Vec<_> = names
        .iter()
        .map(|(range, meaning)| {
            let line = lines[range.start.line as usize].chars();
            let count = range.end.character - range.start.character;
            let word: String = line
                .skip(range.start.character as usize)
                .take(count as usize)
                .collect();
            (word, *meaning)
        })
        .collect();
    let has = |word: &str, meaning| {
        let found: Vec<_> = named.iter().filter(|(name, _)| name == word).collect();
        assert!(!found.is_empty(), "{word} is missing in {named:?}");
        assert!(found.iter().all(|(_, it)| *it == meaning), "{found:?}");
    };
    has("TWICE", Meaning::Macro);
    has("small", Meaning::Constant);
    has("Été", Meaning::Type);
    has("size", Meaning::Field);
    has("by", Meaning::Parameter);
    has("grow", Meaning::Function);
    // It stays a keyword, and an ordinary variable has the color of plain code.
    assert!(
        !named
            .iter()
            .any(|(name, _)| name == "auto" || name == "more")
    );
}
