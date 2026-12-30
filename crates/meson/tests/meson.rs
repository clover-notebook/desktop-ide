//! Reads and builds real projects with the Meson of this computer.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_cmake::model::{Kind, Model, Standard};
use clover_cmake::project::Outcome;
use clover_meson::{Setup, find, find_in_linux};
use clover_tests::read::Event;
use clover_tests::run::{Launch, Running, Told};
use clover_tests::{Framework, Kind as TestKind, State, Test};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::wsl;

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
    let folder = real(folder);
    let linux = in_linux();
    let tools = match &linux {
        Some(compiler) => find_in_linux(&compiler.linux().unwrap()),
        None => find(&[]),
    };
    let Some(tools) = tools else {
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
        compiler: linux
            .or_else(|| compilers.into_iter().find(|one| !one.boxed))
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
    let mut program = start(stars.file.as_ref().unwrap());
    if cfg!(windows) && in_linux().is_none() {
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

#[test]
fn lists_tests_and_runs_them() {
    let folder = project();
    let Some(setup) = setup(folder.path()) else {
        return;
    };
    let tests = setup.source.join("tests");
    fs::write(
        tests.join("meson.build"),
        "deep = executable('deep', 'deep.c')
foreach level : ['1', '2']
  test('level ' + level, deep, args: [level], suite: 'levels')
endforeach
test('a [b]*', deep, args: ['1'],
  env: {'SKY': 'blue'})
test('other', deep)
",
    )
    .unwrap();
    fs::write(
        tests.join("deep.c"),
        "#include <stdio.h>\n#include <stdlib.h>\nint main(int count, char **words) {
    const char *sky = getenv(\"SKY\");
    printf(\"%s %s\", words[count - 1], sky ? sky : \"-\");
    return count < 2 || words[1][0] != '1';\n}\n",
    )
    .unwrap();
    let stop = AtomicBool::new(false);
    let (model, _) = go(setup.read(&stop).unwrap());
    let listed = &model.configurations[0].tests;
    let lines: Vec<_> = listed
        .iter()
        .map(|it| (it.name.as_str(), it.line))
        .collect();
    let all = [("level 1", 3), ("level 2", 3), ("a [b]*", 5), ("other", 7)];
    assert_eq!(lines, all);
    assert!(listed.iter().all(|it| it.file == tests.join("meson.build")));
    let deep = model.configurations[0].target("deep").unwrap();
    assert_eq!(deep.file.as_ref(), Some(&listed[0].program));
    assert_eq!(listed[1].arguments, ["2"]);
    assert_eq!(listed[2].environment, [("SKY".into(), "blue".into())]);

    go(setup.build(None, &stop, |_| {}).unwrap());
    let chosen = all[..3].iter().map(|(name, line)| Test {
        suite: None,
        name: (*name).into(),
        kind: TestKind::Single,
        line: *line,
    });
    let chosen: Vec<_> = chosen.collect();
    let arguments = Framework::Meson.arguments(Some(&chosen.iter().collect::<Vec<_>>()));
    let environment = [("PYTHONIOENCODING".to_owned(), "utf-8".to_owned())].into();
    let (program, mut first) = setup.compiler.launch_tool(&setup.tools.meson, &environment);
    first.extend(arguments.into_iter().map(Into::into));
    let launch = Launch {
        program,
        arguments: first,
        folder: setup.place.clone(),
        environment: environment.into_iter().collect(),
        search: setup.compiler.library_folders(),
    };
    let (sender, told) = std::sync::mpsc::channel();
    let _running = Running::start(Framework::Meson, launch, move |it| {
        let _ = sender.send(it);
    })
    .unwrap();
    let mut reports = Vec::new();
    for it in told {
        match it {
            Told::Test(Event::Ended(report)) => reports.push(report),
            Told::Test(_) => {}
            Told::Ended(_, outside) => {
                println!("{outside}");
                break;
            }
        }
    }
    let ends: Vec<_> = reports
        .iter()
        .map(|it| (it.name.as_str(), it.state, it.output.as_str()))
        .collect();
    assert_eq!(
        ends,
        [
            ("level 1", State::Passed, "1 -"),
            ("level 2", State::Failed, "2 -"),
            ("a [b]*", State::Passed, "1 blue"),
        ]
    );
}
