//! Real projects, read and built by the CMake of this computer. Without one, these tests
//! have nothing to try. GitHub's machines have it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clover_cmake::model::{Kind, Model, Standard};
use clover_cmake::project::{Choice, Outcome, Setup};
use clover_cmake::{presets, tools};
use clover_toolchain::compiler::{self, Compiler, Family};
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::options::Options;
use clover_toolchain::wsl;
use tempfile::TempDir;

struct Place {
    folder: TempDir,
    setup: Setup,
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

/// With an accent and a space, as people have them.
fn place(files: &[(&str, &str)]) -> Option<Place> {
    let linux = in_linux();
    let tools = match &linux {
        Some(compiler) => tools::find_in_linux(&compiler.linux().unwrap()),
        None => tools::find(&[], None),
    };
    let Some(tools) = tools else {
        assert!(std::env::var_os("CI").is_none(), "CMake is missing");
        return None;
    };
    let folder = tempfile::Builder::new().prefix("été 1").tempdir().unwrap();
    // macOS and Windows have other names for the same temporary folder.
    let source = folder.path().join("my project");
    for (name, text) in files {
        let path = source.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut found = compiler::find_all(Path::new("/nowhere"), Path::new("/nowhere")).into_iter();
    let compiler = linux.or_else(|| found.next());
    let setup = Setup {
        tools,
        source,
        place: folder.path().join("made here"),
        compiler: compiler.expect("needs a compiler"),
        choice: Choice::Kind("Debug".into()),
        compile_flags: Vec::new(),
        link_flags: Vec::new(),
        packages: None,
    };
    Some(Place { folder, setup })
}

fn done<T: std::fmt::Debug>(outcome: std::io::Result<Outcome<T>>) -> (T, Vec<Diagnostic>) {
    match outcome.unwrap() {
        Outcome::Done { result, warnings } => (result, warnings),
        other => panic!("{other:#?}"),
    }
}

fn problems<T: std::fmt::Debug>(outcome: std::io::Result<Outcome<T>>) -> Vec<Diagnostic> {
    match outcome.unwrap() {
        Outcome::Failed { problems, .. } => problems,
        other => panic!("{other:#?}"),
    }
}

fn go() -> AtomicBool {
    AtomicBool::new(false)
}

fn output(program: &Path, model: &Model) -> String {
    let mut folders = model.configurations[0].library_folders();
    let before = std::env::var_os("PATH").unwrap_or_default();
    folders.extend(std::env::split_paths(&before));
    let answer = start(program)
        .env("PATH", std::env::join_paths(folders).unwrap())
        .output()
        .unwrap();
    String::from_utf8_lossy(&answer.stdout).trim().to_owned()
}

const SHAPES: &[(&str, &str)] = &[
    (
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.15)\n\
         project(shapes C CXX)\n\
         add_subdirectory(lib)\n\
         add_executable(app src/main.c)\n\
         target_link_libraries(app PRIVATE area)\n\
         add_executable(tests src/tests.cpp)\n\
         target_compile_options(tests PRIVATE -std=gnu++17)\n\
         target_link_libraries(tests PRIVATE area)\n\
         add_custom_target(words COMMAND ${CMAKE_COMMAND} -E echo hello)\n",
    ),
    (
        "lib/CMakeLists.txt",
        "add_library(area SHARED area.c)\n\
         set_target_properties(area PROPERTIES WINDOWS_EXPORT_ALL_SYMBOLS ON)\n\
         target_include_directories(area PUBLIC .)\n",
    ),
    (
        "lib/area.h",
        "#ifdef __cplusplus\nextern \"C\"\n#endif\nint area(int side);\n",
    ),
    (
        "lib/area.c",
        "#include \"area.h\"\nint area(int side) { return side * side; }\n",
    ),
    (
        "src/main.c",
        "#include <stdio.h>\n#include \"area.h\"\nint main(void) { printf(\"%d\\n\", area(3)); }\n",
    ),
    (
        "src/tests.cpp",
        "#include \"area.h\"\nint main() { return area(2) != 4; }\n",
    ),
];

#[test]
fn reads_and_builds_a_project() {
    let Some(place) = place(SHAPES) else { return };
    let setup = &place.setup;
    assert!(!setup.is_read());
    let (model, warnings) = done(setup.read(&go()));
    assert_eq!(warnings, []);
    assert!(setup.is_read());

    let all = &model.configurations[0];
    assert_eq!(all.name, "Debug");
    let mut programs: Vec<_> = all.programs().map(|target| &*target.name).collect();
    programs.sort();
    assert_eq!(programs, ["app", "tests"]);
    assert_eq!(all.target("words").unwrap().kind, Kind::Other);
    let area = all.target("area").unwrap();
    assert!(area.is_shared && area.is_own);
    let source = |name: &str| -> PathBuf { setup.source.join(name).components().collect() };
    assert_eq!(all.target_of(&source("src/main.c")).unwrap().name, "app");
    assert_eq!(all.target_of(&source("lib/area.c")).unwrap().name, "area");
    assert!(all.target_of(&source("src/other.c")).is_none());
    let mut files = model.files.clone();
    files.sort();
    assert_eq!(
        files,
        [source("CMakeLists.txt"), source("lib/CMakeLists.txt")]
    );
    assert_eq!(model.commands.len(), 3);
    assert_eq!(
        model.standard_of(&source("src/main.c")),
        Some(Standard::Usual)
    );
    let named = model.standard_of(&source("src/tests.cpp"));
    assert_eq!(named, Some(Standard::Named("gnu++17".into())));
    assert_eq!(model.standard_of(&source("src/other.c")), None);
    assert!(model.helps_debuggers(&all.target("app").unwrap().sources));

    let app = all.target("app").unwrap().file.clone().unwrap();
    assert!(!app.exists());
    let steps = Mutex::new(Vec::new());
    done(setup.build("Debug", Some("app"), &go(), |percent| {
        steps.lock().unwrap().push(percent)
    }));
    assert_eq!(output(&app, &model), "9");
    assert_eq!(steps.lock().unwrap().last(), Some(&100));
    assert!(!all.target("tests").unwrap().file.clone().unwrap().exists());
    done(setup.build("Debug", None, &go(), |_| {}));
    assert!(all.target("tests").unwrap().file.clone().unwrap().exists());

    // Nothing was written into the project.
    let mut inside: Vec<_> = fs::read_dir(&setup.source)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    inside.sort();
    assert_eq!(inside, ["CMakeLists.txt", "lib", "src"]);
    setup.clean().unwrap();
    assert!(!setup.is_read());
}

#[test]
fn finds_mistakes_in_code_and_between_files() {
    let Some(place) = place(SHAPES) else { return };
    let setup = &place.setup;
    done(setup.read(&go()));
    let main = setup.source.join("src/main.c");
    fs::write(&main, "int main(void) { return missing; }\n").unwrap();
    let found = problems(setup.build("Debug", Some("app"), &go(), |_| {}));
    let first = &found[0];
    assert_eq!((first.line, first.severity), (1, Severity::Error));
    assert_eq!(
        first.file.canonicalize().unwrap(),
        main.canonicalize().unwrap()
    );

    fs::write(
        &main,
        "int other(int);\nint main(void) { return other(1); }\n",
    )
    .unwrap();
    let found = problems(setup.build("Debug", Some("app"), &go(), |_| {}));
    assert!(
        found[0].message.starts_with("\"other\" is used"),
        "{found:#?}"
    );
    // In the call, not in the line that declares it.
    assert_eq!((found[0].line, found[0].column), (2, 25), "{found:#?}");
    assert_eq!(
        found[0].file.canonicalize().unwrap(),
        main.canonicalize().unwrap()
    );
}

#[test]
fn follows_changes_of_the_project() {
    let Some(place) = place(SHAPES) else { return };
    let setup = &place.setup;
    done(setup.read(&go()));
    let lists = setup.source.join("CMakeLists.txt");
    let before = fs::read_to_string(&lists).unwrap();
    // Some file systems only know whole seconds, and CMake compares times.
    std::thread::sleep(Duration::from_millis(1100));
    fs::write(
        &lists,
        format!("{before}add_executable(more src/tests.cpp)\ntarget_link_libraries(more area)\n"),
    )
    .unwrap();
    done(setup.build("Debug", None, &go(), |_| {}));
    let model = setup.model().unwrap();
    assert!(model.configurations[0].target("more").is_some());

    fs::write(&lists, format!("{before}add_executable(bad src/nope.c)\n")).unwrap();
    let found = problems(setup.read(&go()));
    assert_eq!(found[0].file, lists);
    assert_eq!(found[0].line, 10);
    assert!(found[0].message.contains("nope.c"), "{found:#?}");
    // The project as it was before is still known.
    assert!(setup.is_read());
}

#[test]
fn uses_presets_without_writing_into_the_project() {
    let presets = r#"{
        "version": 3,
        "configurePresets": [
            { "name": "base", "hidden": true, "binaryDir": "${sourceDir}/build/${presetName}" },
            { "name": "small", "displayName": "Small files", "inherits": "base",
              "cacheVariables": { "CMAKE_BUILD_TYPE": "MinSizeRel" } }
        ]
    }"#;
    let mut files = SHAPES.to_vec();
    files.push((presets::FILE_NAME, presets));
    let Some(place) = place(&files) else { return };
    let mut setup = place.setup;
    if !setup.tools.knows_presets() {
        return;
    }
    // People have projects behind links too.
    #[cfg(unix)]
    {
        let real = setup.source.with_file_name("real");
        fs::rename(&setup.source, &real).unwrap();
        std::os::unix::fs::symlink(&real, &setup.source).unwrap();
    }
    let found = presets::list(&setup.tools, &setup.source).unwrap().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (&*found[0].name, &*found[0].label),
        ("small", "Small files")
    );
    setup.choice = Choice::Preset("small".into());
    let (model, _) = done(setup.read(&go()));
    let small = &model.configurations[0];
    assert_eq!(small.name, "MinSizeRel");
    assert!(!model.helps_debuggers(&small.target("app").unwrap().sources));
    assert!(!setup.source.join("build").exists());

    fs::write(setup.source.join(presets::FILE_NAME), "{").unwrap();
    assert!(presets::list(&setup.tools, &setup.source).unwrap().is_err());
    drop(place.folder);
}

