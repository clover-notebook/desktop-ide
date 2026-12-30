//! The libraries that programs can use: which are on this computer, and those that
//! are being downloaded or built now.

mod more;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;

use clover_build::libraries::{Including, collect, explain};
use clover_cmake::own as tools;
use clover_libraries::own::{From, Own, OwnShelf};
use clover_libraries::recipe::{self, Recipe};
use clover_libraries::{Problem, Shelf, Watch};
use clover_toolchain::build::Outcome;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::options::Ready;
use clover_words::t;
use clover_workspace::relocate;
use gpui_kit::{prelude::*, *};

use crate::preferences::{Preferences, change, settings};
use crate::{builder, places};

/// How often the window shows how far it is.
const TICK: Duration = Duration::from_millis(100);

struct Job {
    ids: Vec<String>,
    watch: Arc<Watch>,
}

/// The libraries of the person changed, or what is known about them.
pub struct OwnChanged;

impl EventEmitter<OwnChanged> for Libraries {}

/// All downloads are in another folder now.
pub struct Moved;

impl EventEmitter<Moved> for Libraries {}

/// Something was downloaded or built, whoever asked for it. clangd has to know, or the
/// headers stay unknown in the editor while the program runs already.
pub struct Arrived;

impl EventEmitter<Arrived> for Libraries {}

pub struct Libraries {
    shelf: Shelf,
    own_shelf: OwnShelf,
    jobs: Vec<Job>,
    here: HashSet<&'static str>,
    own: Vec<Own>,
    /// Those that didn't compile when someone needed them, by their names.
    broken: HashMap<String, Vec<Diagnostic>>,
    /// How far the downloads are on their way to another folder, in percent.
    moving: Option<Arc<AtomicU8>>,
    more: more::More,
}

