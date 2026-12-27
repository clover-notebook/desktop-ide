//! Runs the user's program. It reaches the folder where it runs, a folder for
//! temporary files, the terminal and nothing else.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{fs, process};

use wasmtime::error::Context as _;
use wasmtime::{Error, Module, Result, Trap, WasmBacktrace, bail};
use wasmtime_wasi::FsPerms;

use crate::engine::{self, Folder, Surroundings};
use crate::files::name_of;

/// The exit code of a program that crashed, as after abort() on Linux.
const CRASHED: i32 = 134;
/// More places than this say nothing new, for example when a function called
/// itself without end.
const PLACES: usize = 8;

/// `arguments` are `--env NAME=VALUE` as often as needed, the program and what it
/// is given.
pub fn run(arguments: &[String]) -> Result<i32> {
    let mut environment = Vec::new();
    let mut rest = arguments;
    while let [option, pair, more @ ..] = rest
        && option == "--env"
    {
        if let Some((name, value)) = pair.split_once('=') {
            environment.push((name.to_owned(), value.to_owned()));
        }
        rest = more;
    }
    let Some((program, given)) = rest.split_first() else {
        bail!("Which program?");
    };

    let engine = engine::for_programs()?;
    let bytes = fs::read(program).with_context(|| format!("{program} can't be read"))?;
    let module = Module::new(&engine, bytes)?;

    let here = std::env::current_dir()?;
    let temporary = Temporary::new()?;
    environment.push(("TMPDIR".into(), "/tmp".into()));
    let folders = vec![
        Folder::new(&here, ".", FsPerms::ReadWrite),
        // Also under its full name, for programs that are given one.
        Folder::new(&here, name_of(&here.to_string_lossy()), FsPerms::ReadWrite),
        Folder::new(&temporary.0, "/tmp", FsPerms::ReadWrite),
    ];
    let name = Path::new(program).file_stem().unwrap_or_default();
    let mut arguments = vec![name.to_string_lossy().into_owned()];
    arguments.extend_from_slice(given);
    let surroundings = Surroundings {
        arguments,
        environment,
        folders,
    };
    match engine::run(&engine, &module, surroundings) {
        Err(error) if error.is::<Trap>() => {
            explain(&error);
            Ok(CRASHED)
        }
        result => result,
    }
}

fn explain(error: &Error) {
    let reason = match error.downcast_ref::<Trap>() {
        Some(Trap::MemoryOutOfBounds) => {
            "It used memory that isn't its own, often through a wrong pointer or an index past \
             the end of an array, or its functions used up their memory."
        }
        Some(Trap::StackOverflow) => {
            "Its functions called each other too deeply, usually because one calls itself without \
             end."
        }
        Some(Trap::IntegerDivisionByZero) => "It divided a whole number by zero.",
        Some(Trap::IntegerOverflow) => {
            "It divided the smallest whole number by -1, and the result doesn't fit."
        }
        Some(Trap::UnreachableCodeReached) => {
            "It ended itself with abort(), after a failed check, or reached code that must never \
             run, such as the end of a function without its return."
        }
        Some(Trap::IndirectCallToNull | Trap::TableOutOfBounds) => {
            "It called a function through a pointer that has none."
        }
        Some(Trap::BadSignature) => "It called a function through a pointer of another type.",
        _ => "WebAssembly stopped it.",
    };
    eprintln!("\nThe program crashed. {reason}");
    if let Some(backtrace) = error.downcast_ref::<WasmBacktrace>() {
        for place in places(backtrace) {
            eprintln!("  {place}");
        }
    }
}

/// Where it happened, the innermost function first, such as "main.c:12 in area".
fn places(backtrace: &WasmBacktrace) -> Vec<String> {
    let mut found = Vec::new();
    let symbols = backtrace.frames().iter().flat_map(|frame| frame.symbols());
    for symbol in symbols {
        // Functions of the C library come without lines and help nobody.
        let (Some(file), Some(line)) = (symbol.file(), symbol.line()) else {
            continue;
        };
        if line == 0 || file.contains(crate::files::BOX) {
            continue;
        }
        let file = file.rsplit('/').next().unwrap_or(file);
        let place = match symbol.name() {
            Some("__main_argc_argv" | "__original_main") => format!("{file}:{line} in main"),
            Some(name) => format!("{file}:{line} in {}", readable(name)),
            None => format!("{file}:{line}"),
        };
        if found.last() != Some(&place) {
            found.push(place);
        }
        if found.len() == PLACES {
            break;
        }
    }
    found
}

/// A name of C++ as people wrote it, without the types of its parameters.
fn readable(name: &str) -> String {
    cpp_demangle::Symbol::new(name)
        .ok()
        .and_then(|symbol| {
            let options = cpp_demangle::DemangleOptions::new().no_params();
            symbol.demangle_with_options(&options).ok()
        })
        .unwrap_or_else(|| name.to_owned())
}

/// A folder of this run. A program that was stopped leaves it behind, so later
/// runs remove the ones that are a day old.
struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Result<Self> {
        let all = std::env::temp_dir().join("clover-notebook-safe-box");
        for old in fs::read_dir(&all).into_iter().flatten().flatten() {
            let age = old.metadata().and_then(|facts| facts.modified()).ok();
            let age = age.and_then(|made| SystemTime::now().duration_since(made).ok());
            if age.is_some_and(|age| age > Duration::from_secs(24 * 60 * 60)) {
                let _ = fs::remove_dir_all(old.path());
            }
        }
        let own = all.join(process::id().to_string());
        // From a program that had the same number.
        let _ = fs::remove_dir_all(&own);
        fs::create_dir_all(&own)?;
        Ok(Self(own))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::readable;

    #[test]
    fn names_functions_as_people_wrote_them() {
        assert_eq!(readable("_ZN5shape4drawEi"), "shape::draw");
        assert_eq!(readable("area"), "area");
    }
}
