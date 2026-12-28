//! The CMake project of the open folder: what it builds, read again whenever its files
//! change. Building it is in `workbench/cmake.rs`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clover_cmake::model::{Configuration, Model};
use clover_cmake::own::{self, Package};
use clover_cmake::presets::{self, Preset};
use clover_cmake::project::{Choice, Outcome, Setup};
use clover_cmake::tools::{self, Tools};
use clover_toolchain::build::Turns;
use clover_toolchain::compiler::{Compiler, Family};
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::options::Options;
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};

use crate::places;

/// People write more than one line, and each save would read everything again.
const SETTLE: Duration = Duration::from_millis(700);

/// The ways to build that CMake knows without a preset, in our words.
pub const KINDS: [(&str, &str); 4] = [
    ("Debug", "Debug"),
    ("Release", "Release"),
    ("RelWithDebInfo", "Release that can be debugged"),
    ("MinSizeRel", "Smallest files"),
];

/// What someone chose for a project. The session keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chosen {
    /// The program that Run starts, instead of the one of the open file.
    pub target: Option<String>,
    /// One of `KINDS`. Without one it is Debug.
    pub kind: Option<String>,
    /// It takes the place of the kind.
    pub preset: Option<String>,
}

impl Chosen {
    pub fn choice(&self) -> Choice {
        match &self.preset {
            Some(preset) => Choice::Preset(preset.clone()),
            None => Choice::Kind(self.kind().to_owned()),
        }
    }

    pub fn kind(&self) -> &str {
        self.kind.as_deref().unwrap_or(KINDS[0].0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The folder is no CMake project, or none is open.
    None,
    /// Reading a project runs its code, so someone has to trust it first.
    Untrusted,
    /// CMake, or what starts the compilers for it, isn't on this computer.
    Missing,
    Reading,
    Ready,
    Failed,
}

/// Everything that needs another reading when it changes.
#[derive(Clone, PartialEq)]
pub struct Wanted {
    pub folder: PathBuf,
    pub compiler: Compiler,
    pub choice: Choice,
}

pub enum CMakeEvent {
    /// The project was read, or couldn't be.
    Read,
}

pub struct CMake {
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
}

impl EventEmitter<CMakeEvent> for CMake {}

struct Answer {
    tools: Option<Tools>,
    presets: Vec<Preset>,
    outcome: Option<Outcome<Model>>,
}

impl CMake {
    pub fn new() -> Self {
        Self {
            state: State::None,
            wanted: None,
            tools: None,
            model: None,
            presets: Vec::new(),
            problems: Vec::new(),
            details: String::new(),
            turns: Turns::default(),
            stop: Arc::default(),
            reading: None,
        }
    }

    /// Call it whenever one of these may have changed.
    pub fn follow(&mut self, wanted: Option<Wanted>, is_trusted: bool, cx: &mut Context<Self>) {
        let waits = wanted.is_some() && !is_trusted;
        let wanted = wanted.filter(|_| is_trusted);
        let state = if waits { State::Untrusted } else { State::None };
        if self.wanted == wanted && (wanted.is_some() || self.state == state) {
            return;
        }
        let folder = |wanted: &Option<Wanted>| wanted.as_ref().map(|it| it.folder.clone());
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
                && (clover_cmake::is_part(path) || known.is_some_and(|files| files.contains(path)))
        };
        if paths.iter().any(is_part) {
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
                    this.tools = Some(tools);
                    this.model = Some(Rc::new(model));
                    cx.emit(CMakeEvent::Read);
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
                let words = format!("CMake can't read the project: {error}");
                self.problems = vec![Diagnostic::about_program(words)];
                self.state = State::Failed;
            }
        }
        cx.emit(CMakeEvent::Read);
        cx.notify();
    }

    /// A build can read the project again.
    pub fn use_model(&mut self, model: Model, cx: &mut Context<Self>) {
        if self.model.as_deref() != Some(&model) {
            self.model = Some(Rc::new(model));
            cx.emit(CMakeEvent::Read);
        }
        self.state = State::Ready;
        self.forget_problems();
        cx.notify();
    }

    pub fn model(&self) -> Option<&Rc<Model>> {
        self.model.as_ref()
    }