#[test]
fn builds_with_checks_or_says_that_there_are_none() {
    let Some(place) = place(SHAPES) else { return };
    let mut setup = place.setup;
    (setup.compile_flags, setup.link_flags) = Options::flags_of_checks(&setup.compiler, false);
    if setup.link_flags.is_empty() {
        return;
    }
    match setup.read(&go()).unwrap() {
        Outcome::Done { result, .. } => {
            done(setup.build("Debug", Some("app"), &go(), |_| {}));
            let app = result.configurations[0].target("app").unwrap();
            assert_eq!(output(app.file.as_ref().unwrap(), &result), "9");
        }
        Outcome::Failed { problems, .. } => {
            assert_eq!(problems.len(), 1);
            assert!(problems[0].message.contains("without its checks"));
        }
        Outcome::Stopped => panic!("nobody stopped it"),
    }
}

#[test]
fn stops_everything_that_it_started() {
    let Some(place) = place(&[
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.15)\nproject(slow NONE)\n\
             add_custom_target(slow COMMAND ${CMAKE_COMMAND} -P ${CMAKE_SOURCE_DIR}/slow.cmake)\n",
        ),
        (
            "slow.cmake",
            "file(WRITE started \"\")\nexecute_process(COMMAND ${CMAKE_COMMAND} -E sleep 4)\nfile(WRITE ended \"\")\n",
        ),
    ]) else {
        return;
    };
    let setup = place.setup;
    done(setup.read(&go()));
    let stop = Arc::new(AtomicBool::new(false));
    let (stopping, started) = (stop.clone(), setup.place.join("started"));
    let waiting = std::thread::spawn(move || {
        while !started.exists() {
            std::thread::sleep(Duration::from_millis(20));
        }
        stopping.store(true, Ordering::Relaxed);
    });
    let start = Instant::now();
    let outcome = setup.build("Debug", Some("slow"), &stop, |_| {}).unwrap();
    assert!(matches!(outcome, Outcome::Stopped));
    waiting.join().unwrap();
    std::thread::sleep(Duration::from_secs(5).saturating_sub(start.elapsed()));
    assert!(!setup.place.join("ended").exists());
}

