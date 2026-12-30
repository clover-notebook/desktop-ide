//! Puts CMake and Ninja into a folder for the installers, the same ones that the app
//! would download, for the system that runs this:
//!   cargo run -p clover-cmake --example included -- contents/build-tools

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use clover_cmake::own;

fn main() {
    let shelf = std::env::args_os().nth(1).map(PathBuf::from);
    let shelf = shelf.expect("the folder comes after the name");
    let packages = own::missing(None, None);
    assert!(!packages.is_empty(), "there are none for this system");
    if let Err(problem) = own::get(&packages, &shelf, &AtomicBool::new(false), |_| {}) {
        panic!("{problem}");
    }
}
