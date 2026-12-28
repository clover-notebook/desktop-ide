//! Reads and builds real projects with the Meson of this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_cmake::model::{Kind, Model, Standard};
use clover_cmake::project::Outcome;
use clover_meson::{Setup, find};
use clover_toolchain::compiler::find_all;
use clover_toolchain::diagnostics::{Diagnostic, Severity};

const PROJECT: &str = "\
project('stars', ['c', 'cpp'], default_options: ['c_std=c17', 'warning_level=2'])
inc = include_directories('include')
sky = shared_library('sky', 'src/sky.c', include_directories: inc)
executable('stars', 'src/main.cpp', include_directories: inc, link_with: sky)
subdir('tests')
";

/// With an accent and a space, as people have them. The build folder is beside it.
fn project() -> tempfile::TempDir {
    let folder = tempfile::Builder::new()
        .prefix("projet été ")
        .tempdir()
        .unwrap();
    for (name, text) in [
        ("meson.build", PROJECT),
        (
            "tests/meson.build",
            "test('sky', executable('sky-test', 'sky.c', include_directories: inc, link_with: sky))\n",
        ),
        (
            "tests/sky.c",
            "#include \"sky.h\"\nint main(void) { return sky() - 42; }\n",
        ),
        (
            "include/sky.h",
            "#ifdef __cplusplus\nextern \"C\"\n#endif\n#ifdef _WIN32\n__declspec(dllexport)\n#endif\nint sky(void);\n",
        ),
        (
            "src/sky.c",
            "#include \"sky.h\"\nint sky(void) { int unused; return 42; }\n",
        ),
        (
            "src/main.cpp",
            "#include <iostream>\n#include \"sky.h\"\nint main() { std::cout << sky() << '\\n'; }\n",
        ),
    ] {
        let path = folder.path().join("source").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    folder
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
    let folder = real(folder);
    let Some(tools) = find(&[]) else {
        assert!(std::env::var_os("CI").is_none(), "Meson is missing");
        return None;
    };
    let compilers = find_all(
        &std::env::var_os("CLOVER_TOOLCHAIN")
            .map(PathBuf::from)
            .unwrap_or_default(),
        Path::new(""),
    );
    Some(Setup {
        tools,
        source: folder.join("source"),
        place: folder.join("made"),
        compiler: compilers
            .into_iter()
            .find(|one| !one.boxed)
            .expect("this computer has no compiler"),
        kind: "Debug".to_owned(),
        compile_flags: Vec::new(),
        link_flags: Vec::new(),
    })
}

fn go<T>(outcome: Outcome<T>) -> (T, Vec<Diagnostic>) {
    match outcome {
        Outcome::Done { result, warnings } => (result, warnings),
        Outcome::Failed { problems, details } => panic!("{problems:#?}\n{details}"),
        Outcome::Stopped => panic!("it was stopped"),
    }
}

fn mistake<T>(outcome: Outcome<T>) -> Diagnostic {
    let Outcome::Failed { problems, .. } = outcome else {
        panic!("a mistake was missed")
    };
    let mut errors = problems.into_iter();
    errors.find(|it| it.severity == Severity::Error).unwrap()
}

#[test]
fn reads_builds_and_runs() {
    let folder = project();
    let Some(setup) = setup(folder.path()) else {
        return;
    };
    let stop = AtomicBool::new(false);
    assert!(!setup.is_read());
    let (model, _): (Model, _) = go(setup.read(&stop).unwrap());
    assert!(setup.is_read());
    let all = &model.configurations[0];
    let names: Vec<&str> = all.programs().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["stars", "sky-test"]);
    let source = |name: &str| setup.source.join("src").join(name);
    let stars = all.target_of(&source("main.cpp")).unwrap();
    assert_eq!((stars.kind, stars.name.as_str()), (Kind::Program, "stars"));
    let sky = all.target_of(&source("sky.c")).unwrap();
    assert!(sky.kind == Kind::Library && sky.is_shared);
    assert!(model.helps_debuggers(&stars.sources));
    let standard = model.standard_of(&source("sky.c"));
    assert_eq!(standard, Some(Standard::Named("c17".into())));
    assert_eq!(model.files.len(), 2, "{:?}", model.files);
    assert!(model.files.contains(&setup.source.join("meson.build")));

    let mut most = 0;
    let built = setup.build(Some(&stars.goal), &stop, |percent| most = most.max(percent));
    let ((), said) = go(built.unwrap());
    assert_eq!((said.len(), most), (1, 100), "{said:#?}");
    assert_eq!((&said[0].file, said[0].line), (&source("sky.c"), 2));
    let mut program = Command::new(stars.file.as_ref().unwrap());
    if cfg!(windows) {
        let mut folders = all.library_folders();
        folders.extend(setup.compiler.library_folders());
        program.env("PATH", std::env::join_paths(folders).unwrap());
    }
    let answer = program.output().unwrap();
    assert_eq!(String::from_utf8_lossy(&answer.stdout).trim(), "42");
    let test = all.target("sky-test").unwrap();
    assert!(!test.file.as_ref().unwrap().exists());
    // Nothing was written into the project.
    assert_eq!(fs::read_dir(&setup.source).unwrap().count(), 4);
}

#[test]
fn shows_mistakes_where_they_are() {
    let folder = project();
    let Some(setup) = setup(folder.path()) else {
        return;
    };
    let stop = AtomicBool::new(false);
    let file = setup.source.join("tests").join("meson.build");
    let before = fs::read_to_string(&file).unwrap();
    // First while nothing was read before, then after that worked.
    fs::write(&file, "\nexecutable('a', skyy)\n").unwrap();
    let problem = mistake(setup.read(&stop).unwrap());
    assert_eq!((&problem.file, problem.line), (&file, 2));
    assert!(!setup.is_read());
    fs::write(&file, before).unwrap();
    go(setup.read(&stop).unwrap());

    fs::write(&file, "\nexecutable('a', skyy)\n").unwrap();
    let problem = mistake(setup.build(None, &stop, |_| {}).unwrap());
    assert_eq!((&problem.file, problem.line), (&file, 2));

    fs::write(&file, "").unwrap();
    let code = setup.source.join("src").join("main.cpp");
    fs::write(&code, "int main() { return x; }\n").unwrap();
    let problem = mistake(setup.build(None, &stop, |_| {}).unwrap());
    assert_eq!((&problem.file, problem.line), (&code, 1));
}
