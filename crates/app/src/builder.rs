//! The project of the open folder that CMake, Meson or Make builds: what it is made of, read
//! again whenever its files change. Building it is in `workbench/builder.rs`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, RwLock};
use std::time::Duration;

use clover_cmake::model::{Configuration, Model};
use clover_cmake::own::{self, Package};
use clover_cmake::presets::{self, Preset};
use clover_cmake::project::{self, Choice, Outcome};
use clover_cmake::tools::{self, Tools};
use clover_make::list;
use clover_profile::Profiler;
use clover_toolchain::build::Turns;
use clover_toolchain::compiler::{Compiler, Family};
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::options::Options;
use clover_words::{msg, t};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};

use crate::places;

/// People write more than one line, and each save would read everything again.
const SETTLE: Duration = Duration::from_millis(700);

/// The ways to build that CMake and Meson know without a preset, in our words.
pub const KINDS: [(&str, &str); 4] = [
    ("Debug", "Debug"),
    ("Release", "Release"),
    ("RelWithDebInfo", msg("Release that can be debugged")),
    ("MinSizeRel", msg("Smallest files")),
];

/// The name for everything that a project builds.
pub const ALL: &str = "all";

/// Looking through `PATH` each time would be a waste.
static MAKE: LazyLock<Option<PathBuf>> = LazyLock::new(clover_make::find_make);
/// `None` until someone asks for it.
static MESON: RwLock<Option<Option<clover_meson::Tools>>> = RwLock::new(None);

fn find_meson() -> Option<clover_meson::Tools> {
    if let Some(known) = MESON.read().expect("no thread fails").as_ref() {
        return known.clone();
    }
    let found = clover_meson::find(&own_folders());
    *MESON.write().expect("no thread fails") = Some(found.clone());
    found
}

/// Our own tools are in another folder now, and Meson can use our Ninja.
pub fn forget_tools() {
    *MESON.write().expect("no thread fails") = None;
}

/// What builds a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    CMake,
    Meson,
    Make,
    /// Nothing that we can start, but a list says how each file is compiled.
    List,
}

impl System {
    /// Without Meson or Make on the computer, the app builds such a project by itself as
    /// well as it can. CMake can be had with a button.
    pub fn of(folder: &Path) -> Option<Self> {
        if clover_cmake::is_project(folder) {
            return Some(Self::CMake);
        }
        if clover_meson::is_project(folder) && find_meson().is_some() {
            return Some(Self::Meson);
        }
        if clover_make::is_project(folder) && MAKE.is_some() {
            return Some(Self::Make);
        }
        list::file_of(folder).map(|_| Self::List)
    }

    /// The same, for what can also build the programs of the folder.
    pub fn that_builds(folder: &Path) -> Option<Self> {
        Self::of(folder).filter(|system| *system != Self::List)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::CMake => "CMake",
            Self::Meson => "Meson",
            Self::Make => "Make",
            Self::List => "Clover Notebook",
        }
    }

    fn is_part(self, file: &Path) -> bool {
        match self {
            Self::CMake => clover_cmake::is_part(file),
            Self::Meson => clover_meson::is_part(file),
            Self::Make => clover_make::is_part(file),
            Self::List => list::is_part(file),
        }
    }
}

/// How a project is built.
#[derive(Clone)]
pub enum Setup {
    CMake(project::Setup),
    Meson(clover_meson::Setup),
    Make(clover_make::Setup),
}

/// What a build brings back, besides what it said.
pub struct Made {
    pub outcome: Outcome<()>,
    pub model: Option<Model>,
}

impl Setup {
    /// Where it writes. Two at the same time would disturb each other.
    pub fn place(&self) -> &Path {
        match self {
            Self::CMake(setup) => &setup.place,
            Self::Meson(setup) => &setup.place,
            Self::Make(setup) => &setup.folder,
        }
    }

    pub fn compiler(&self) -> &Compiler {
        match self {
            Self::CMake(setup) => &setup.compiler,
            Self::Meson(setup) => &setup.compiler,
            Self::Make(setup) => &setup.compiler,
        }
    }

    /// What starts the tests that the project lists.
    pub fn test_starter(&self) -> Option<PathBuf> {
        match self {
            Self::CMake(setup) => Some(setup.tools.ctest()),
            Self::Meson(setup) => Some(setup.tools.meson.clone()),
            _ => None,
        }
    }

    fn read(&self, stop: &AtomicBool) -> io::Result<Outcome<Model>> {
        match self {
            Self::CMake(setup) => setup.read(stop),
            Self::Meson(setup) => setup.read(stop),
            Self::Make(setup) => setup.read(stop),
        }
    }

