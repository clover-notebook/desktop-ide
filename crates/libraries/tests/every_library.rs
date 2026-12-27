//! Downloads every library of the catalog, compiles it and runs its example, with each
//! compiler of this computer. It needs the network and some minutes:
//!
//!     cargo test --release -p clover-libraries --test every_library -- --ignored --nocapture
//!
//! `CLOVER_LIBRARIES=raylib,fmt` tries only some, and `CLOVER_SHELF` keeps the files.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use clover_libraries::recipe::{Recipe, all};
use clover_libraries::{Problem, Shelf, Watch};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::headers;
use clover_toolchain::options::Options;

fn folder(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn attempt(recipe: &Recipe, compiler: &Compiler, shelf: &Shelf) -> Result<(), String> {
    let ready = match shelf.prepare(&[&recipe.id], compiler, &Watch::default()) {
        Err(Problem::Boxed) if compiler.boxed => return Ok(()),
        result => result.map_err(|problem| problem.to_string())?,
    };
    if shelf.ready(&[&recipe.id], compiler).as_ref() != Some(&ready) {
        return Err("it isn't there afterwards".into());
    }
    let place = tempfile::Builder::new()
        .prefix("projet été ")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let main = place.path().join(recipe.example_name());
    std::fs::write(&main, recipe.example).map_err(|error| error.to_string())?;
    let options = Options {
        ready,
        ..Options::default()
    };
    let outcome = build(&Request {
        compiler,
        options: &options,
        main: &main,
        files: std::slice::from_ref(&main),
        folder: place.path(),
        output: &place.path().join("built"),
        stop: &AtomicBool::new(false),
    });
    let program = match outcome {
        Ok(Outcome::Built {
            program, warnings, ..
        }) if warnings.is_empty() => program,
        other => return Err(format!("{other:#?}")),
    };
    if recipe.opens_window {
        return Ok(());
    }
    let (start, arguments) = compiler.launch(&program, &BTreeMap::new());
    let mut path = compiler.library_folders();
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut command = Command::new(start);
    command.args(arguments).env(
        "PATH",
        std::env::join_paths(path).map_err(|error| error.to_string())?,
    );
    let answer = command
        .current_dir(place.path())
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&answer.stdout).into_owned();
    println!("{text}");
    if answer.status.success() && !text.is_empty() {
        Ok(())
    } else {
        let errors = String::from_utf8_lossy(&answer.stderr);
        Err(format!("{}: {text}{errors}", answer.status))
    }
}

#[test]
#[ignore = "needs the network and some minutes"]
fn every_library_works() {
    let temporary = tempfile::tempdir().unwrap();
    let kept = folder("CLOVER_SHELF");
    let shelf = Shelf::new(if kept.as_os_str().is_empty() {
        temporary.path().to_owned()
    } else {
        kept
    });
    let chosen = std::env::var("CLOVER_LIBRARIES").unwrap_or_default();
    let is_chosen =
        |recipe: &&Recipe| chosen.is_empty() || chosen.split(',').any(|id| id == recipe.id);
    let mut problems = Vec::new();
    let mut compilers = find_all(&folder("CLOVER_TOOLCHAIN"), &folder("CLOVER_SAFE_BOX"));
    assert!(!compilers.is_empty(), "this computer has no compiler");
    let headers = headers::unpack(temporary.path()).unwrap();
    for compiler in &mut compilers {
        compiler.headers = Some(headers.clone());
        for recipe in all().iter().filter(is_chosen) {
            let start = Instant::now();
            println!("== {} with {}", recipe.name, compiler.name());
            if let Err(problem) = attempt(recipe, compiler, &shelf) {
                println!("{problem}");
                problems.push(format!("{} with {}", recipe.name, compiler.name()));
            }
            println!("({:.1} s)", start.elapsed().as_secs_f32());
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
