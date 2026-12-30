//! Reads and builds real projects with the Make of this computer.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use clover_cmake::model::{Kind, Model};
use clover_cmake::project::Outcome;
use clover_make::{Setup, find_make};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::diagnostics::Severity;
use clover_toolchain::wsl;

/// With an accent and a space, as people have them.
fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let folder = tempfile::Builder::new()
        .prefix("projet été ")
        .tempdir()
        .unwrap();
    for (name, text) in files {
        let path = folder.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    folder
}

/// `CLOVER_WSL` says that these tests are about the compilers in WSL.
fn in_linux() -> Option<Compiler> {
    std::env::var_os("CLOVER_WSL")?;
    let found = wsl::find(&std::env::temp_dir().join("clover-wsl.json"));
    Some(found.into_iter().next().expect("WSL has no compiler"))
}

fn start(program: &Path) -> Command {
    let Some(compiler) = in_linux() else {
        return Command::new(program);
    };
    let (program, first) = compiler.launch(program, &BTreeMap::new());
    let mut command = Command::new(program);
    command.args(first);
    command
}

/// Windows adds a beginning that people never have in a path, and that tools can't read.
fn real(folder: &Path) -> PathBuf {
    let shown = folder
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    PathBuf::from(shown.strip_prefix(r"\\?\").unwrap_or(&shown))
}

fn setup(folder: &Path) -> Option<Setup> {
    let linux = in_linux();
    let make = match &linux {
        Some(compiler) => compiler.linux().unwrap().program("make"),
        None => find_make(),
    };
    let Some(make) = make else {
        assert!(
            !cfg!(target_os = "linux") || std::env::var_os("CI").is_none(),
            "Make is missing"
        );
        return None;
    };
    let compilers = find_all(
        &std::env::var_os("CLOVER_TOOLCHAIN")
            .map(PathBuf::from)
            .unwrap_or_default(),
        Path::new(""),
    );
    Some(Setup {
        make,
        folder: real(folder),
        compiler: linux
            .or_else(|| compilers.into_iter().find(|one| !one.boxed))
            .expect("this computer has no compiler"),
    })
}

fn read(setup: &Setup) -> Model {
    match setup.read(&AtomicBool::new(false)).unwrap() {
        Outcome::Done { result, .. } => result,
        other => panic!("{other:#?}"),
    }
}

fn names(model: &Model) -> Vec<&str> {
    let targets = model.configurations[0].targets.iter();
    targets.map(|target| target.name.as_str()).collect()
}

const MAKEFILE: &str = "\
CFLAGS = -Wall -g -Iinclude
OBJECTS = obj/main.o obj/sum.o

all: game

game: $(OBJECTS)
\t$(CC) $(OBJECTS) -o $@ -lm

obj/%.o: src/%.c | obj
\t@echo Compiling $<
\t@$(CC) $(CFLAGS) -MMD -c $< -o $@

obj:
\tmkdir obj

tests: tests.c obj/sum.o
\t$(CC) $(CFLAGS) $^ -o $@

clean:
\trm -rf obj game tests
-include $(OBJECTS:.o=.d)
.PHONY: all clean
";

#[test]
fn builds_and_runs_what_it_reads() {
    let folder = project(&[
        ("Makefile", MAKEFILE),
        ("include/sum.h", "int sum(int a, int b);\n"),
        (
            "src/sum.c",
            "#include \"sum.h\"\nint sum(int a, int b) { return a + b; }\n",
        ),
        (
            "src/main.c",
            "#include <stdio.h>\n#include \"sum.h\"\nint main(void) { int unused; printf(\"%d\\n\", sum(40, 2)); }\n",
        ),
        (
            "tests.c",
            "#include \"sum.h\"\nint main(void) { return sum(1, 1) - 2; }\n",
        ),
    ]);
    let Some(setup) = setup(folder.path()) else {
        return;
    };
    let model = read(&setup);
    // Nothing was built only to look.
    assert!(!setup.folder.join("game").exists() && !setup.folder.join("obj").exists());
    assert_eq!(names(&model), ["game", "tests"]);
    let main = setup.folder.join("src").join("main.c");
    let game = model.configurations[0].target_of(&main).unwrap();
    assert_eq!((game.kind, game.goal.as_str()), (Kind::Program, "game"));
    assert_eq!(game.links, ["-lm"]);
    assert!(model.helps_debuggers(&game.sources));

    let outcome = setup.build(&game.goal, &AtomicBool::new(false)).unwrap();
    let Outcome::Done { warnings, .. } = outcome else {
        panic!("{outcome:#?}")
    };
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert_eq!(warnings[0].file, main);
    let said = start(game.file.as_ref().unwrap()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&said.stdout).trim(), "42");
    assert!(!setup.folder.join("tests").exists());

    fs::write(&main, "int main(void) { return x; }\n").unwrap();
    // The Make of macOS only knows whole seconds, and this file is hardly older.
    let later = SystemTime::now() + Duration::from_secs(5);
    let file = fs::File::options().write(true).open(&main).unwrap();
    file.set_modified(later).unwrap();
    drop(file);
    let outcome = setup.build(&game.goal, &AtomicBool::new(false)).unwrap();
    let Outcome::Failed { problems, .. } = outcome else {
        panic!("{outcome:#?}")
    };
    assert_eq!(
        (problems[0].line, problems[0].severity),
        (1, Severity::Error)
    );
    assert_eq!(problems[0].file, main);
}

#[test]
fn follows_makefiles_in_other_folders() {
    let folder = project(&[
        (
            "Makefile",
            "SUBDIRS = lib app\nall:\n\tfor d in $(SUBDIRS); do $(MAKE) -C $$d || exit 1; done\n",
        ),
        ("lib/Makefile", "libhi.a: hi.o\n\tar rcs $@ $^\n"),
        ("lib/hi.c", "int hi(void) { return 3; }\n"),
        (
            "app/Makefile",
            "app: app.c ../lib/libhi.a\n\t$(CC) $^ -o $@\n",
        ),
        (
            "app/app.c",
            "int hi(void);\nint main(void) { int x; return hi(); }\n",
        ),
    ]);
    let Some(setup) = setup(folder.path()) else {
        return;
    };
    // Its loop needs a shell.
    if cfg!(windows) && in_linux().is_none() {
        return;
    }
    let model = read(&setup);
    assert_eq!(names(&model), ["app", "libhi.a"]);
    let app = model.configurations[0].target("app").unwrap();
    assert_eq!(app.goal, "");
    let outcome = setup.build(&app.goal, &AtomicBool::new(false)).unwrap();
    assert!(matches!(outcome, Outcome::Done { .. }), "{outcome:#?}");
    let status = start(app.file.as_ref().unwrap()).status().unwrap();
    assert_eq!(status.code(), Some(3));
}

#[test]
fn says_where_a_makefile_is_wrong() {
    let folder = project(&[
        ("Makefile", "all: a\n\na: a.c\n    cc a.c -o a\n"),
        ("a.c", "int main(void) {}\n"),
    ]);
    let Some(setup) = setup(folder.path()) else {
        return;
    };
    let outcome = setup.read(&AtomicBool::new(false)).unwrap();
    let Outcome::Failed { problems, details } = outcome else {
        panic!("{outcome:#?}")
    };
    assert_eq!(details.lines().count(), 1, "{details}");
    assert_eq!(problems[0].line, 4);
    assert_eq!(problems[0].file, setup.folder.join("Makefile"));
    assert!(
        problems[0].message.starts_with("Missing separator"),
        "{problems:?}"
    );
}

#[test]
fn builds_without_any_rule_for_the_program() {
    let folder = project(&[
        ("makefile", "all: hello\n"),
        ("hello.c", "int main(void) { return 5; }\n"),
    ]);
    let Some(setup) = setup(folder.path()) else {
        return;
    };
    let model = read(&setup);
    let hello = model.configurations[0].target("hello").unwrap();
    let outcome = setup.build(&hello.goal, &AtomicBool::new(false)).unwrap();
    assert!(matches!(outcome, Outcome::Done { .. }), "{outcome:#?}");
    let status = start(hello.file.as_ref().unwrap()).status().unwrap();
    assert_eq!(status.code(), Some(5));
}
