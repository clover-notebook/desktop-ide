//! Prints what a folder with a Makefile builds:
//! `cargo run -p clover-make --example look -- folder`

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use clover_cmake::project::Outcome;
use clover_make::{Setup, find_make};
use clover_toolchain::compiler::find_all;

fn main() -> std::io::Result<()> {
    let folder = PathBuf::from(std::env::args_os().nth(1).expect("write a folder"));
    let none = PathBuf::new();
    let compilers = find_all(&none, &none).into_iter();
    let setup = Setup {
        make: find_make().expect("Make isn't on this computer"),
        folder: folder.canonicalize()?,
        compiler: compilers.last().expect("no compiler"),
    };
    match setup.read(&AtomicBool::new(false))? {
        Outcome::Done { result, .. } => {
            for target in &result.configurations[0].targets {
                println!(
                    "{:?} {} [{}] {:?}",
                    target.kind, target.name, target.goal, target.links
                );
                println!("  {} files", target.sources.len());
            }
            println!("{} files are compiled", result.commands.len());
            if let Some(command) = result.commands.first() {
                println!("{command}");
            }
        }
        other => println!("{other:#?}"),
    }
    Ok(())
}
