//! The libraries that programs can use: which are on this computer, and those that
//! are being downloaded or built now.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use clover_libraries::own::{From, Own, OwnShelf};
use clover_libraries::recipe::{self, Recipe};
use clover_libraries::{Named, Problem, Shelf, Watch};
use clover_toolchain::build::Outcome;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::options::Ready;
use clover_workspace::files;
use gpui_kit::{prelude::*, *};

use crate::places;

/// How often the window shows how far it is.
const TICK: Duration = Duration::from_millis(100);

struct Job {
    ids: Vec<String>,
    watch: Arc<Watch>,
}

/// Its code says which libraries of the person it needs.
pub struct Including {
    pub main: String,
    pub others: Others,
}

/// The other files that can be parts of a program.
pub enum Others {
    Nothing,
    Known(Arc<Vec<PathBuf>>),
    /// All in this folder.
    In(PathBuf),
}

impl Others {
    fn list(self) -> std::io::Result<Arc<Vec<PathBuf>>> {
        Ok(match self {
            Self::Nothing => Arc::default(),
            Self::Known(files) => files,
            Self::In(folder) => {
                let all = files::list(&folder)?.into_iter();
                let files = all.filter(|entry| !entry.is_folder);
                Arc::new(files.map(|entry| entry.path).collect())
            }
        })
    }
}

/// The libraries of the person changed, or what is known about them.
pub struct OwnChanged;

impl EventEmitter<OwnChanged> for Libraries {}

pub struct Libraries {
    shelf: Shelf,
    own_shelf: OwnShelf,
    jobs: Vec<Job>,
    here: HashSet<&'static str>,
    own: Vec<Own>,
    /// Those that didn't compile when someone needed them, by their names.
    broken: HashMap<String, Vec<Diagnostic>>,
}

impl Job {
    fn progress(&self, id: &str) -> Progress {
        let is_building = self.watch.is_building();
        let act = if is_building {
            "Building"
        } else {
            "Downloading"
        };
        let words = match self.watch.library() {
            None => "Waiting".to_owned(),
            Some(library) if library.id == id => act.to_owned(),
            Some(library) => format!("{act} {}", library.name),
        };
        Progress {
            words,
            percent: self.watch.percent(),
        }
    }
}

/// How far a library is.
pub struct Progress {
    /// Such as "Downloading" or "Building GLFW".
    pub words: String,
    pub percent: u8,
}

