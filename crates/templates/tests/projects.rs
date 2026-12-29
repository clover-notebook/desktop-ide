//! Builds what the templates write, with the compilers of this computer.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_libraries::{Shelf, Watch};
use clover_project::Project;
use clover_templates::{Kind, Wish, change, files, write};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::language::Language;
use clover_toolchain::options::{CStandard, CppStandard, Options, Strictness};

fn wish(kind: Kind, language: Language) -> Wish {
    Wish {
        kind,
        name: "Été 2".into(),
        language,
        has_example: true,
        has_tests: true,
        uses_cmake: false,
        c_standard: CStandard::default(),
        cpp_standard: CppStandard::default(),
    }
}

fn new_folder() -> tempfile::TempDir {
    let mut name = tempfile::Builder::new();
    name.prefix("projet été ").tempdir().unwrap()
}

fn compilers() -> Vec<Compiler> {
    let of = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .unwrap_or_default()
    };
    let all = find_all(&of("CLOVER_TOOLCHAIN"), &of("CLOVER_SAFE_BOX"));
    assert!(!all.is_empty(), "this computer has no compiler");
    all
}

/// Every choice for the kinds of project.
fn wishes(kinds: &[Kind]) -> Vec<Wish> {
    let mut all = Vec::new();
    for &kind in kinds {
        for language in [Language::C, Language::Cpp] {
            if kind.is_only_cpp() && language == Language::C {
                continue;
            }
            for has_example in [true, false] {
                all.push(Wish {
                    has_example,
                    ..wish(kind, language)
                });
            }
        }
    }
    all
}

/// Builds each program of a project as the app does.
fn build_all(folder: &Path, compiler: &Compiler, options: &Options) -> Vec<(String, PathBuf)> {
    let project = clover_project::load(folder).unwrap();
    let options = project.options(folder, options);
    let list = files_of(folder);
    let programs = project.programs.unwrap_or_default();
    let built = programs.iter().map(|program| {
        let outcome = build(&Request {
            compiler,
            options: &options,
            main: &folder.join(&program.main),
            files: &list,
            folder,
            output: &folder.join("out").join(&program.name),
            stop: &AtomicBool::new(false),
        });
        match outcome {
            Ok(Outcome::Built {
                program: file,
                warnings,
                ..
            }) if warnings.is_empty() => (program.name.clone(), file),
            other => panic!("{} with {}: {other:#?}", program.main, compiler.name()),
        }
    });
    built.collect()
}

fn files_of(folder: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for entry in folder.read_dir().unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(files_of(&path));
        } else {
            all.push(path);
        }
    }
    all
}

fn said(compiler: &Compiler, program: &Path) -> String {
    let (start, arguments) = compiler.launch(program, &Default::default());
    let mut path = compiler.library_folders();
    path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let answer = Command::new(start)
        .args(arguments)
        .env("PATH", std::env::join_paths(path).unwrap())
        .output()
        .unwrap();
    assert!(answer.status.success(), "{answer:?}");
    String::from_utf8(answer.stdout).unwrap().replace('\r', "")
}

#[test]
fn programs_and_libraries_build_without_a_warning() {
    let old = Options {
        c_standard: CStandard::C90,
        cpp_standard: CppStandard::Cpp11,
        strictness: Strictness::Expert,
        ..Options::default()
    };
    let usual = Options {
        strictness: Strictness::Expert,
        ..Options::default()
    };
    for compiler in compilers() {
        for wish in wishes(&[Kind::Program, Kind::Library]) {
            for options in [&old, &usual] {
                let folder = new_folder();
                write(folder.path(), &files(&wish)).unwrap();
                let built = build_all(folder.path(), &compiler, options);
                for (name, program) in &built {
                    let words = said(&compiler, program);
                    match name.as_str() {
                        "tests" => assert_eq!(words, "All tests passed.\n"),
                        "example" => assert_eq!(words, "100\n"),
                        _ => assert!(words.starts_with("Hello from Été 2!\n"), "{words}"),
                    }
                }
                let programs = if wish.kind == Kind::Library && !wish.has_example {
                    1
                } else {
                    2
                };
                assert_eq!(built.len(), programs);
            }
        }
    }
}

#[test]
fn writes_what_is_asked_for() {
    let paths =
        |wish: &Wish| -> Vec<String> { files(wish).into_iter().map(|(path, _)| path).collect() };
    let mut program = wish(Kind::Program, Language::C);
    program.has_tests = false;
    program.has_example = false;
    assert_eq!(
        paths(&program),
        [
            "src/main.c",
            "clover-project.json",
            "README.md",
            ".gitignore"
        ]
    );
    program.uses_cmake = true;
    assert_eq!(
        paths(&program),
        ["src/main.c", "CMakeLists.txt", "README.md", ".gitignore"]
    );
    let mut notebook = wish(Kind::Notebook, Language::Cpp);
    notebook.uses_cmake = true;
    assert_eq!(
        paths(&notebook),
        ["Été 2.cppcnb", "README.md", ".gitignore"]
    );
    let game = files(&wish(Kind::Game, Language::C));
    let (_, text) = game
        .iter()
        .find(|(path, _)| path == "clover-project.json")
        .unwrap();
    let project: Project = serde_json::from_str(text).unwrap();
    assert!(project.libraries.contains_key("raylib"));
    // No mark is left in any file.
    for wish in wishes(&Kind::ALL) {
        for (path, text) in files(&wish) {
            for mark in ["@name@", "@id@", "@ID@", "@target@"] {
                assert!(!text.contains(mark) && !path.contains(mark), "{path}");
            }
        }
    }
}

