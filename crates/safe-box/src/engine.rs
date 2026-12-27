//! The WebAssembly engine, Wasmtime, and what it lets a program reach.

use std::fs;
use std::path::{Path, PathBuf};

use wasmtime::error::Context as _;
use wasmtime::{Config, Engine, Linker, Module, Result, Store, WasmBacktraceDetails};
use wasmtime_wasi::p1::{self, WasiP1Ctx};
use wasmtime_wasi::{FsPerms, I32Exit, WasiCtxBuilder};

/// How deep functions can call each other. Windows gives a program 1 MB and Linux
/// 8 MB, but here a call takes a bit more.
const CALLS: usize = 16 << 20;
/// `main` gives its thread this much, so that `CALLS` always fits.
pub const THREAD: usize = CALLS + (8 << 20);

/// A folder of the computer, and the name that the program sees.
pub struct Folder {
    pub host: PathBuf,
    pub name: String,
    pub access: FsPerms,
}

impl Folder {
    pub fn new(host: impl Into<PathBuf>, name: impl Into<String>, access: FsPerms) -> Self {
        Self {
            host: host.into(),
            name: name.into(),
            access,
        }
    }
}

/// Everything that a program gets. There is no network and no other program.
#[derive(Default)]
pub struct Surroundings {
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
    pub folders: Vec<Folder>,
}

fn settings() -> Config {
    let mut config = Config::new();
    config
        .wasm_exceptions(true)
        .max_wasm_stack(CALLS)
        .async_stack_size(THREAD);
    config
}

/// For the compiler and the linker, which are translated once for everyone.
/// Naming the system keeps the translation from using special instructions that
/// only the processor has where it was made.
pub fn for_tools() -> Result<Engine> {
    let system = match std::env::consts::OS {
        "windows" => "pc-windows-msvc",
        "macos" => "apple-darwin",
        _ => "unknown-linux-gnu",
    };
    let mut config = settings();
    config.target(&format!("{}-{system}", std::env::consts::ARCH))?;
    Engine::new(&config)
}

/// For the user's programs, which are translated each time they start.
pub fn for_programs() -> Result<Engine> {
    let mut config = settings();
    // Reads the lines from the program, to say where it crashed.
    config.wasm_backtrace_details(WasmBacktraceDetails::Enable);
    Engine::new(&config)
}

/// Translates a tool to the instructions of this computer, which takes up to a
/// minute. Done when the app is packaged.
pub fn prepare(from: &Path, to: &Path) -> Result<()> {
    let bytes = fs::read(from).with_context(|| format!("{} can't be read", from.display()))?;
    let translated = for_tools()?.precompile_module(&bytes)?;
    fs::write(to, translated).with_context(|| format!("{} can't be written", to.display()))
}

/// Opens what `prepare` wrote.
pub fn prepared(engine: &Engine, path: &Path) -> Result<Module> {
    // Wasmtime checks that its own version and settings made the file, but not
    // every instruction in it, so a file from someone else could do anything.
    // These are part of the app, beside this program, and whoever can change them
    // can change this program too. Never call this for another file.
    #[allow(unsafe_code)]
    let module = unsafe { Module::deserialize_file(engine, path) };
    module.with_context(|| format!("{} is missing or damaged", path.display()))
}

/// Runs a program to its end and returns its exit code. The error of a crash has
/// a `Trap` and a `WasmBacktrace` in it.
pub fn run(engine: &Engine, module: &Module, surroundings: Surroundings) -> Result<i32> {
    let mut linker: Linker<WasiP1Ctx> = Linker::new(engine);
    p1::add_to_linker_sync(&mut linker, |context| context)?;
    let mut context = WasiCtxBuilder::new();
    context
        .inherit_stdio()
        // Nothing else happens in this program meanwhile, and files are much
        // faster this way.
        .allow_blocking_current_thread(true)
        .args(&surroundings.arguments)
        .envs(&surroundings.environment);
    for folder in &surroundings.folders {
        context
            .preopened_dir(&folder.host, &folder.name, folder.access)
            .with_context(|| format!("{} can't be opened", folder.host.display()))?;
    }
    let mut store = Store::new(engine, context.build_p1());
    let instance = linker.instantiate(&mut store, module)?;
    let start = instance.get_typed_func::<(), ()>(&mut store, "_start")?;
    match start.call(&mut store, ()) {
        Ok(()) => Ok(0),
        Err(error) => match error.downcast_ref::<I32Exit>() {
            Some(exit) => Ok(exit.0),
            None => Err(error),
        },
    }
}
