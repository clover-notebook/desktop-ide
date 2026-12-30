//! Libraries with one button. The catalog says where the official files of each are
//! and how they are built. They are downloaded once, checked against a fingerprint
//! and compiled once for each compiler. After that they work offline.

pub mod cmake;
mod fetch;
mod make;
pub mod own;
mod pattern;
pub mod recipe;
pub mod showcase;

pub use make::{COMPILED_FOR_MAC, check};

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, TryLockError};
use std::time::Duration;

use clover_toolchain::compiler::Compiler;
use clover_toolchain::options::Ready;
use clover_web::Failure;
use clover_words::t;

pub use fetch::{Files, download, fingerprint, unpack};
use make::Job;
pub use make::Missing;
use recipe::Recipe;

#[derive(Debug)]
pub enum Problem {
    Stopped,
    /// The server didn't answer, or not until the end.
    Offline(String),
    /// The server doesn't have this version anymore.
    Gone,
    /// There is no such repository, or only some people may see it.
    Hidden {
        repository: String,
        is_signed_in: bool,
    },
    /// The files aren't the ones that were tried for the catalog.
    Changed,
    /// The system lacks something that it needs.
    System(Missing),
    /// Windows, sound and the network don't exist in the safe box.
    Boxed,
    /// What the compiler said.
    Compiler(String),
    /// Why some files aren't a library.
    NoLibrary(String),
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
            Self::Stopped => formatter.write_str(t("It was stopped.")),
            Self::Offline(why) => formatter.write_str(&t!("It can't be downloaded: {why}. Check the connection and try again.", why = why.trim_start_matches("io: "))),
            Self::Hidden {
                repository,
                is_signed_in: true,
            } => formatter.write_str(&t!(
                "GitHub has no {repository}, or your account may not see it.",
                repository
            )),
            Self::Hidden { repository, .. } => formatter.write_str(&t!(
                "GitHub has no public {repository}. If it is private, sign in to GitHub first.",
                repository
            )),
            Self::Gone => formatter.write_str(
                t("Its server doesn't have this version anymore. A newer Clover Notebook may know a newer one."),
            ),
            Self::Changed => formatter.write_str(
                t("The files that came aren't the ones that were checked for Clover Notebook, so they weren't kept."),
            ),
            Self::System(missing) => missing.fmt(formatter),
            Self::Boxed => formatter.write_str(
                t("It needs windows, sound or the network, which the safe box doesn't have. Choose another compiler in Settings."),
            ),
            Self::Compiler(words) => {
                let mut lines = words.lines();
                let first = lines
                    .find(|line| line.contains("error"))
                    .or_else(|| words.lines().next())
                    .unwrap_or(t("no reason given"));
                formatter.write_str(&t!("It doesn't compile here: {first}", first))
            }
            Self::NoLibrary(why) => formatter.write_str(why),
            Self::Disk(error) => formatter.write_str(&t!("Its files can't be written: {error}", error)),
        }
    }
}

/// The library that something is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub id: String,
    pub name: String,
}

/// Lets the window follow and stop what happens elsewhere.
#[derive(Debug, Default)]
pub struct Watch {
    stopped: Arc<AtomicBool>,
    library: Mutex<Option<Named>>,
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

    pub fn library(&self) -> Option<Named> {
        self.library.lock().expect("no thread fails").clone()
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

    pub fn stopping(&self) -> &AtomicBool {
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

    /// Says what is being done now.
    pub fn step(&self, id: &str, name: &str, is_building: bool) {
        *self.library.lock().expect("no thread fails") = Some(Named {
            id: id.to_owned(),
            name: name.to_owned(),
        });
        self.percent.store(0, Ordering::Relaxed);
        self.is_building.store(is_building, Ordering::Relaxed);
    }

    pub fn downloaded(&self, read: u64, size: u64) {
        self.read.store(read, Ordering::Relaxed);
        self.got(read, size);
    }

    /// The size is only about right, so this stops just before the end. Nobody knows it
    /// for some, and then this stays at the start.
    pub fn got(&self, part: u64, size: u64) {
        let percent = (part * 100).checked_div(size).unwrap_or(0).min(99);
        self.percent.store(percent as u8, Ordering::Relaxed);
    }
}

/// Where the app keeps libraries, for all projects.
#[derive(Clone, Debug)]
pub struct Shelf {
    /// It can move to another disk while the app runs.
    folder: Arc<RwLock<PathBuf>>,
    /// Only one library is made at a time. Someone may ask for the same twice.
    turn: Arc<Mutex<()>>,
}

impl Shelf {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: Arc::new(RwLock::new(folder.into())),
            turn: Arc::default(),
        }
    }

    pub fn folder(&self) -> PathBuf {
        self.folder.read().expect("no thread fails").clone()
    }

    /// Every version of every library that is there, by the path in the folder. Nothing
    /// else in this folder is ours.
    pub fn versions(&self) -> Vec<PathBuf> {
        let folder = self.folder();
        let mut all = Vec::new();
        for recipe in recipe::all() {
            let Ok(versions) = std::fs::read_dir(folder.join(&recipe.id)) else {
                continue;
            };
            let folders = versions.flatten().filter(|entry| entry.path().is_dir());
            all.extend(folders.map(|entry| Path::new(&recipe.id).join(entry.file_name())));
        }
        // `crates/vcpkg` has everything of its own in one folder.
        let vcpkg = Path::new("vcpkg");
        if folder.join(vcpkg).is_dir() {
            all.push(vcpkg.to_owned());
        }
        all
    }

    /// Goes on in another folder once `bring` has put everything there. No library is
    /// made meanwhile.
    pub fn move_to<E>(
        &self,
        folder: PathBuf,
        bring: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let turn = self.turn(&Watch::default());
        let result = bring();
        if result.is_ok() {
            *self.folder.write().expect("no thread fails") = folder;
        }
        drop(turn);
        result
    }