    /// Builds one program or library, or `ALL`. Call it away from the window.
    pub fn build(
        &self,
        name: &str,
        stop: &AtomicBool,
        on_percent: impl FnMut(u8),
    ) -> io::Result<Made> {
        let mut said = Vec::new();
        let is_read = match self {
            Self::CMake(setup) => setup.is_read(),
            Self::Meson(setup) => setup.is_read(),
            Self::Make(_) => false,
        };
        let mut model = None;
        if !is_read {
            let outcome = match self.read(stop)? {
                Outcome::Done { result, warnings } => {
                    (model, said) = (Some(result), warnings);
                    None
                }
                Outcome::Failed { problems, details } => {
                    Some(Outcome::Failed { problems, details })
                }
                Outcome::Stopped => Some(Outcome::Stopped),
            };
            if let Some(outcome) = outcome {
                return Ok(Made { outcome, model });
            }
        }
        let mut outcome = match self {
            Self::CMake(setup) => {
                let before = match model.take() {
                    Some(model) => model,
                    None => setup.model()?,
                };
                let kind = before.configuration(kind_of(&setup.choice));
                let kind = kind.map(|it| it.name.clone()).unwrap_or_default();
                let target = Some(name).filter(|name| *name != ALL);
                let outcome = setup.build(&kind, target, stop, on_percent)?;
                // A build can make CMake read the project again.
                model = Some(setup.model().unwrap_or(before));
                outcome
            }
            Self::Meson(setup) => {
                let before = match model.take() {
                    Some(model) => model,
                    None => setup.model()?,
                };
                let known = before.configurations.first();
                let target = known.and_then(|known| known.target(name));
                let goal = target.map(|target| target.goal.as_str());
                let outcome = setup.build(goal, stop, on_percent)?;
                model = Some(setup.model().unwrap_or(before));
                outcome
            }
            Self::Make(setup) => {
                let known = model.as_ref().and_then(|it| it.configurations.first());
                let target = known.and_then(|known| known.target(name));
                setup.build(target.map_or("", |target| &target.goal), stop)?
            }
        };
        if let Outcome::Done { warnings, .. } = &mut outcome {
            warnings.splice(0..0, said);
        }
        Ok(Made { outcome, model })
    }
}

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

/// Everything that needs another reading when it changes.
#[derive(Clone, PartialEq)]
pub struct Wanted {
    pub system: System,
    pub folder: PathBuf,
    pub compiler: Compiler,
    pub choice: Choice,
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
}

impl EventEmitter<BuilderEvent> for Builder {}

struct Answer {
    tools: Option<Tools>,
    presets: Vec<Preset>,
    outcome: Option<Outcome<Model>>,
}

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
                && (wanted.system.is_part(path) || known.is_some_and(|files| files.contains(path)))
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
        own::missing(self.tools.as_ref())
    }

    /// What is built now, of a project that knows several ways.
    pub fn configuration(&self) -> Option<&Configuration> {
        let wanted = self.wanted.as_ref()?;
        self.model.as_ref()?.configuration(kind_of(&wanted.choice))
    }

    /// How to build it: as it was chosen, with something more for one run.
    pub fn setup(&self, extra: Extra) -> Option<Setup> {
        let mut wanted = self.wanted.clone()?;
        if let Choice::Kind(kind) = &mut wanted.choice {
            // In optimized code, lines run in another order and variables are gone.
            let is_optimized = !matches!(kind.as_str(), "Debug" | "RelWithDebInfo");
            if extra == Extra::Profiler {
                // Where slow code spends its time says little about the fast one.
                if kind == "Debug" {
                    *kind = "RelWithDebInfo".to_owned();
                }
            } else if extra != Extra::Nothing && is_optimized {
                *kind = "Debug".to_owned();
            }
        }
        match wanted.system {
            System::CMake => {
                let setup = setup(&wanted, self.tools.clone()?, extra);
                Some(Setup::CMake(setup))
            }
            System::Meson => meson_setup(&wanted, extra).map(Setup::Meson),
            System::Make => make_setup(&wanted).map(Setup::Make),
            System::List => None,
        }
    }
}

/// What a build has for one run only.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Extra {
    Nothing,
    /// Code that wasn't changed to be fast.
    Debugger,
    Checks,
    Coverage,
    Profiler,
    Races,
}

/// Of a preset, nobody knows it before CMake has read the project.
pub fn kind_of(choice: &Choice) -> &str {
    match choice {
        Choice::Kind(kind) => kind,
        Choice::Preset(_) => KINDS[0].0,
    }
}

fn make_setup(wanted: &Wanted) -> Option<clover_make::Setup> {
    Some(clover_make::Setup {
        make: MAKE.clone()?,
        folder: wanted.folder.clone(),
        compiler: wanted.compiler.clone(),
    })
}

