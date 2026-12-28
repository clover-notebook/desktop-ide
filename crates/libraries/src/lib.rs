//! Libraries with one button. The catalog says where the official files of each are
//! and how they are built. They are downloaded once, checked against a fingerprint
//! and compiled once for each compiler. After that they work offline.

mod fetch;
mod make;
mod pattern;
pub mod recipe;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

use clover_toolchain::compiler::Compiler;
use clover_toolchain::options::Ready;
use clover_web::Failure;

pub use fetch::{download, fingerprint};
pub use make::Missing;
use recipe::Recipe;

#[derive(Debug)]
pub enum Problem {
    Stopped,
    /// The server didn't answer, or not until the end.
    Offline(String),
    /// The server doesn't have this version anymore.
    Gone,
    /// The files aren't the ones that were tried for the catalog.
    Changed,
    /// The system lacks something that it needs.
    System(Missing),
    /// Windows, sound and the network don't exist in the safe box.
    Boxed,
    /// What the compiler said.
    Compiler(String),
    Disk(io::Error),
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Stopped => Self::Stopped,
            Failure::Gone => Self::Gone,
            Failure::Offline(why) => Self::Offline(why),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Stopped => formatter.write_str("It was stopped."),
            Self::Offline(why) => write!(
                formatter,
                "It can't be downloaded: {}. Check the connection and try again.",
                why.trim_start_matches("io: ")
            ),
            Self::Gone => formatter.write_str(
                "Its server doesn't have this version anymore. A newer Clover Notebook may know a newer one.",
            ),
            Self::Changed => formatter.write_str(
                "The files that came aren't the ones that were checked for Clover Notebook, so they weren't kept.",
            ),
            Self::System(missing) => missing.fmt(formatter),
            Self::Boxed => formatter.write_str(
                "It needs windows, sound or the network, which the safe box doesn't have. Choose another compiler in Settings.",
            ),
            Self::Compiler(words) => write!(formatter, "It doesn't compile here: {words}"),
            Self::Disk(error) => write!(formatter, "Its files can't be written: {error}"),
        }
    }
}

/// Lets the window follow and stop what happens elsewhere.
#[derive(Debug, Default)]
pub struct Watch {
    stopped: Arc<AtomicBool>,
    /// The library that it is about.
    library: Mutex<Option<&'static Recipe>>,
    percent: AtomicU8,
    is_building: AtomicBool,
    read: AtomicU64,
}

impl Watch {
    /// Stops when `stop` says so.
    pub fn new(stop: Arc<AtomicBool>) -> Self {
        Self {
            stopped: stop,
            ..Self::default()
        }
    }

    pub fn library(&self) -> Option<&'static Recipe> {
        *self.library.lock().expect("no thread fails")
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// Bytes that came so far.
    pub fn read(&self) -> u64 {
        self.read.load(Ordering::Relaxed)
    }

    fn stopping(&self) -> &AtomicBool {
        &self.stopped
    }

    /// Whether the files are here and are being compiled.
    pub fn is_building(&self) -> bool {
        self.is_building.load(Ordering::Relaxed)
    }

    /// Of the step that is going on.
    pub fn percent(&self) -> u8 {
        self.percent.load(Ordering::Relaxed)
    }

    fn step(&self, recipe: &'static Recipe, is_building: bool) {
        *self.library.lock().expect("no thread fails") = Some(recipe);
        self.percent.store(0, Ordering::Relaxed);
        self.is_building.store(is_building, Ordering::Relaxed);
    }

    fn downloaded(&self, read: u64, size: u64) {
        self.read.store(read, Ordering::Relaxed);
        self.got(read, size);
    }

    /// The size is only about right, so this stops just before the end.
    fn got(&self, part: u64, size: u64) {
        let percent = (part * 100 / size.max(1)).min(99);
        self.percent.store(percent as u8, Ordering::Relaxed);
    }
}

/// Where the app keeps libraries, for all projects.
#[derive(Clone, Debug)]
pub struct Shelf {
    folder: PathBuf,
    /// Only one library is made at a time. Someone may ask for the same twice.
    turn: Arc<Mutex<()>>,
}

impl Shelf {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
            turn: Arc::default(),
        }
    }

    /// A new fingerprint gets a new folder, so that nothing old is mixed in.
    fn place(&self, recipe: &Recipe) -> PathBuf {
        let mark = recipe.source.fingerprint.get(..12).unwrap_or_default();
        self.folder
            .join(&recipe.id)
            .join(format!("{}-{mark}", recipe.version))
    }

    /// The files of a library as they came.
    pub fn files(&self, recipe: &Recipe) -> PathBuf {
        self.place(recipe).join("files")
    }

    pub fn has(&self, recipe: &Recipe) -> bool {
        self.files(recipe).is_dir()
    }

    /// Everything that programs need of some libraries, and of those they are built on. The
    /// linker reads from left to right, so what others need comes last.
    pub fn prepare(
        &self,
        ids: &[&str],
        compiler: &Compiler,
        watch: &Watch,
    ) -> Result<Vec<Ready>, Problem> {
        let _turn = loop {
            match self.turn.try_lock() {
                Ok(turn) => break turn,
                Err(TryLockError::Poisoned(turn)) => break turn.into_inner(),
                Err(_) if watch.is_stopped() => return Err(Problem::Stopped),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let recipes = recipe::with_needs(ids);
        for recipe in &recipes {
            make::check(recipe, compiler)?;
        }
        for recipe in &recipes {
            watch.step(recipe, false);
            fetch::fetch(recipe, &self.files(recipe), watch)?;
        }
        let mut all: Vec<Ready> = Vec::new();
        for recipe in recipes {
            watch.step(recipe, true);
            let ready = make::make(recipe, compiler, &self.place(recipe), &all, watch)?;
            all.insert(0, ready);
        }
        Ok(all)
    }

    /// What is there already, without asking any server or compiling. `None` if
    /// something is missing.
    pub fn ready(&self, ids: &[&str], compiler: &Compiler) -> Option<Vec<Ready>> {
        let mut all = Vec::new();
        for recipe in recipe::with_needs(ids) {
            let made = make::made(recipe, compiler, &self.place(recipe))?;
            all.insert(0, made);
        }
        Some(all)
    }

    /// Frees the space of a library. Projects that use it get it again when they
    /// are built.
    pub fn remove(&self, recipe: &Recipe) -> io::Result<()> {
        let folder = self.folder.join(&recipe.id);
        if folder.is_dir() {
            std::fs::remove_dir_all(folder)?;
        }
        Ok(())
    }
}

/// One path in the system's own way of writing.
fn joined(folder: &Path, inner: &str) -> PathBuf {
    folder.join(inner).components().collect()
}
