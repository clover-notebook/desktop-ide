//! The libraries that programs can use: which are on this computer, and those that
//! are being downloaded or built now.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use clover_libraries::recipe::{self, Recipe};
use clover_libraries::{Problem, Shelf, Watch};
use clover_toolchain::build::Outcome;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::options::Ready;
use gpui_kit::{prelude::*, *};

use crate::places;

/// How often the window shows how far it is.
const TICK: Duration = Duration::from_millis(100);

struct Job {
    ids: Vec<String>,
    watch: Arc<Watch>,
}

pub struct Libraries {
    shelf: Shelf,
    jobs: Vec<Job>,
    here: HashSet<&'static str>,
}

/// How far a library is.
pub struct Progress {
    /// Such as "Downloading" or "Building GLFW".
    pub words: String,
    pub percent: u8,
}

impl Libraries {
    pub fn new() -> Self {
        let mut libraries = Self {
            shelf: Shelf::new(places::cache().join("libraries")),
            jobs: Vec::new(),
            here: HashSet::new(),
        };
        libraries.look();
        libraries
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
        let usable = |id: &&str| self.shelf.ready(&[id], compiler).is_some();
        let ids: Vec<&str> = self.here.iter().copied().filter(usable).collect();
        self.shelf.ready(&ids, compiler).unwrap_or_default()
    }

    /// Downloads and builds what is missing of these libraries. If it doesn't work,
    /// the answer is what to say instead of a build.
    pub fn prepare(
        &mut self,
        ids: Vec<String>,
        compiler: &Compiler,
        stop: Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Vec<Ready>, Outcome>> {
        let known: Vec<&str> = ids.iter().map(String::as_str).collect();
        if let Some(ready) = self.shelf.ready(&known, compiler) {
            return Task::ready(Ok(ready));
        }
        let watch = Arc::new(Watch::new(stop));
        let job = Job {
            ids: ids.clone(),
            watch: watch.clone(),
        };
        self.jobs.push(job);
        if self.jobs.len() == 1 {
            Self::tick(cx);
        }
        cx.notify();
        let (shelf, compiler, watched) = (self.shelf.clone(), compiler.clone(), watch.clone());
        let work = cx.background_executor().spawn(async move {
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            shelf.prepare(&ids, &compiler, &watched)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.jobs.retain(|job| !Arc::ptr_eq(&job.watch, &watch));
                this.look();
                cx.notify();
            });
            result.map_err(|problem| explain(&problem, watch.library()))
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
        let act = match job.watch.is_building() {
            true => "Building",
            false => "Downloading",
        };
        let words = match job.watch.library() {
            None => "Waiting".to_owned(),
            Some(recipe) if recipe.id == id => act.to_owned(),
            Some(recipe) => format!("{act} {}", recipe.name),
        };
        let percent = job.watch.percent();
        Some(Progress { words, percent })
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
        let name = &job.watch.library()?.name;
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

fn explain(problem: &Problem, library: Option<&Recipe>) -> Outcome {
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
