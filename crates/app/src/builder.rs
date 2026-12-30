//! The project of the open folder that CMake, Meson or Make builds: what it is made of, read
//! again whenever its files change. Building it is in `workbench/builder.rs`.

use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub use clover_build::system::*;
use clover_cmake::model::{Configuration, Model};
use clover_cmake::own::{self, Package};
use clover_cmake::presets::Preset;
use clover_cmake::project::Outcome;
use clover_cmake::tools::{self, Tools};
use clover_toolchain::build::Turns;
use clover_toolchain::diagnostics::Diagnostic;
use clover_words::t;
use gpui_kit::{prelude::*, *};

/// People write more than one line, and each save would read everything again.
const SETTLE: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing but the app builds this folder, or none is open.
    None,
    /// Reading a project runs its code, so someone has to trust it first.
    Untrusted,
    /// CMake, or what starts the compilers for it, isn't on this computer.
    Missing,
    Reading,
    Ready,
    Failed,
}

pub enum BuilderEvent {
    /// The project was read, or couldn't be.
    Read,
}

pub struct Builder {
    pub state: State,
    wanted: Option<Wanted>,
    tools: Option<Tools>,
    model: Option<Rc<Model>>,
    pub presets: Vec<Preset>,
    pub problems: Vec<Diagnostic>,
    pub details: String,
    /// Reading and building use the same folder.
    pub turns: Turns,
    stop: Arc<AtomicBool>,
    reading: Option<Task<()>>,
    /// Someone else changed how it is built. Reading that runs their code, so it waits.
    pub is_held: bool,
}

impl EventEmitter<BuilderEvent> for Builder {}

impl Builder {
    pub fn new() -> Self {
        Self {
            state: State::None,
            wanted: None,
            tools: None,
            model: None,
            presets: Vec::new(),
            problems: Vec::new(),
            details: String::new(),
            turns: clover_build::turns(),
            stop: Arc::default(),
            reading: None,
            is_held: false,
        }
    }

    /// Call it whenever one of these may have changed.
    pub fn follow(&mut self, wanted: Option<Wanted>, is_trusted: bool, cx: &mut Context<Self>) {
        let waits = wanted.is_some() && !is_trusted;
        let wanted = wanted.filter(|_| is_trusted);
        let state = if waits { State::Untrusted } else { State::None };
        let folder = |wanted: &Option<Wanted>| wanted.as_ref().map(|it| it.folder.clone());
        if self.is_held && folder(&self.wanted) == folder(&wanted) {
            return;
        }
        self.is_held = false;
        if self.wanted == wanted && (wanted.is_some() || self.state == state) {
            return;
        }
        if folder(&self.wanted) != folder(&wanted) {
            self.presets.clear();
        }
        self.stop();
        self.wanted = wanted;
        self.state = state;
        self.model = None;
        self.forget_problems();
        if self.wanted.is_some() {
            self.read(Duration::ZERO, cx);
        } else {
            self.reading = None;
            cx.notify();
        }
    }

    fn forget_problems(&mut self) {
        self.problems.clear();
        self.details.clear();
    }

    /// Reads it again if one of these files is part of how it is built.
    pub fn changed(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let Some(wanted) = &self.wanted else { return };
        let known = self.model.as_ref().map(|model| &model.files);
        let is_part = |path: &PathBuf| {
            path.starts_with(&wanted.folder)
                && (wanted.system.is_part(path) || known.is_some_and(|files| files.contains(path)))
        };
        if !self.is_held && paths.iter().any(is_part) {
            self.stop();
            self.read(SETTLE, cx);
        }
    }

    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        if self.wanted.is_some() {
            self.stop();
            self.read(Duration::ZERO, cx);
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn read(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let Some(wanted) = self.wanted.clone() else {
            return;
        };
        self.stop = Arc::new(AtomicBool::new(false));
        self.state = State::Reading;
        cx.notify();
        let (stop, turns) = (self.stop.clone(), self.turns.clone());
        let timer = cx.background_executor().clone();
        let mark = stop.clone();
        self.reading = Some(cx.spawn(async move |this, cx| {
            timer.timer(pause).await;
            let before = wanted.clone();
            let known = timer.spawn(async move { known(&before) }).await;
            let _ = this.update(cx, |this, cx| {
                if let (Some((tools, model)), None, true) =
                    (known, &this.model, Arc::ptr_eq(&this.stop, &mark))
                {
                    this.tools = tools;
                    this.model = Some(Rc::new(model));
                    cx.emit(BuilderEvent::Read);
                    cx.notify();
                }
            });
            let answer = timer
                .spawn(async move { ask(&wanted, &turns, &stop) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Someone wanted something else in the meantime.
                if Arc::ptr_eq(&this.stop, &mark) {
                    this.take(answer, cx);
                }
            });
        }));
    }

    fn take(&mut self, answer: io::Result<Answer>, cx: &mut Context<Self>) {
        self.reading = None;
        self.forget_problems();
        match answer {
            Ok(answer) => {
                self.tools = answer.tools;
                self.presets = answer.presets;
                self.state = match answer.outcome {
                    None => State::Missing,
                    Some(Outcome::Done { result, warnings }) => {
                        self.model = Some(Rc::new(result));
                        self.problems = warnings;
                        State::Ready
                    }
                    Some(Outcome::Failed { problems, details }) => {
                        (self.problems, self.details) = (problems, details);
                        State::Failed
                    }
                    Some(Outcome::Stopped) => State::Failed,
                };
            }
            Err(error) => {
                let system = self.wanted.as_ref().map_or(System::CMake, |it| it.system);
                let words = t!(
                    "{name} can't read the project: {error}",
                    name = system.name(),
                    error
                );
                self.problems = vec![Diagnostic::about_program(words)];
                self.state = State::Failed;
            }
        }
        cx.emit(BuilderEvent::Read);
        cx.notify();
    }

    /// A build can read the project again.
    pub fn use_model(&mut self, model: Model, cx: &mut Context<Self>) {
        if self.model.as_deref() != Some(&model) {
            self.model = Some(Rc::new(model));
            cx.emit(BuilderEvent::Read);
        }
        self.state = State::Ready;
        self.forget_problems();
        cx.notify();
    }

    /// What builds the project, once someone trusts it.
    pub fn system(&self) -> Option<System> {
        Some(self.wanted.as_ref()?.system)
    }

    pub fn model(&self) -> Option<&Rc<Model>> {
        self.model.as_ref()
    }

    /// What has to be downloaded first. Only for the state `Missing`.
    pub fn missing(&self) -> Vec<&'static Package> {
        own::missing(self.tools.as_ref(), self.needed())
    }

    /// The version of CMake that the project asks for.
    fn needed(&self) -> Option<(u32, u32)> {
        tools::needed(&self.wanted.as_ref()?.folder)
    }

    /// The version that it needs, and the older one that is here.
    pub fn too_old(&self) -> Option<(String, &str)> {
        let (tools, (first, second)) = (self.tools.as_ref()?, self.needed()?);
        let is_enough = tools.is_enough_for(Some((first, second)));
        (!is_enough).then(|| (format!("{first}.{second}"), tools.version.as_str()))
    }

    /// What is built now, of a project that knows several ways.
    pub fn configuration(&self) -> Option<&Configuration> {
        let wanted = self.wanted.as_ref()?;
        self.model.as_ref()?.configuration(kind_of(&wanted.choice))
    }

    /// How to build it: as it was chosen, with something more for one run.
    pub fn setup(&self, extra: Extra) -> Option<Setup> {
        self.wanted.as_ref()?.setup(self.tools.as_ref(), extra)
    }
}