impl Libraries {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut libraries = Self {
            shelf: Shelf::new(places::cache().join("libraries")),
            own_shelf: OwnShelf::new(&places::data(), &places::cache()),
            jobs: Vec::new(),
            here: HashSet::new(),
            own: Vec::new(),
            broken: HashMap::new(),
        };
        libraries.look();
        libraries.look_at_own(cx);
        libraries
    }

    /// The libraries that the person added.
    pub fn own(&self) -> &[Own] {
        &self.own
    }

    pub fn find_own(&self, name: &str) -> Option<&Own> {
        self.own.iter().find(|own| own.entry.name == name)
    }

    pub fn is_copy(&self, own: &Own) -> bool {
        own.is_copy(&self.own_shelf)
    }

    /// Why one of them can't be used, if someone tried it.
    pub fn problems(&self, name: &str) -> &[Diagnostic] {
        self.broken.get(name).map_or(&[], Vec::as_slice)
    }

    /// Reads their files again, because they can change at any time.
    pub fn look_at_own(&self, cx: &mut Context<Self>) {
        let shelf = self.own_shelf.clone();
        let work = cx.background_executor().spawn(async move { shelf.all() });
        cx.spawn(async move |this, cx| {
            let all = work.await;
            let _ = this.update(cx, |this, cx| {
                // A damaged list says so once someone adds a library.
                this.set_own(all.unwrap_or_default(), cx);
            });
        })
        .detach();
    }

    fn set_own(&mut self, own: Vec<Own>, cx: &mut Context<Self>) {
        let facts = |all: &[Own]| -> Vec<_> {
            let facts = all
                .iter()
                .map(|own| (own.entry.clone(), own.version().to_owned()));
            facts.collect()
        };
        let (before, now) = (facts(&self.own), facts(&own));
        // Nobody knows yet whether a changed one works now.
        for (entry, version) in &now {
            if !before.iter().any(|(_, old)| old == version) {
                self.broken.remove(&entry.name);
            }
        }
        let is_new = before != now;
        self.own = own;
        if is_new {
            cx.emit(OwnChanged);
        }
        cx.notify();
    }

    /// Adds a library, or gets its newest version, and tries to compile it. The answer has
    /// the name that it has now.
    pub fn add_own(
        &mut self,
        from: From,
        compiler: Option<Compiler>,
        cx: &mut Context<Self>,
    ) -> Task<Result<String, String>> {
        let watch = Arc::new(Watch::default());
        let id = match &from {
            From::GitHub(origin) => origin.repository.clone(),
            From::Folder(path) | From::Zip(path) => path.display().to_string(),
        };
        self.start(vec![id], &watch, cx);
        let (own_shelf, shelf, watched) =
            (self.own_shelf.clone(), self.shelf.clone(), watch.clone());
        let work = cx.background_executor().spawn(async move {
            let own = own_shelf.add(from, &watched)?;
            let failures = match compiler {
                None => Vec::new(),
                Some(compiler) => {
                    let made = own_shelf.try_one(&own, &shelf, &compiler, &watched)?;
                    made.failures
                }
            };
            Ok::<_, Problem>((own.entry.name, failures, own_shelf.all()?))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| this.end(&watch, cx));
            let (name, failures, all) = match result {
                Ok(result) => result,
                Err(problem) => {
                    // It can be in the list already.
                    let _ = this.update(cx, |this, cx| this.look_at_own(cx));
                    return Err(problem.to_string());
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.set_own(all, cx);
                this.broken.remove(&name);
                for failure in failures {
                    this.broken.insert(failure.name, failure.problems);
                }
            });
            Ok(name)
        })
    }

    pub fn remove_own(&mut self, name: &str, cx: &mut Context<Self>) -> std::io::Result<()> {
        self.own_shelf.remove(name)?;
        self.broken.remove(name);
        self.look_at_own(cx);
        Ok(())
    }

    fn start(&mut self, ids: Vec<String>, watch: &Arc<Watch>, cx: &mut Context<Self>) {
        let watch = watch.clone();
        self.jobs.push(Job { ids, watch });
        if self.jobs.len() == 1 {
            Self::tick(cx);
        }
        cx.notify();
    }

    fn end(&mut self, watch: &Arc<Watch>, cx: &mut Context<Self>) {
        self.jobs.retain(|job| !Arc::ptr_eq(&job.watch, watch));
        self.look();
        cx.notify();
    }

    fn look(&mut self) {
        let here = recipe::all().iter().filter(|it| self.shelf.has(it));
        self.here = here.map(|it| it.id.as_str()).collect();
    }

    /// Whether it was downloaded.
    pub fn has(&self, id: &str) -> bool {
        self.here.contains(id)
    }

    /// All that programs could use now.
    pub fn ready(&self, compiler: &Compiler) -> Vec<Ready> {
        let own = self.own.iter().filter_map(Own::for_editor);
        let usable = |id: &&str| self.shelf.ready(&[id], compiler).is_some();
        let ids: Vec<&str> = self.here.iter().copied().filter(usable).collect();
        let others = self.shelf.ready(&ids, compiler).unwrap_or_default();
        own.chain(others).collect()
    }

    /// Downloads and builds what is missing of these libraries, and of those of the person
    /// that a program includes. If it doesn't work, the answer is what to say instead of a
    /// build.
    pub fn prepare(
        &mut self,
        ids: Vec<String>,
        program: Option<Including>,
        compiler: &Compiler,
        stop: Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Vec<Ready>, Outcome>> {
        let known: Vec<&str> = ids.iter().map(String::as_str).collect();
        let ready = self.shelf.ready(&known, compiler);
        let program = program.filter(|_| !self.own.is_empty());
        if let (Some(ready), None) = (&ready, &program) {
            return Task::ready(Ok(ready.clone()));
        }
        let watch = Arc::new(Watch::new(stop));
        // Cards don't show that something is there already.
        let shown = if ready.is_none() {
            ids.clone()
        } else {
            Vec::new()
        };
        self.start(shown, &watch, cx);
        let (shelf, own_shelf) = (self.shelf.clone(), self.own_shelf.clone());
        let (compiler, watched) = (compiler.clone(), watch.clone());
        let work = cx.background_executor().spawn(async move {
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            let Some(Including { main, others }) = program else {
                return Ok((shelf.prepare(&ids, &compiler, &watched)?, None));
            };
            let files = others.list()?;
            let made = own_shelf.prepare(&main, &files, &ids, &shelf, &compiler, &watched)?;
            Ok((made.ready, Some((made.failures, own_shelf.all()?))))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| this.end(&watch, cx));
            let (ready, own) =
                result.map_err(|problem: Problem| explain(&problem, watch.library()))?;
            if let Some((failures, all)) = own {
                let _ = this.update(cx, |this, cx| {
                    let broken = failures
                        .into_iter()
                        .map(|failure| (failure.name, failure.problems));
                    this.set_own(all, cx);
                    this.broken = broken.collect();
                });
            }
            Ok(ready)
        })
    }

    fn tick(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let goes_on = this.update(cx, |this, cx| {
                    cx.notify();
                    !this.jobs.is_empty()
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn progress(&self, id: &str) -> Option<Progress> {
        let job = self
            .jobs
            .iter()
            .find(|job| job.ids.iter().any(|it| it == id))?;
        Some(job.progress(id))
    }

    /// A library of the person that is being added.
    pub fn coming(&self) -> Option<(String, Progress)> {
        let is_own = |id: &&String| recipe::find(id).is_none();
        let mut own = self.jobs.iter().filter_map(|job| {
            let id = job.ids.iter().find(is_own)?;
            Some((id.clone(), job.progress(id)))
        });
        own.next()
    }

    pub fn stop(&self, id: &str) {
        let jobs = self.jobs.iter();
        for job in jobs.filter(|job| job.ids.iter().any(|it| it == id)) {
            job.watch.stop();
        }
    }

    /// For the status bar, such as "Building raylib, 40 %".
    pub fn status(&self) -> Option<String> {
        let job = self.jobs.first()?;
        let name = job.watch.library()?.name;
        let act = match job.watch.is_building() {
            true => "Building",
            false => "Downloading",
        };
        Some(format!("{act} {name}, {} %", job.watch.percent()))
    }

    /// Deletes the files of a library from this computer.
    pub fn delete(&mut self, recipe: &Recipe, cx: &mut Context<Self>) -> std::io::Result<()> {
        let result = self.shelf.remove(recipe);
        self.look();
        cx.notify();
        result
    }
}

fn explain(problem: &Problem, library: Option<Named>) -> Outcome {
    if matches!(problem, Problem::Stopped) {
        return Outcome::Stopped;
    }
    let message = match (problem, library) {
        // It says the name itself.
        (Problem::System(_), _) | (_, None) => problem.to_string(),
        (_, Some(library)) => format!("{} can't be used yet. {problem}", library.name),
    };
    Outcome::Failed {
        problems: vec![Diagnostic::about_program(message)],
        details: String::new(),
    }
}