    /// What has to be downloaded first. Only for the state `Missing`.
    pub fn missing(&self) -> Vec<&'static Package> {
        own::missing(self.tools.as_ref())
    }

    /// What is built now, of a project that knows several ways.
    pub fn configuration(&self) -> Option<&Configuration> {
        let wanted = self.wanted.as_ref()?;
        self.model.as_ref()?.configuration(kind_of(&wanted.choice))
    }

    /// How to build it: as it was chosen, for the debugger, or with checks.
    pub fn setup(&self, is_debugged: bool, has_checks: bool) -> Option<Setup> {
        let mut wanted = self.wanted.clone()?;
        if let Choice::Kind(kind) = &mut wanted.choice {
            // In optimized code, lines run in another order and variables are gone.
            let is_optimized = !matches!(kind.as_str(), "Debug" | "RelWithDebInfo");
            if (is_debugged || has_checks) && is_optimized {
                *kind = "Debug".to_owned();
            }
        }
        Some(setup(&wanted, self.tools.clone()?, has_checks))
    }
}

/// Of a preset, nobody knows it before CMake has read the project.
pub fn kind_of(choice: &Choice) -> &str {
    match choice {
        Choice::Kind(kind) => kind,
        Choice::Preset(_) => KINDS[0].0,
    }
}

fn setup(wanted: &Wanted, tools: Tools, has_checks: bool) -> Setup {
    let compiler = &wanted.compiler;
    let (mut compile_flags, mut link_flags) = (Vec::new(), Vec::new());
    if has_checks {
        (compile_flags, link_flags) = Options::flags_of_checks(compiler);
    }
    if compiler.family == Family::Clang && kind_of(&wanted.choice) == "Debug" {
        // As in our own builds, for a std::string in the debugger.
        compile_flags.push("-fstandalone-debug".to_owned());
    }
    let mut hasher = DefaultHasher::new();
    (&wanted.folder, &wanted.choice, has_checks).hash(&mut hasher);
    (&compiler.c, &compiler.version, &tools.cmake, &tools.version).hash(&mut hasher);
    // Short, because Windows has trouble with long paths and CMake makes them longer.
    let name = format!("cmake-{:016x}", hasher.finish());
    Setup {
        tools,
        source: wanted.folder.clone(),
        place: places::cache().join("build").join(name),
        compiler: wanted.compiler.clone(),
        choice: wanted.choice.clone(),
        compile_flags,
        link_flags,
    }
}

/// Where the downloaded tools are.
pub fn shelf() -> PathBuf {
    places::cache().join("tools")
}

pub fn find_tools() -> Option<Tools> {
    tools::find(&own::folders(&shelf()))
}

/// Where nothing can be downloaded, CMake may still know a way.
fn is_enough(tools: &Tools) -> bool {
    own::missing(Some(tools)).is_empty()
}

/// What the project built when it was read the last time, maybe days ago. With it,
/// everything works while CMake looks for changes.
fn known(wanted: &Wanted) -> Option<(Tools, Model)> {
    let tools = find_tools().filter(is_enough)?;
    let model = setup(wanted, tools.clone(), false).model().ok()?;
    Some((tools, model))
}

fn ask(wanted: &Wanted, turns: &Turns, stop: &AtomicBool) -> io::Result<Answer> {
    let mut answer = Answer {
        tools: find_tools(),
        presets: Vec::new(),
        outcome: None,
    };
    let Some(tools) = answer.tools.clone().filter(is_enough) else {
        return Ok(answer);
    };
    match presets::list(&tools, &wanted.folder)? {
        Ok(presets) => answer.presets = presets,
        Err(words) => {
            let mut problem = Diagnostic::about_program(first_line(&words));
            (problem.file, problem.line) = (wanted.folder.join(presets::FILE_NAME), 1);
            answer.outcome = Some(Outcome::Failed {
                problems: vec![problem],
                details: words,
            });
            return Ok(answer);
        }
    }
    let setup = setup(wanted, tools, false);
    answer.outcome = Some(turns.take(&setup.place, || setup.read(stop))?);
    Ok(answer)
}

fn first_line(words: &str) -> String {
    let line = words.lines().next().unwrap_or_default();
    line.trim_start_matches("CMake Error: ").to_owned()
}

/// Whether CMake builds this folder.
pub fn is_project(folder: &Path) -> bool {
    clover_cmake::is_project(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_preset_takes_the_place_of_the_kind() {
        let mut chosen = Chosen::default();
        assert_eq!(chosen.choice(), Choice::Kind("Debug".into()));
        chosen.kind = Some("Release".into());
        assert_eq!(kind_of(&chosen.choice()), "Release");
        chosen.preset = Some("fast".into());
        assert_eq!(chosen.choice(), Choice::Preset("fast".into()));
        // An older session has none of it.
        assert_eq!(
            serde_json::from_str::<Chosen>("{}").unwrap(),
            Chosen::default()
        );
    }
}
