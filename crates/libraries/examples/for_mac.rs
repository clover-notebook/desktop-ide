//! Compiles the libraries that need files of Xcode, for the compiler that the app
//! includes on a Mac:
//!
//!     cargo run -p clover-libraries --example for_mac -- lldb
//!
//! The folder then has `arm64/libraries` and `x86_64/libraries`. It needs a Mac with
//! Xcode or its Command Line Tools. `scripts/mac-toolchain.py` uses the result.

use std::fs;
use std::path::PathBuf;

use clover_libraries::{COMPILED_FOR_MAC, Shelf, Watch, recipe};
use clover_toolchain::compiler;

fn main() {
    let folder = std::env::args().nth(1).expect("the folder for the result");
    let work = tempfile::tempdir().expect("a folder for the work");
    for processor in ["arm64", "x86_64"] {
        let bin = work.path().join(processor);
        fs::create_dir(&bin).expect("a folder for the compiler");
        // Apple's compiler builds for both kinds, but only says so with an option.
        for name in ["clang", "clang++"] {
            let words = format!(
                "#!/bin/sh\nexec /usr/bin/{name} -arch {processor} -mmacosx-version-min=12.0 \"$@\"\n"
            );
            let path = bin.join(name);
            fs::write(&path, words).expect("it can be written");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("it is ours");
            }
        }
        let compiler = compiler::at(&bin.join("clang")).expect("Apple's compiler works");
        let shelf = Shelf::new(work.path().join("shelf"));
        let place = PathBuf::from(&folder).join(processor).join("libraries");
        fs::create_dir_all(&place).expect("a folder for the result");
        for name in COMPILED_FOR_MAC {
            let recipe = recipe::find(name).expect("it is in the catalog");
            let ready = shelf
                .prepare(&[name], &compiler, &Watch::default())
                .unwrap_or_else(|problem| panic!("{name}: {problem}"));
            let archive = ready[0].archive.as_ref().expect("it has code");
            let file = format!("{name}-{}.a", recipe.mark());
            fs::copy(archive, place.join(&file)).expect("it can be copied");
            // For the lists of names, see `mac-toolchain.py`.
            let links = ready.iter().flat_map(|library| library.links.clone());
            let links: Vec<String> = links.collect();
            let file = place.join(format!("{file}.links"));
            fs::write(file, links.join("\n")).expect("it can be written");
            let files = fs::read_dir(shelf.files(recipe)).expect("it was downloaded");
            let license = files
                .flatten()
                .find(|file| {
                    let name = file.file_name();
                    let name = name.to_string_lossy();
                    name.starts_with("LICENSE") || name.starts_with("COPYING")
                })
                .expect("every library has its license");
            fs::copy(license.path(), place.join(format!("{name}-license.txt")))
                .expect("it can be copied");
            println!("{name} for {processor}");
        }
    }
}
