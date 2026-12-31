//! Libraries that people add themselves: ones they wrote, or small and medium ones from
//! elsewhere. A folder stays where it is, so a change in it counts at the next build.
//! What comes from a ZIP file or GitHub is copied. Programs use a library when they
//! include one of its headers, so projects don't have to name it. Those of the catalog
//! that are on this computer work in the same way, so `prepare` here looks for both.

pub mod cmake;
mod manifest;
mod place;
pub(crate) mod read;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::{self, Diagnostic};
use clover_toolchain::language;
use clover_toolchain::options::Ready;
use clover_toolchain::parallel;
use clover_words::t;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use place::{Door, Origin};
pub use read::Library;

use crate::make::{self, Job};
use crate::recipe;
use crate::{Problem, Shelf, Watch};

/// Larger files are data, and reading them takes long.
const MOST_READ: u64 = 4 << 20;

/// What is remembered about a library. Everything else is in its files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Two libraries can't have the same one.
    pub name: String,
    pub folder: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

#[derive(Default, Serialize, Deserialize)]
struct List {
    libraries: Vec<Entry>,
}

/// A library as its files are now.
#[derive(Clone, Debug)]
pub struct Own {
    pub entry: Entry,
    /// Or what is wrong with its files.
    pub state: Result<Arc<Library>, String>,
    /// Changes with everything that is compiled or included.
    mark: String,
}

impl Own {
    /// Another one means that its files changed.
    pub fn version(&self) -> &str {
        &self.mark
    }

    /// The line that programs write to use it.
    pub fn include_line(&self) -> Option<String> {
        let header = self.state.as_ref().ok()?.headers.first()?;
        Some(format!("#include \"{header}\""))
    }

    /// Whether its files were copied here, so that nobody else has them.
    pub fn is_copy(&self, shelf: &OwnShelf) -> bool {
        self.entry.folder.parent() == Some(shelf.copies.as_path())
    }

    /// The folder with its files, which can be inside the chosen one.
    pub fn root(&self) -> PathBuf {
        let root = self.state.as_ref().map_or("", |library| &library.root);
        crate::joined(&self.entry.folder, root)
    }

    /// The file that programs get for this name after `#include`.
    pub fn header(&self, name: &str) -> Option<PathBuf> {
        let library = self.state.as_ref().ok()?;
        if name.contains("..") || Path::new(name).is_absolute() {
            return None;
        }
        let root = self.root();
        let mut places = library
            .build
            .include
            .iter()
            .map(|folder| crate::joined(&crate::joined(&root, folder), name));
        places.find(|path| path.is_file())
    }

    /// What the editor needs, also before it is compiled.
    pub fn for_editor(&self) -> Option<Ready> {
        let library = self.state.as_ref().ok()?;
        let root = self.root();
        let include = library.build.include.iter();
        Some(Ready {
            include: include.map(|folder| crate::joined(&root, folder)).collect(),
            defines: library.build.defines.clone(),
            ..Ready::default()
        })
    }
}

/// Where a library comes from.
#[derive(Clone, Debug)]
pub enum From {
    Folder(PathBuf),
    Zip(PathBuf),
    GitHub(Origin),
    /// The same for someone who is signed in there.
    Private(Origin, Door),
}

/// A library that can't be used now.
#[derive(Clone, Debug)]
pub struct Failure {
    pub name: String,
    /// In its own files, or about the whole.
    pub problems: Vec<Diagnostic>,
}

#[derive(Debug, Default)]
pub struct Made {
    /// The linker reads from left to right, so what others need comes last.
    pub ready: Vec<Ready>,
    pub failures: Vec<Failure>,
}

/// What shows which libraries a program needs.
#[derive(Clone, Copy, Debug)]
pub struct Program<'a> {
    /// The text of its main file.
    pub main: &'a str,
    /// All files that can be parts of it.
    pub files: &'a [PathBuf],
    /// Where the project looks for headers itself. These win too.
    pub folders: &'a [PathBuf],
}