impl Job {
    fn progress(&self, id: &str) -> Progress {
        let is_building = self.watch.is_building();
        let act = if is_building {
            t("Building")
        } else {
            t("Downloading")
        };
        let words = match self.watch.library() {
            None => t("Waiting").to_owned(),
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
            shelf: Shelf::new(places::downloads().join(places::LIBRARIES)),
            own_shelf: OwnShelf::new(&places::data(), &places::cache()),
            jobs: Vec::new(),
            here: HashSet::new(),
            own: Vec::new(),
            broken: HashMap::new(),
            moving: None,
            more: more::More::default(),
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

    pub fn shelf(&self) -> &Shelf {
        &self.shelf
    }

    pub fn own_shelf(&self) -> &OwnShelf {
        &self.own_shelf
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
            From::GitHub(origin) | From::Private(origin, _) => origin.repository.clone(),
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
        if self.jobs.len() == 1 && self.moving.is_none() {
            Self::tick(cx);
        }
        cx.notify();
    }

    fn end(&mut self, watch: &Arc<Watch>, cx: &mut Context<Self>) {
        self.jobs.retain(|job| !Arc::ptr_eq(&job.watch, watch));
        self.look();
        if watch.library().is_some() {
            cx.emit(Arrived);
        }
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
        own.chain(others)
            .chain(self.vcpkg().for_editor(compiler))
            .collect()
    }

    /// Downloads and builds what is missing of these libraries, and builds the others on
    /// this computer that a program includes. If it doesn't work, the answer is what to say instead of a
    /// build.
    pub fn prepare(
        &mut self,
        mut ids: Vec<String>,
        program: Option<Including>,
        compiler: &Compiler,
        stop: Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Vec<Ready>, Outcome>> {
        // A program that is started in the meantime waits for those that are on their way.
        for id in program.iter().flat_map(|it| self.coming_for(&it.main)) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        let known: Vec<&str> = ids.iter().map(String::as_str).collect();
        let ready = self.shelf.ready(&known, compiler);
        let has_any = !self.own.is_empty()
            || !self.here.is_empty()
            || self.vcpkg().for_editor(compiler).is_some();
        let program = program.filter(|_| has_any);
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
            collect(&ids, program, (&shelf, &own_shelf), &compiler, &watched)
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

    /// Downloads and builds several, one after the other, so that every program can use
    /// them. One that doesn't work says why and leaves the others alone.
    pub fn install(
        &mut self,
        recipes: Vec<&'static Recipe>,
        compiler: &Compiler,
        cx: &mut Context<Self>,
    ) -> Task<Vec<(&'static Recipe, Result<(), Problem>)>> {
        let mut jobs = Vec::new();
        for recipe in recipes {
            if self.progress(&recipe.id).is_none() {
                let watch = Arc::new(Watch::default());
                self.start(vec![recipe.id.clone()], &watch, cx);
                jobs.push((recipe, watch));
            }
        }
        let (shelf, compiler) = (self.shelf.clone(), compiler.clone());
        cx.spawn(async move |this, cx| {
            let mut results = Vec::new();
            for (recipe, watch) in jobs {
                let (shelf, compiler) = (shelf.clone(), compiler.clone());
                let watched = watch.clone();
                let work = cx.background_executor().spawn(async move {
                    if watched.is_stopped() {
                        return Err(Problem::Stopped);
                    }
                    let made = shelf.prepare(&[&recipe.id], &compiler, &watched);
                    made.map(drop)
                });
                let result = work.await;
                let _ = this.update(cx, |this, cx| this.end(&watch, cx));
                results.push((recipe, result));
            }
            results
        })
    }

    fn tick(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let goes_on = this.update(cx, |this, cx| {
                    cx.notify();
                    !this.jobs.is_empty() || this.moving.is_some()
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// How far the downloads are on their way, in percent.
    pub fn moving(&self) -> Option<u8> {
        let percent = self.moving.as_ref()?;
        Some(percent.load(Ordering::Relaxed))
    }

    /// Keeps all downloads in another folder, or in the usual one, and takes along what
    /// is there. The old files go away only once everything works without them.
    pub fn move_downloads(
        &mut self,
        chosen: Option<&Path>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let old = places::downloads();
        let new = chosen.map_or_else(places::cache, places::downloads_in);
        // The usual folder has no name in the settings, so that it can differ elsewhere.
        let setting = if new == places::cache() {
            Some(String::new())
        } else {
            new.to_str().map(str::to_owned)
        };
        let Some(setting) = setting else {
            return Task::ready(Err(t("The name of this folder has letters that can't be saved in the settings. Choose another one.").to_owned()));
        };
        if self.moving.is_some() || new == old {
            return Task::ready(Ok(()));
        }
        if places::is_ours(&new) && new != places::cache() {
            return Task::ready(Err(t(
                "This folder belongs to the downloads themselves. Choose one outside of it.",
            )
            .to_owned()));
        }
        let percent = Arc::new(AtomicU8::new(0));
        self.moving = Some(percent.clone());
        if self.jobs.is_empty() {
            Self::tick(cx);
        }
        cx.notify();
        let shelf = self.shelf.clone();
        let (from, to) = (old.clone(), new.clone());
        let work = cx.background_executor().spawn(async move {
            let mut folders = Vec::new();
            shelf.move_to(to.join(places::LIBRARIES), || {
                let versions = shelf.versions().into_iter();
                folders.extend(versions.map(|it| Path::new(places::LIBRARIES).join(it)));
                let tools = tools::kept(&from.join(places::TOOLS)).into_iter();
                folders.extend(tools.map(|it| Path::new(places::TOOLS).join(it)));
                let git = clover_git::own::kept(&from.join(places::TOOLS)).into_iter();
                folders.extend(git.map(|it| Path::new(places::TOOLS).join(it)));
                relocate::copy_folders(&from, &to, &folders, |now| {
                    percent.store(now, Ordering::Relaxed);
                })
            })?;
            Ok::<_, std::io::Error>(folders)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let is_saved = cx.update(|cx| {
                if result.is_ok() {
                    places::set_downloads(&setting);
                    builder::forget_tools();
                    change(cx, |values| values.build.downloads.clone_from(&setting));
                }
                let _ = this.update(cx, |this, cx| {
                    this.moving = None;
                    this.look();
                    this.look_at_more(None, cx);
                    if result.is_ok() {
                        cx.emit(Moved);
                    }
                    cx.notify();
                });
                settings(cx).build.downloads == setting
                    && cx.global::<Preferences>().unsaved.is_none()
            });
            let folders = result.map_err(|error| {
                t!("The downloads stay where they are, because {new} can't take them: {error}", new = new.display(), error)
            })?;
            if !is_saved {
                // After a restart, the app would look for them in the old folder.
                return Ok(());
            }
            let folder = old.clone();
            let work = cx
                .background_executor()
                .spawn(async move { relocate::remove_folders(&folder, &folders) });
            work.await.map_err(|error| {
                t!("Everything is in the new folder now, but some old files in {old} are still there: {error}", old = old.display(), error)
            })
        })
    }

    pub fn progress(&self, id: &str) -> Option<Progress> {
        let job = self
            .jobs
            .iter()
            .find(|job| job.ids.iter().any(|it| it == id))?;
        Some(job.progress(id))
    }

    /// Those of the catalog that are being downloaded or built, and that a text includes or
    /// that bring what it includes.
    fn coming_for(&self, text: &str) -> Vec<String> {
        let ids = self.jobs.iter().flat_map(|job| &job.ids);
        let mut ids: Vec<String> = ids
            .filter(|id| recipe::find(id).is_some())
            .cloned()
            .collect();
        if !ids.is_empty() {
            let included = recipe::included(text);
            ids.retain(|id| {
                let brought = recipe::with_needs(&[id]);
                included
                    .iter()
                    .any(|one| brought.iter().any(|it| it.id == one.id))
            });
        }
        ids
    }

    /// Those that a text includes and that aren't ready for this compiler.
    pub fn missing_for(&self, text: &str, compiler: &Compiler) -> Vec<&'static Recipe> {
        let mut missing = recipe::included(text);
        missing.retain(|recipe| self.shelf.ready(&[&recipe.id], compiler).is_none());
        missing
    }

    pub fn is_busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// What someone who looks at this text waits for.
    pub fn waited_for(&self, text: &str) -> Option<Progress> {
        self.coming_for(text).first()?;
        let mut jobs = self.jobs.iter();
        let job = jobs.find(|job| job.watch.library().is_some())?;
        Some(job.progress(""))
    }

    /// A library of the person that is being added.
    pub fn coming(&self) -> Option<(String, Progress)> {
        let is_own = |id: &&String| recipe::find(id).is_none() && !more::is_of_vcpkg(id);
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
        let is_going_on = |job: &&Job| job.watch.library().is_some();
        let job = self.jobs.iter().find(is_going_on)?;
        let name = job.watch.library()?.name;
        let act = match job.watch.is_building() {
            true => t("Building"),
            false => t("Downloading"),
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