#[test]
fn never_replaces_a_file() {
    let folder = new_folder();
    std::fs::write(folder.path().join("README.md"), "mine").unwrap();
    assert!(write(folder.path(), &files(&wish(Kind::Program, Language::C))).is_err());
    let text = std::fs::read_to_string(folder.path().join("README.md")).unwrap();
    assert_eq!(text, "mine");
}

fn run(command: &mut Command) -> String {
    let answer = command.output().unwrap();
    let words = String::from_utf8_lossy(&answer.stdout).into_owned();
    let errors = String::from_utf8_lossy(&answer.stderr);
    assert!(answer.status.success(), "{command:?}\n{words}\n{errors}");
    words + &errors
}

fn try_cmake(wish: &Wish) {
    let folder = new_folder();
    write(folder.path(), &files(wish)).unwrap();
    let cmake = || {
        let mut command = Command::new("cmake");
        command.current_dir(folder.path());
        // Without UTF-8, CMake can't unpack a library into a folder with an accent.
        if cfg!(unix) {
            command.env("LC_ALL", "C.UTF-8");
        }
        command
    };
    let words = run(cmake().args(["-B", "build", "-DCMAKE_BUILD_TYPE=Debug"]));
    assert!(!words.contains("CMake Warning (dev)"), "{words}");
    run(cmake().args(["--build", "build", "--config", "Debug", "--parallel"]));
    let words = run(Command::new("ctest")
        .args(["--test-dir", "build", "-C", "Debug"])
        .current_dir(folder.path()));
    assert!(words.contains("100% tests passed"), "{words}");
}

#[test]
fn cmake_builds_programs_and_libraries() {
    if Command::new("cmake").arg("--version").output().is_err() {
        assert!(std::env::var_os("CI").is_none(), "CMake is missing");
        return;
    }
    for mut wish in wishes(&[Kind::Program, Kind::Library]) {
        wish.uses_cmake = true;
        try_cmake(&wish);
    }
}

fn builds_in_both_ways(kind: Kind) {
    let temporary = tempfile::tempdir().unwrap();
    let kept = std::env::var_os("CLOVER_SHELF").map(PathBuf::from);
    let shelf = Shelf::new(kept.unwrap_or(temporary.path().to_owned()));
    for mut wish in wishes(&[kind]) {
        println!("== {wish:?}");
        for compiler in compilers().iter().filter(|compiler| !compiler.boxed) {
            let folder = new_folder();
            write(folder.path(), &files(&wish)).unwrap();
            let ready = shelf.prepare(wish.kind.libraries(), compiler, &Watch::default());
            let options = Options {
                ready: ready.unwrap(),
                strictness: Strictness::Expert,
                ..Options::default()
            };
            for (name, program) in build_all(folder.path(), compiler, &options) {
                if name == "tests" {
                    assert_eq!(said(compiler, &program), "All tests passed.\n");
                }
            }
        }
        wish.uses_cmake = true;
        try_cmake(&wish);
    }
}

/// cargo test -p clover-templates -- --ignored --nocapture
#[test]
#[ignore = "needs the network and some minutes"]
fn games_build_in_both_ways() {
    builds_in_both_ways(Kind::Game);
}

#[test]
#[ignore = "needs the network and some minutes"]
fn apps_build_in_both_ways() {
    builds_in_both_ways(Kind::App);
}

#[test]
fn follows_another_standard_but_keeps_what_someone_changed() {
    let folder = new_folder();
    let mut before = wish(Kind::Program, Language::C);
    before.uses_cmake = true;
    before.c_standard = CStandard::Gnu17;
    write(folder.path(), &files(&before)).unwrap();
    let mut now = before.clone();
    now.c_standard = CStandard::C23;
    let lists = folder.path().join("CMakeLists.txt");
    let read = || std::fs::read_to_string(&lists).unwrap();
    assert!(read().contains("CMAKE_C_STANDARD 17"));
    assert!(!read().contains("EXTENSIONS"));
    change(folder.path(), &before, &now).unwrap();
    assert!(read().contains("CMAKE_C_STANDARD 23"));
    assert!(read().contains("CMAKE_C_EXTENSIONS OFF"));
    std::fs::write(&lists, "mine").unwrap();
    change(folder.path(), &now, &before).unwrap();
    assert_eq!(read(), "mine");
}
