//! Builds the example of every library in a CMake project, with the file that we write for
//! it. It needs CMake, the network and some minutes:
//!
//!     cargo test -p clover-libraries --test cmake -- --ignored --nocapture
//!
//! `CLOVER_LIBRARIES=raylib,fmt` tries only some, and `2/3` a part of all.

mod chosen;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use clover_libraries::cmake;
use clover_libraries::recipe::{Recipe, included};

fn run(command: &mut Command) -> Result<(), String> {
    // An input that is empty and ends. Windows takes the usual one, NUL, for a terminal, so
    // an example that reads from it would wait forever.
    command.stdin(Stdio::piped());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let program = command.spawn().map_err(|error| error.to_string())?;
    let output = program
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let words = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    Err(words(&output.stdout) + &words(&output.stderr))
}

/// With the compiler that the app includes, if there is one, like the app does it.
fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    if cfg!(unix) {
        // Older versions of CMake can't unpack into a folder with accents without it.
        command.env("LC_ALL", "C.UTF-8");
    }
    if let Some(toolchain) = std::env::var_os("CLOVER_TOOLCHAIN") {
        let bin = Path::new(&toolchain).join("bin");
        let path = std::env::var_os("PATH").unwrap_or_default();
        // On a Mac without Apple's tools, those in /usr/bin only ask to install them.
        let ours = [Path::new(&toolchain).join("stand-ins"), bin.clone()];
        let folders = ours.into_iter().chain(std::env::split_paths(&path));
        command
            .env("CC", bin.join("clang"))
            .env("CXX", bin.join("clang++"))
            .env("PATH", std::env::join_paths(folders).unwrap())
            .env(
                "CLOVER_READY_LIBRARIES",
                Path::new(&toolchain).join("libraries"),
            );
    }
    command
}

fn attempt(recipe: &'static Recipe) -> Result<(), String> {
    let folder = tempfile::Builder::new()
        .prefix("projet été ")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let folder = folder.path();
    let write = |name: &str, text: &str| {
        fs::write(folder.join(name), text).map_err(|error| error.to_string())
    };
    fs::create_dir(folder.join("cmake")).map_err(|error| error.to_string())?;
    // Some examples use a second library, such as one that opens a window.
    let mut used = included(recipe.example);
    if used.iter().all(|other| other.id != recipe.id) {
        used.push(recipe);
    }
    for (name, text) in used.iter().flat_map(|recipe| cmake::files(recipe)) {
        write(&format!("cmake/{name}"), &text)?;
    }
    write(&recipe.example_name(), recipe.example)?;
    // A library in C also has to work in a project that only knows C++. One that is only
    // headers brings nothing in C, so there the example itself needs the language.
    let brings_c = !recipe.build.is_only_headers();
    let has_only_cpp = recipe.is_cpp() || (brings_c && recipe.example.len().is_multiple_of(2));
    let language = if has_only_cpp { "CXX" } else { "C" };
    let ids: Vec<_> = used.iter().map(|recipe| recipe.id.as_str()).collect();
    let includes: String = ids
        .iter()
        .map(|id| format!("include(cmake/{id}.cmake)\n"))
        .collect();
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../libraries/clover");
    write(
        "CMakeLists.txt",
        &format!(
            "cmake_minimum_required(VERSION 3.18...4.0)\nproject(example LANGUAGES {language})\n\
             set(CMAKE_CXX_STANDARD 20)\n{includes}\
             add_executable(example {})\ntarget_link_libraries(example PRIVATE {})\n\
             # Some draw a chart with our own headers.\n\
             target_include_directories(example PRIVATE \"{}\")\n",
            recipe.example_name(),
            ids.join(" "),
            ours.to_string_lossy().replace('\\', "/")
        ),
    )?;
    let built = folder.join("built");
    let mut configure = command("cmake");
    configure.arg("-S").arg(folder).arg("-B").arg(&built);
    // The app does this for GCC, which can't look for modules in a folder with accents.
    configure.args(["-DCMAKE_CXX_SCAN_FOR_MODULES=OFF", "--no-warn-unused-cli"]);
    configure.args(["-G", "Ninja", "-Werror=dev"]);
    let mut result = run(&mut configure);
    for pause in [10, 30, 60] {
        // GitHub sometimes answers "502 Bad Gateway" for a short while, and CMake doesn't
        // ask again after that. It says nothing about our files.
        let is_busy = |problem: &String| problem.contains("The requested URL returned error: 50");
        if !result.as_ref().is_err_and(is_busy) {
            break;
        }
        thread::sleep(Duration::from_secs(pause));
        result = run(&mut configure);
    }
    result?;
    run(command("cmake").arg("--build").arg(&built))?;
    if used
        .iter()
        .any(|recipe| recipe.opens_window || recipe.needs_terminal)
    {
        return Ok(());
    }
    run(command(built.join("example")).current_dir(folder))
}

#[test]
#[ignore = "needs CMake, the network and some minutes"]
fn every_library_works_with_cmake() {
    let recipes = chosen::recipes();
    let (next, failed) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                while let Some(recipe) = recipes.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let result = attempt(recipe);
                    let word = if result.is_ok() { "works" } else { "fails" };
                    println!("{} {word}", recipe.name);
                    if let Err(problem) = result {
                        let end = problem.len().saturating_sub(3000);
                        let end = problem.ceil_char_boundary(end);
                        println!("{}", &problem[end..]);
                        failed.lock().unwrap().push(recipe.id.as_str());
                    }
                }
            });
        }
    });
    assert!(failed.lock().unwrap().is_empty(), "{failed:?}");
}
