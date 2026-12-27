//! The safe box: compiles C and C++ to WebAssembly and runs it. Windows only
//! judges files that are programs of their own. Here there are none, because this
//! program, which came with the app, reads and runs them. It is a program apart so
//! that the app stays small and can't be harmed. See chapter 4 of the book.
//!
//!     clover-box cc -c main.c -o main.o      like clang
//!     clover-box c++ main.o -o main.wasm     like clang++
//!     clover-box run main.wasm one two       runs it in the current folder
//!     clover-box prepare clang.wasm clang.tool

mod compile;
mod engine;
mod files;
mod program;

use std::path::Path;
use std::process::exit;
use std::thread;

use wasmtime::{Result, bail};

fn main() {
    // The first thread of a program has too little stack on Windows.
    let work = thread::Builder::new().stack_size(engine::THREAD).spawn(|| {
        let arguments: Vec<String> = std::env::args_os()
            .skip(1)
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();
        start(&arguments)
    });
    let result = work.map(|work| work.join());
    exit(match result {
        Ok(Ok(Ok(code))) => code,
        Ok(Ok(Err(error))) => {
            eprintln!("error: The safe box has a problem: {error:#}");
            1
        }
        // A panic already said what happened.
        Ok(Err(_)) => 1,
        Err(error) => {
            eprintln!("error: The safe box can't start: {error}");
            1
        }
    })
}

fn start(arguments: &[String]) -> Result<i32> {
    let Some((task, rest)) = arguments.split_first() else {
        bail!("Say what to do: cc, c++, run or prepare");
    };
    match (task.as_str(), rest) {
        ("cc", _) => compile::run(compile::Language::C, rest),
        ("c++", _) => compile::run(compile::Language::Cpp, rest),
        ("run", _) => program::run(rest),
        ("prepare", [from, to]) => {
            engine::prepare(Path::new(from), Path::new(to))?;
            Ok(0)
        }
        _ => bail!("Unknown task: {task}"),
    }
}
