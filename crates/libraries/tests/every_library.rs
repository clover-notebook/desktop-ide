//! Downloads every library of the catalog, compiles it and runs its example, with each
//! compiler of this computer. It needs the network and some minutes:
//!
//!     cargo test --release -p clover-libraries --test every_library -- --ignored --nocapture
//!
//! `CLOVER_LIBRARIES=raylib,fmt` tries only some, and `CLOVER_SHELF` keeps the files.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use clover_libraries::recipe::{Recipe, all, find, included};
use clover_libraries::{Problem, Shelf, Watch};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::headers;
use clover_toolchain::options::Options;
use clover_toolchain::process;

/// No example needs longer, also on a slow computer.
const PATIENCE: Duration = Duration::from_secs(180);

fn folder(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// Does a part of the work, says how long it took and stops it when it hangs.
fn step<T>(name: &str, work: impl FnOnce(&AtomicBool) -> T) -> T {
    let start = Instant::now();
    let stop = Arc::new(AtomicBool::new(false));
    let (done, waiting) = mpsc::channel::<()>();
    let stopping = stop.clone();
    thread::spawn(move || {
        if waiting.recv_timeout(PATIENCE) == Err(mpsc::RecvTimeoutError::Timeout) {
            stopping.store(true, Ordering::Relaxed);
        }
    });
    let result = work(&stop);
    drop(done);
    println!("   {name}: {:.1} s", start.elapsed().as_secs_f32());
    result
}

fn attempt(
    recipe: &Recipe,
    source: &str,
    compiler: &Compiler,
    shelf: &Shelf,
) -> Result<(), String> {
    // Some examples draw with another library.
    let mut ids = vec![recipe.id.as_str()];
    let others = included(source).into_iter().map(|it| it.id.as_str());
    ids.extend(others.filter(|id| *id != recipe.id));
    let opens_window = ids
        .iter()
        .filter_map(|id| find(id))
        .any(|it| it.opens_window);
    let prepared = step("library", |_| {
        shelf.prepare(&ids, compiler, &Watch::default())
    });
    let ready = match prepared {
        Err(Problem::Boxed) if compiler.boxed => return Ok(()),
        result => result.map_err(|problem| problem.to_string())?,
    };
    if shelf.ready(&ids, compiler).as_ref() != Some(&ready) {
        return Err("it isn't there afterwards".into());
    }
    let place = tempfile::Builder::new()
        .prefix("projet été ")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let main = place.path().join(recipe.example_name());
    std::fs::write(&main, source).map_err(|error| error.to_string())?;
    let options = Options {
        ready,
        ..Options::default()
    };
    let outcome = step("example", |stop| {
        build(&Request {
            compiler,
            options: &options,
            main: &main,
            files: std::slice::from_ref(&main),
            folder: place.path(),
            output: &place.path().join("built"),
            stop,
        })
    });
    let program = match outcome {
        Ok(Outcome::Built {
            program, warnings, ..
        }) if warnings.is_empty() => program,
        other => return Err(format!("{other:#?}")),
    };
    // The programs of the pictures go on until someone closes them.
    if opens_window || source != recipe.example {
        return Ok(());
    }
    let (start, arguments) = compiler.launch(&program, &BTreeMap::new());
    let mut path = compiler.library_folders();
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut command = process::command(&start);
    let path = std::env::join_paths(path).map_err(|error| error.to_string())?;
    command.args(arguments).env("PATH", path);
    command.current_dir(place.path());
    let answer = step("run", |stop| process::run(command, stop));
    let Some(answer) = answer.map_err(|error| error.to_string())? else {
        return Err("the program doesn't end".into());
    };
    println!("{}", answer.output);
    if answer.status.success() && !answer.output.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{}: {}{}",
            answer.status, answer.output, answer.errors
        ))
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
            let shown = recipe.pictures().iter().map(|picture| picture.source);
            let more = shown.filter(|source| *source != recipe.example);
            for source in std::iter::once(recipe.example).chain(more) {
                if let Err(problem) = attempt(recipe, source, compiler, &shelf) {
                    println!("{problem}");
                    problems.push(format!("{} with {}", recipe.name, compiler.name()));
                }
            }
            println!("({:.1} s)", start.elapsed().as_secs_f32());
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