fn meson_setup(wanted: &Wanted, extra: Extra) -> Option<clover_meson::Setup> {
    let tools = find_meson()?;
    let place = place(wanted, extra, "meson", (&tools.meson, &tools.version));
    let (compile_flags, link_flags) = flags(wanted, extra, &place);
    Some(clover_meson::Setup {
        source: wanted.folder.clone(),
        place,
        tools,
        compiler: wanted.compiler.clone(),
        kind: kind_of(&wanted.choice).to_owned(),
        compile_flags,
        link_flags,
    })
}

fn setup(wanted: &Wanted, tools: Tools, extra: Extra) -> project::Setup {
    let place = place(wanted, extra, "cmake", (&tools.cmake, &tools.version));
    let (compile_flags, link_flags) = flags(wanted, extra, &place);
    project::Setup {
        source: wanted.folder.clone(),
        place,
        tools,
        compiler: wanted.compiler.clone(),
        choice: wanted.choice.clone(),
        compile_flags,
        link_flags,
    }
}

/// For the compiler and for the linker, on top of those of the project.
fn flags(wanted: &Wanted, extra: Extra, place: &Path) -> (Vec<String>, Vec<String>) {
    let (mut compile_flags, mut link_flags) = (Vec::new(), Vec::new());
    match extra {
        Extra::Checks | Extra::Races => {
            let races = extra == Extra::Races;
            (compile_flags, link_flags) = Options::flags_of_checks(&wanted.compiler, races);
        }
        Extra::Coverage => {
            (compile_flags, link_flags) = Options::flags_of_coverage(&wanted.compiler);
        }
        Extra::Profiler => {
            let object = Profiler::object_in(place);
            (compile_flags, link_flags) = Options::flags_of_profiler(&object);
        }
        Extra::Nothing | Extra::Debugger => {}
    }
    if wanted.compiler.family == Family::Clang && kind_of(&wanted.choice) == "Debug" {
        // As in our own builds, for a std::string in the debugger.
        compile_flags.push("-fstandalone-debug".to_owned());
    }
    (compile_flags, link_flags)
}

/// The folder for everything that is made, another for each way to build.
fn place(wanted: &Wanted, extra: Extra, prefix: &str, tool: (&PathBuf, &String)) -> PathBuf {
    let compiler = &wanted.compiler;
    let mut hasher = DefaultHasher::new();
    // The debugger takes the usual build of its kind.
    let extra = extra.max(Extra::Debugger);
    (&wanted.folder, &wanted.choice, extra).hash(&mut hasher);
    (&compiler.c, &compiler.version, tool.0, tool.1).hash(&mut hasher);
    // Short, because Windows has trouble with long paths and CMake makes them longer.
    let name = format!("{prefix}-{:016x}", hasher.finish());
    places::cache().join("build").join(name)
}

/// Where the downloaded tools are.
pub fn shelf() -> PathBuf {
    places::downloads().join(places::TOOLS)
}

/// The folders of the tools that came with the app, then of those it downloaded.
fn own_folders() -> Vec<PathBuf> {
    let mut folders = own::folders(&places::build_tools());
    folders.extend(own::folders(&shelf()));
    folders
}

pub fn find_tools() -> Option<Tools> {
    tools::find(&own_folders())
}

/// Where nothing can be downloaded, CMake may still know a way.
fn is_enough(tools: &Tools) -> bool {
    own::missing(Some(tools)).is_empty()
}

/// What the project built when it was read the last time, maybe days ago. With it,
/// everything works while the tool looks for changes.
fn known(wanted: &Wanted) -> Option<(Option<Tools>, Model)> {
    match wanted.system {
        System::CMake => {
            let tools = find_tools().filter(is_enough)?;
            let model = setup(wanted, tools.clone(), Extra::Nothing).model().ok()?;
            Some((Some(tools), model))
        }
        System::Meson => Some((None, meson_setup(wanted, Extra::Nothing)?.model().ok()?)),
        // The first leaves nothing behind that could tell, and the second is quick.
        System::Make | System::List => None,
    }
}

fn ask(wanted: &Wanted, turns: &Turns, stop: &AtomicBool) -> io::Result<Answer> {
    let other = match wanted.system {
        System::CMake => None,
        System::Meson => meson_setup(wanted, Extra::Nothing).map(Setup::Meson),
        System::Make => make_setup(wanted).map(Setup::Make),
        System::List => {
            return Ok(Answer {
                tools: None,
                presets: Vec::new(),
                outcome: Some(list::read(&wanted.folder)?),
            });
        }
    };
    if let Some(setup) = other {
        return Ok(Answer {
            tools: None,
            presets: Vec::new(),
            outcome: Some(turns.take(setup.place(), || setup.read(stop))?),
        });
    }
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
    let setup = setup(wanted, tools, Extra::Nothing);
    answer.outcome = Some(turns.take(&setup.place, || setup.read(stop))?);
    Ok(answer)
}

fn first_line(words: &str) -> String {
    let line = words.lines().next().unwrap_or_default();
    line.trim_start_matches("CMake Error: ").to_owned()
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
