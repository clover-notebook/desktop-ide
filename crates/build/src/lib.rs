//! What a build needs around the compiler, for the window and for the terminal: where things
//! are, which compilers and libraries there are, and projects of other build tools.

pub mod libraries;
pub mod notebook;
pub mod places;
pub mod system;
pub mod testing;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use clover_toolchain::build::Turns;
use clover_toolchain::compiler::{self, Compiler};
use clover_toolchain::headers;
use clover_toolchain::options::Options;
use clover_toolchain::wsl;

/// All compilers of this computer, the best first and the safe box last. `own` are places
/// that the person added. It starts each of them, so it takes a moment.
pub fn compilers(own: &[String]) -> Vec<Compiler> {
    let mut found = compiler::find_all(&places::toolchain(), &places::safe_box());
    let own: Vec<_> = own.iter().map(PathBuf::from).collect();
    let place = found.iter().position(|compiler| compiler.boxed);
    let mut others = compiler::find_others(&found, &own);
    others.extend(wsl::find(&places::cache().join("wsl.json")));
    let place = place.unwrap_or(found.len());
    found.splice(place..place, others);
    // Without them, only programs that include one don't build.
    let headers = headers::unpack(&places::cache()).ok();
    for compiler in &mut found {
        compiler.headers.clone_from(&headers);
    }
    found
}

/// The one from the settings, or the best if it is gone.
pub fn chosen<'a>(compilers: &'a [Compiler], place: &Path) -> Option<&'a Compiler> {
    let mut all = compilers.iter();
    all.find(|compiler| compiler.place() == place)
        .or(compilers.first())
}

/// Lets builds of the same program wait for each other, also between windows and terminals.
pub fn turns() -> Turns {
    Turns::shared(places::cache().join("locks"))
}

/// A folder for the compiled files of a program, another for each kind of build, so that
/// changing between them doesn't compile everything again.
pub fn output_folder(main: &Path, options: &Options, boxed: bool) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    main.hash(&mut hasher);
    let name = main.file_stem().unwrap_or_default().to_string_lossy();
    let kinds = [
        (boxed, "-boxed"),
        (options.checks, "-checked"),
        (options.races, "-threads"),
        (options.debugged, "-debug"),
        (options.coverage, "-coverage"),
        (options.profiler.is_some(), "-profile"),
        (options.memory.is_some(), "-memory"),
        (options.shared, "-shared"),
        (options.live.is_some(), "-live"),
    ];
    let kinds = kinds.iter().filter(|(on, _)| *on);
    let kind: String = kinds.map(|(_, name)| *name).collect();
    places::cache()
        .join("build")
        .join(format!("{name}-{:016x}{kind}", hasher.finish()))
}