type Stamp = (Option<SystemTime>, u64);

/// What was read before, for files that didn't change since.
#[derive(Default)]
struct Known {
    libraries: HashMap<PathBuf, (Vec<place::Found>, Own)>,
    /// What the files of projects include.
    includes: HashMap<PathBuf, (Stamp, Vec<String>)>,
}

#[derive(Clone)]
pub struct OwnShelf {
    list: PathBuf,
    /// For libraries that were copied.
    copies: PathBuf,
    /// For what is compiled of them.
    built: PathBuf,
    known: Arc<Mutex<Known>>,
}

impl OwnShelf {
    /// `data` is for what can't be made again, `cache` for the rest.
    pub fn new(data: &Path, cache: &Path) -> Self {
        Self {
            list: data.join("own-libraries.json"),
            copies: data.join("own-libraries"),
            built: cache.join("own-libraries"),
            known: Arc::default(),
        }
    }

    pub fn entries(&self) -> io::Result<Vec<Entry>> {
        match fs::read_to_string(&self.list) {
            Ok(text) => {
                let list: List = serde_json::from_str(&text)?;
                Ok(list.libraries)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    fn save(&self, libraries: Vec<Entry>) -> io::Result<()> {
        let folder = self.list.parent().unwrap_or(&self.list);
        fs::create_dir_all(folder)?;
        let file = tempfile::NamedTempFile::new_in(folder)?;
        let text = serde_json::to_string_pretty(&List { libraries })?;
        fs::write(file.path(), text)?;
        file.as_file().sync_all()?;
        file.persist(&self.list)?;
        Ok(())
    }

    /// All of them, as their files are now.
    pub fn all(&self) -> io::Result<Vec<Own>> {
        Ok(self.entries()?.iter().map(|it| self.look(it)).collect())
    }

    fn look(&self, entry: &Entry) -> Own {
        let broken = |problem: String| Own {
            entry: entry.clone(),
            state: Err(problem),
            mark: String::new(),
        };
        if !entry.folder.is_dir() {
            return broken(t!(
                "Its folder isn't there anymore: {folder}",
                folder = entry.folder.display()
            ));
        }
        let found = match place::list(&entry.folder) {
            Ok(found) => found,
            Err(error) => return broken(error.to_string()),
        };
        let mut known = self.known.lock().expect("no thread fails");
        if let Some((before, own)) = known.libraries.get(&entry.folder)
            && *before == found
            && own.entry == *entry
        {
            return own.clone();
        }
        let mut texts = read::Texts::new();
        let mut mark = Sha256::new();
        for file in &found {
            let bytes = match fs::read(&file.path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    return broken(t!("{file} can't be read: {error}", file = file.name, error));
                }
            };
            mark.update(file.name.as_bytes());
            mark.update([0]);
            mark.update(Sha256::digest(&bytes));
            let text = String::from_utf8_lossy(&bytes).into_owned();
            texts.insert(file.name.clone(), text);
        }
        let own = Own {
            entry: entry.clone(),
            state: read::read(&texts, &entry.name).map(Arc::new),
            mark: short(mark),
        };
        let folder = entry.folder.clone();
        known.libraries.insert(folder, (found, own.clone()));
        own
    }

    /// Adds a library, or takes a new version of it. One with the same name goes. The
    /// error says why these files are no library.
    pub fn add(&self, from: From, watch: &Watch) -> Result<Own, Problem> {
        let (files, suggested, origin) = match from {
            From::Folder(folder) => {
                let name = folder.file_name().unwrap_or(OsStr::new("library"));
                let entry = Entry {
                    name: name.to_string_lossy().into_owned(),
                    folder: folder.clone(),
                    origin: None,
                };
                return self.enter(entry);
            }
            From::Zip(path) => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                // GitHub adds the branch to the name.
                let name = name.trim_end_matches("-main").trim_end_matches("-master");
                (place::unzip(&path)?, name.to_owned(), None)
            }
            From::GitHub(origin) => Self::download(origin, None, watch)?,
            From::Private(origin, door) => Self::download(origin, Some(&door), watch)?,
        };
        let texts = files
            .iter()
            .map(|(name, bytes)| (name.clone(), String::from_utf8_lossy(bytes).into_owned()))
            .collect();
        // Before anything is written, so that no half of a library stays behind.
        let library = read::read(&texts, &suggested).map_err(Problem::NoLibrary)?;
        let slug = slug(&library.name);
        let folder = self.copies.join(&slug);
        place::put(&files, &folder)?;
        self.enter(Entry {
            name: library.name,
            folder,
            origin,
        })
    }

    fn download(
        origin: Origin,
        door: Option<&Door>,
        watch: &Watch,
    ) -> Result<(crate::Files, String, Option<Origin>), Problem> {
        watch.step(&origin.repository, origin.name(), false);
        let files = origin.download(door, watch)?;
        Ok((files, origin.name().to_owned(), Some(origin)))
    }

    /// Writes it into the list, under the name that its files give it.
    fn enter(&self, mut entry: Entry) -> Result<Own, Problem> {
        let own = self.look(&entry);
        let library = own.state.map_err(Problem::NoLibrary)?;
        entry.name = library.name.clone();
        let mut all = self.entries()?;
        let gone: Vec<Entry> = all
            .extract_if(.., |known| {
                is_same(&known.name, &entry.name) || known.folder == entry.folder
            })
            .collect();
        all.push(entry.clone());
        all.sort_by_key(|entry| entry.name.to_lowercase());
        self.save(all)?;
        for old in gone.iter().filter(|old| old.folder != entry.folder) {
            self.delete_copy(old)?;
        }
        Ok(self.look(&entry))
    }

    /// Takes a library out of the list. A folder of the person stays as it is.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        let mut all = self.entries()?;
        let gone: Vec<Entry> = all
            .extract_if(.., |entry| is_same(&entry.name, name))
            .collect();
        self.save(all)?;
        for entry in &gone {
            self.delete_copy(entry)?;
            let _ = fs::remove_dir_all(self.built_of(entry));
        }
        Ok(())
    }

