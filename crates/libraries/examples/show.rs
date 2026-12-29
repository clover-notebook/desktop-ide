//! Builds and runs an example, to make what the page of a library shows:
//!
//!     cargo run -p clover-libraries --example show -- crates/libraries/catalog/raylib/scene.c
//!
//! An `output.txt` beside it gets what an example without a window prints. Pictures are
//! photos of the window, scaled to 960 × 600 and saved as WebP. `CLOVER_SHELF` keeps the
//! libraries for the next time.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_libraries::recipe::{find, included};
use clover_libraries::{Shelf, Watch};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::find_all;
use clover_toolchain::headers;
use clover_toolchain::options::Options;

fn main() {
    let source = std::env::args().nth(1).expect("the path of an example");
    let source = Path::new(&source).canonicalize().unwrap();
    let text = std::fs::read_to_string(&source).unwrap();
    let mut recipes = included(&text);
    // Some include another header than the main one.
    let folder = source.parent().unwrap().file_name().unwrap();
    let own = find(&folder.to_string_lossy()).expect("the folder of a library");
    if recipes.iter().all(|recipe| recipe.id != own.id) {
        recipes.push(own);
    }
    let ids: Vec<_> = recipes.iter().map(|recipe| recipe.id.as_str()).collect();
    let kept = std::env::var_os("CLOVER_SHELF").map(PathBuf::from);
    let shelf = kept.unwrap_or_else(|| std::env::temp_dir().join("clover-shelf"));
    let mut compiler = find_all(Path::new(""), Path::new("")).remove(0);
    compiler.headers = Some(headers::unpack(&shelf).unwrap());
    let ready = Shelf::new(shelf).prepare(&ids, &compiler, &Watch::default());
    let options = Options {
        ready: ready.unwrap_or_else(|problem| panic!("{problem}")),
        ..Options::default()
    };
    // Some examples write a picture there.
    let place = tempfile::tempdir().unwrap();
    let outcome = build(&Request {
        compiler: &compiler,
        options: &options,
        main: &source,
        files: std::slice::from_ref(&source),
        folder: source.parent().unwrap(),
        output: place.path(),
        stop: &AtomicBool::new(false),
    });
    let program = match outcome {
        Ok(Outcome::Built { program, .. }) => program,
        other => panic!("{other:#?}"),
    };
    let (start, arguments) = compiler.launch(&program, &BTreeMap::new());
    let mut command = Command::new(start);
    command.args(arguments).current_dir(place.path());
    if recipes.iter().any(|recipe| recipe.opens_window) {
        command.status().unwrap();
        return;
    }
    let answer = command.output().unwrap();
    assert!(answer.status.success(), "{}", answer.status);
    std::fs::write(source.with_file_name("output.txt"), &answer.stdout).unwrap();
    println!("{}", String::from_utf8_lossy(&answer.stdout));
    println!("Its files are in {}", place.keep().display());
}