    /// A new fingerprint gets a new folder, so that nothing old is mixed in.
    fn place(&self, recipe: &Recipe) -> PathBuf {
        self.folder().join(&recipe.id).join(recipe.mark())
    }

    /// The library of ours that a build got, if it is one.
    pub fn of(&self, ready: &Ready) -> Option<&'static Recipe> {
        let paths = || ready.include.iter().chain(&ready.archive);
        let is_it = |recipe: &&Recipe| {
            let place = self.place(recipe);
            paths().any(|path| path.starts_with(&place))
        };
        recipe::all().iter().find(is_it)
    }

    /// The files of a library as they came.
    pub fn files(&self, recipe: &Recipe) -> PathBuf {
        self.place(recipe).join("files")
    }

    /// Whether it was downloaded and built, with whichever compiler. A build that someone
    /// stopped, or that failed, leaves only the files.
    pub fn has(&self, recipe: &Recipe) -> bool {
        let (files, place) = (self.files(recipe), self.place(recipe));
        self.is_downloaded(recipe) && make::was_made(&job(recipe, &files, &place))
    }

    pub fn is_downloaded(&self, recipe: &Recipe) -> bool {
        self.files(recipe).is_dir()
    }

    /// Waits until nothing else is made.
    fn turn(&self, watch: &Watch) -> Result<MutexGuard<'_, ()>, Problem> {
        loop {
            match self.turn.try_lock() {
                Ok(turn) => return Ok(turn),
                Err(TryLockError::Poisoned(turn)) => return Ok(turn.into_inner()),
                Err(_) if watch.is_stopped() => return Err(Problem::Stopped),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    /// Everything that programs need of some libraries, and of those they are built on. The
    /// linker reads from left to right, so what others need comes last.
    pub fn prepare(
        &self,
        ids: &[&str],
        compiler: &Compiler,
        watch: &Watch,
    ) -> Result<Vec<Ready>, Problem> {
        let _turn = self.turn(watch)?;
        let recipes = recipe::with_needs(ids);
        for recipe in &recipes {
            make::check(recipe, compiler)?;
        }
        for recipe in &recipes {
            watch.step(&recipe.id, &recipe.name, false);
            fetch::fetch(recipe, &self.files(recipe), watch)?;
        }
        let mut all: Vec<Ready> = Vec::new();
        for recipe in recipes {
            watch.step(&recipe.id, &recipe.name, true);
            let (files, place) = (self.files(recipe), self.place(recipe));
            let job = job(recipe, &files, &place);
            let ready = make::make(&job, compiler, &all, watch)?;
            all.insert(0, ready);
        }
        Ok(all)
    }

    /// What is there already, without asking any server or compiling. `None` if
    /// something is missing.
    pub fn ready(&self, ids: &[&str], compiler: &Compiler) -> Option<Vec<Ready>> {
        let mut all = Vec::new();
        for recipe in recipe::with_needs(ids) {
            let (files, place) = (self.files(recipe), self.place(recipe));
            let made = make::made(&job(recipe, &files, &place), compiler)?;
            all.insert(0, made);
        }
        Some(all)
    }

    /// Frees the space of a library. Projects that use it get it again when they
    /// are built.
    pub fn remove(&self, recipe: &Recipe) -> io::Result<()> {
        let folder = self.folder().join(&recipe.id);
        if folder.is_dir() {
            std::fs::remove_dir_all(folder)?;
        }
        Ok(())
    }
}

fn job<'a>(recipe: &'a Recipe, files: &'a Path, place: &'a Path) -> Job<'a> {
    Job {
        id: &recipe.id,
        build: &recipe.build,
        files,
        place,
        is_own: false,
    }
}

/// One path in the system's own way of writing.
fn joined(folder: &Path, inner: &str) -> PathBuf {
    folder.join(inner).components().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only_headers() -> &'static Recipe {
        let mut all = recipe::all().iter();
        all.find(|it| it.build.is_only_headers()).unwrap()
    }

    #[test]
    fn has_a_library_only_once_it_was_built() {
        let root = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(root.path());
        let headers = only_headers();
        std::fs::create_dir_all(shelf.files(headers)).unwrap();
        assert!(shelf.has(headers));

        let mut all = recipe::all().iter();
        let built = all.find(|it| !it.build.is_only_headers()).unwrap();
        assert!(!shelf.has(built));
        std::fs::create_dir_all(shelf.files(built)).unwrap();
        let folder = shelf.place(built).join("built-0123");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!shelf.has(built), "someone stopped the build");
        std::fs::write(folder.join(format!("lib{}.a", built.id)), "").unwrap();
        assert!(shelf.has(built));
    }

    #[test]
    fn goes_on_in_another_folder() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("old"), root.path().join("new"));
        let recipe = only_headers();
        let shelf = Shelf::new(&old);
        std::fs::create_dir_all(shelf.files(recipe)).unwrap();
        std::fs::create_dir_all(old.join("photos/2027")).unwrap();
        let versions = shelf.versions();
        assert_eq!(versions.len(), 1, "photos aren't a library: {versions:?}");
        let place = new.join(&versions[0]).join("files");

        // The jobs that go on in the background have a copy of it.
        let copy = shelf.clone();
        shelf.move_to(new.clone(), || Err("disk full")).unwrap_err();
        assert!(copy.has(recipe) && copy.files(recipe).starts_with(&old));
        shelf
            .move_to(new, || std::fs::create_dir_all(&place))
            .unwrap();
        assert_eq!(copy.files(recipe), place);
        assert!(copy.has(recipe));
    }
}