    /// Only what the app copied itself.
    fn delete_copy(&self, entry: &Entry) -> io::Result<()> {
        if entry.folder.parent() == Some(self.copies.as_path()) && entry.folder.is_dir() {
            fs::remove_dir_all(&entry.folder)?;
        }
        Ok(())
    }

    fn built_of(&self, entry: &Entry) -> PathBuf {
        self.built.join(slug(&entry.name))
    }

    /// The names after `#include` in the files of a project that aren't files of it.
    fn included(&self, main: &str, files: &[PathBuf]) -> BTreeSet<String> {
        let mut names: BTreeSet<String> = read::includes(main)
            .iter()
            .map(|include| include.name.to_owned())
            .collect();
        let mut known = self.known.lock().expect("no thread fails");
        let is_code =
            |path: &&PathBuf| language::of_source(path).is_some() || language::is_header(path);
        let files: Vec<_> = files.iter().filter(is_code).collect();
        let stamps = parallel::map(&files, |path| {
            let facts = fs::metadata(path).ok()?;
            let is_short = facts.len() <= MOST_READ;
            is_short.then(|| (facts.modified().ok(), facts.len()))
        });
        let files: Vec<_> = files
            .into_iter()
            .zip(stamps)
            .filter_map(|(path, stamp)| Some((path, stamp?)))
            .collect();
        let changed: Vec<_> = files
            .iter()
            .filter(|(path, stamp)| {
                let before = known.includes.get(*path);
                before.is_none_or(|(before, _)| before != stamp)
            })
            .collect();
        let found = parallel::map(&changed, |(path, _)| {
            let bytes = fs::read(path).unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes);
            let found = read::includes(&text);
            let names = found.iter().map(|include| include.name.to_owned());
            names.collect()
        });
        for ((path, stamp), found) in changed.into_iter().zip(found) {
            known.includes.insert((*path).clone(), (*stamp, found));
        }
        for (path, _) in &files {
            for name in &known.includes[*path].1 {
                if !names.contains(name) {
                    names.insert(name.clone());
                }
            }
        }
        names
    }

    /// What a program includes that can come from libraries. A header of the project with
    /// the same name wins, as in the compiler.
    fn wanted(&self, program: &Program, all: &[Own]) -> BTreeSet<String> {
        let Program {
            main,
            files,
            folders,
        } = *program;
        let mut names = self.included(main, files);
        // Large projects have thousands of names and files.
        let mut by_name: HashMap<&OsStr, Vec<&PathBuf>> = HashMap::new();
        for path in files {
            if let Some(name) = path.file_name() {
                by_name.entry(name).or_default().push(path);
            }
        }
        names.retain(|name| {
            let last = Path::new(name).file_name();
            let same = last.and_then(|last| by_name.get(last));
            !same.into_iter().flatten().any(|path| {
                // The folder of the library can be a part of the project.
                let is_other = all.iter().all(|own| !path.starts_with(&own.entry.folder));
                is_other && path.ends_with(name)
            })
        });
        names.retain(|name| !folders.iter().any(|folder| folder.join(name).is_file()));
        names
    }

    /// What a program includes that isn't a part of it.
    pub fn outside(&self, program: &Program) -> io::Result<BTreeSet<String>> {
        Ok(self.wanted(program, &self.all()?))
    }

    /// Compiles the libraries that a program needs, if something changed since the last
    /// time. `catalog` has those of the app. A program can use each that was downloaded
    /// before, as it does those of the person. `ids` are the ones that its project names.
    pub fn prepare(
        &self,
        program: &Program,
        ids: &[&str],
        catalog: &Shelf,
        compiler: &Compiler,
        watch: &Watch,
    ) -> Result<Made, Problem> {
        let all = self.all()?;
        let names = self.wanted(program, &all);
        // Each after what it needs.
        let mut used = Vec::new();
        let mut tried = HashSet::new();
        for name in &names {
            reach(name, None, &all, &mut tried, &mut used);
        }
        let mut ids = ids.to_vec();
        let in_main = read::includes(program.main);
        for name in &names {
            let known = recipe::with_header(name).filter(|recipe| catalog.is_downloaded(recipe));
            let Some(recipe) = known else { continue };
            let id = recipe.id.as_str();
            if ids.contains(&id) || used.iter().any(|own| own.header(name).is_some()) {
                continue;
            }
            // Other files can belong to another program, which this one doesn't wait for.
            let is_needed = in_main.iter().any(|include| include.name == name);
            if !is_needed && catalog.ready(&[id], compiler).is_none() {
                match catalog.prepare(&[id], compiler, watch) {
                    Ok(_) => {}
                    Err(Problem::Stopped) => return Err(Problem::Stopped),
                    Err(_) => continue,
                }
            }
            ids.push(id);
        }
        self.make(&used, &ids, catalog, compiler, watch)
    }

    /// Compiles one library, to see whether it works.
    pub fn try_one(
        &self,
        own: &Own,
        catalog: &Shelf,
        compiler: &Compiler,
        watch: &Watch,
    ) -> Result<Made, Problem> {
        let all = self.all()?;
        let mut found = Vec::new();
        let mut tried = HashSet::new();
        let headers = own.state.iter().flat_map(|library| &library.headers);
        for name in headers.take(1) {
            reach(name, None, &all, &mut tried, &mut found);
        }
        self.make(&found, &[], catalog, compiler, watch)
    }

    fn make(
        &self,
        used: &[Own],
        ids: &[&str],
        catalog: &Shelf,
        compiler: &Compiler,
        watch: &Watch,
    ) -> Result<Made, Problem> {
        let mut ids = ids.to_vec();
        let outside = used.iter().filter_map(|own| own.state.as_ref().ok());
        for name in outside.flat_map(|library| &library.outside) {
            if let Some(needed) = recipe::with_header(name)
                && !ids.contains(&needed.id.as_str())
                && !used.iter().any(|own| own.header(name).is_some())
            {
                ids.push(&needed.id);
            }
        }
        let others = match catalog.ready(&ids, compiler) {
            Some(ready) => ready,
            None => catalog.prepare(&ids, compiler, watch)?,
        };
        let _turn = catalog.turn(watch)?;
        let mut made = Made::default();
        let mut marks = String::new();
        for own in used {
            let library = match &own.state {
                Ok(library) => library,
                Err(problem) => {
                    made.failures.push(Failure {
                        name: own.entry.name.clone(),
                        problems: vec![Diagnostic::about_program(problem.clone())],
                    });
                    continue;
                }
            };
            watch.step(&own.entry.name, &own.entry.name, true);
            // It has parts of the headers that it needs inside.
            let mut mark = Sha256::new();
            mark.update(&own.mark);
            mark.update(&marks);
            let mark = short(mark);
            let place = self.built_of(&own.entry).join(&mark);
            let root = own.root();
            let job = Job {
                id: "library",
                build: &library.build,
                files: &root,
                place: &place,
                is_own: true,
            };
            let needed: Vec<Ready> = made.ready.iter().chain(&others).cloned().collect();
            fs::create_dir_all(&place)?;
            match make::make(&job, compiler, &needed, watch) {
                Ok(mut ready) => {
                    ready.version = mark.clone();
                    marks.push_str(&mark);
                    made.ready.insert(0, ready);
                    self.forget_old(&own.entry, &mark);
                }
                Err(Problem::Compiler(text)) => {
                    let mut problems = diagnostics::read(&text, &root);
                    if problems.is_empty() {
                        let words = Problem::Compiler(text).to_string();
                        problems.push(Diagnostic::about_program(words));
                    }
                    let name = own.entry.name.clone();
                    made.failures.push(Failure { name, problems });
                }
                Err(problem) => return Err(problem),
            }
        }
        made.ready.extend(others);
        Ok(made)
    }

    /// Every change makes a new folder. Compilers take turns, so the last few stay.
    fn forget_old(&self, entry: &Entry, mark: &str) {
        let Ok(folders) = fs::read_dir(self.built_of(entry)) else {
            return;
        };
        let mut old: Vec<_> = folders
            .flatten()
            .filter(|folder| folder.file_name() != mark)
            .filter_map(|folder| Some((folder.metadata().ok()?.modified().ok()?, folder.path())))
            .collect();
        old.sort();
        let extra = old.len().saturating_sub(3);
        for (_, path) in &old[..extra] {
            let _ = fs::remove_dir_all(path);
        }
    }
}

/// Finds the library that has a header, and first the ones that it needs itself.
fn reach(
    name: &str,
    asking: Option<&Own>,
    all: &[Own],
    tried: &mut HashSet<String>,
    found: &mut Vec<Own>,
) {
    let is_other = |own: &&Own| asking.is_none_or(|asking| asking.entry.name != own.entry.name);
    let mut others = all.iter().filter(is_other);
    let Some(own) = others.find(|own| own.header(name).is_some()) else {
        return;
    };
    if !tried.insert(own.entry.name.clone()) {
        return;
    }
    for name in own.state.iter().flat_map(|library| &library.outside) {
        reach(name, Some(own), all, tried, found);
    }
    found.push(own.clone());
}

fn is_same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// A name for a folder that every system takes, different for different names.
fn slug(name: &str) -> String {
    let name = name.to_lowercase();
    let plain: String = name
        .chars()
        .map(|sign| {
            if sign.is_ascii_alphanumeric() {
                sign
            } else {
                '-'
            }
        })
        .collect();
    let mut mark = Sha256::new();
    mark.update(name.as_bytes());
    format!("{plain}-{}", &short(mark)[..6])
}

fn short(mark: Sha256) -> String {
    let bytes = mark.finalize();
    bytes[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