#[test]
fn knows_the_tests_before_and_after_a_build() {
    let lists = r#"cmake_minimum_required(VERSION 3.15)
project(boats C)
enable_testing()
add_executable(boat boat.c)
function(boat_test name)
  add_test(NAME ${name} COMMAND boat ${ARGN})
endfunction()
boat_test(floats 0)
add_subdirectory(deep)
"#;
    let deep = "add_test(NAME sinks COMMAND boat 1 \"a b\")\nset_tests_properties(sinks PROPERTIES WORKING_DIRECTORY \"${CMAKE_SOURCE_DIR}\" ENVIRONMENT \"A=1\")\n";
    let Some(place) = place(&[
        ("CMakeLists.txt", lists),
        ("deep/CMakeLists.txt", deep),
        (
            "boat.c",
            "int main(int count, char **all) { return count > 2; }\n",
        ),
    ]) else {
        return;
    };
    let (model, _) = done(place.setup.read(&go()));
    let check = |model: &Model| {
        let known = model.configuration("Debug").unwrap();
        let [floats, sinks] = &known.tests[..] else {
            panic!("{:#?}", known.tests)
        };
        let source = &place.setup.source;
        let boat = known.target("boat").unwrap().file.as_ref();
        assert_eq!((boat, floats.line), (Some(&floats.program), 8));
        assert_eq!(boat, Some(&sinks.program));
        assert_eq!(floats.file, source.join("CMakeLists.txt"));
        assert_eq!(sinks.file, source.join("deep/CMakeLists.txt"));
        assert_eq!((&sinks.folder, sinks.line), (source, 1));
        assert_eq!(sinks.arguments, ["1", "a b"]);
        assert_eq!(sinks.environment, [("A".to_owned(), "1".to_owned())]);
    };
    check(&model);
    done(place.setup.build("Debug", None, &go(), |_| {}));
    check(&place.setup.model().unwrap());
    let ctest = start(&place.setup.tools.ctest())
        .args(["-R", "^(floats)$", "-C", "Debug"])
        .current_dir(&place.setup.place)
        .output()
        .unwrap();
    assert!(ctest.status.success(), "{ctest:?}");
}

/// CMake looks for modules in such files, which GCC 14 and newer can't in such a folder.
/// For Clang, it also wants the files of the module `std`.
#[test]
fn builds_modern_cpp_in_a_folder_with_accents() {
    let Some(mut place) = place(&[
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.28)\nproject(modern CXX)\n\
             set(CMAKE_CXX_STANDARD 20)\nadd_executable(app main.cpp)\n",
        ),
        ("size.h", "inline int size() { return 3; }\n"),
        (
            "main.cpp",
            "#include \"size.h\"\nint main() { return size() - 3; }\n",
        ),
    ]) else {
        return;
    };
    let nowhere = Path::new("/nowhere");
    let mut compilers = compiler::find_all(nowhere, nowhere);
    compilers.extend(compiler::find_others(&compilers, &[]));
    let first = place.setup.compiler.clone();
    if in_linux().is_some() {
        compilers = vec![first.clone()];
    }
    compilers.retain(|compiler| compiler.family == Family::Gcc || *compiler == first);
    for (index, compiler) in compilers.into_iter().enumerate() {
        println!("{} {}", compiler.cpp.display(), compiler.version);
        place.setup.compiler = compiler;
        place.setup.place = place.folder.path().join(format!("made {index}"));
        let (_, warnings) = done(place.setup.read(&go()));
        assert_eq!(warnings, []);
        done(place.setup.build("", Some("app"), &go(), |_| {}));
    }
}

/// GitHub's Windows has Visual Studio. The compiler `cl` itself builds the project then.
#[cfg(windows)]
#[test]
fn builds_with_the_compiler_of_visual_studio() {
    let Some(mut place) = place(&[
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.15)\nproject(app CXX)\n\
             if(NOT MSVC)\n  message(FATAL_ERROR \"another compiler\")\nendif()\n\
             add_executable(app main.cpp)\n\
             add_executable(wrong wrong.cpp)\nadd_executable(alone alone.cpp)\n",
        ),
        (
            "main.cpp",
            "#include <windows.h>\n#include <iostream>\nint main() { std::cout << _MSC_VER / 100; }\n",
        ),
        ("wrong.cpp", "int main() {\n    return nobody;\n}\n"),
        (
            "alone.cpp",
            "int area(int);\nint main() {\n    return area(2);\n}\n",
        ),
    ]) else {
        return;
    };
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let compilers = compiler::find_all(Path::new(&included), Path::new(""));
    let compiler = compilers.into_iter().find(|it| it.visual_studio.is_some());
    let Some(compiler) = compiler else {
        let is_needed =
            std::env::var_os("CI").is_some() && std::env::var_os("CLOVER_WSL").is_none();
        assert!(!is_needed, "Visual Studio is missing");
        return;
    };
    println!("{}", compiler.name());
    place.setup.compiler = compiler;
    let (model, _) = done(place.setup.read(&go()));
    done(place.setup.build("", Some("app"), &go(), |_| {}));
    let app = model.configurations[0].target("app").unwrap();
    assert_eq!(output(app.file.as_deref().unwrap(), &model), "19");

    let found = problems(place.setup.build("", Some("wrong"), &go(), |_| {}));
    let place_of = |it: &Diagnostic| (it.file.file_name().unwrap().to_owned(), it.line);
    assert_eq!(place_of(&found[0]), ("wrong.cpp".into(), 2), "{found:#?}");
    assert!(found[0].message.contains("nobody"), "{found:#?}");
    let found = problems(place.setup.build("", Some("alone"), &go(), |_| {}));
    assert_eq!(place_of(&found[0]), ("alone.cpp".into(), 3), "{found:#?}");
}
