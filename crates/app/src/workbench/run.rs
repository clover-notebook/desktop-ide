//! Building and starting programs.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use clover_build::libraries::{Including, Others, headers_of_project, libraries_of};
use clover_build::output_folder;
use clover_cells::alone;
use clover_cells::file::is_notebook;
use clover_cells::plan::Which;
use clover_cmake::listed::Listed;
use clover_coverage::Recorder;
use clover_live::Board;
use clover_profile::{Profiler, What};
use clover_project::Program;
use clover_run::blocked::StartError;
use clover_run::ending::took;
use clover_run::terminal::Command;
use clover_toolchain::build::{Outcome, Request, Turns, build};
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::language;
use clover_toolchain::options::Options;
use clover_toolchain::part;
use clover_toolchain::reports::Reporter;
use clover_words::{msg, plural, t};
use clover_workspace::{files, save};
use gpui_kit::{prelude::*, *};

use super::checks::Checking;
use super::coverage::Recording;
use super::live;
use super::parcel::{self, NO_NOTEBOOK, Notices, make_shareable};
use super::profiler::Measuring;
use super::{Panel, Tab, Workbench};
use crate::ask::{Answer, ask, failed, tell};
use crate::notebook::cell_of;
use crate::places;
use crate::preferences::settings;
use crate::terminal_view::{Purpose, TerminalEvent, TerminalView};

/// The way out when a program is blocked.
const SAFE_BOX: &str = msg(
    "\n\nIt can still run in the safe box, inside Clover Notebook. There it has the \
                        terminal and the files of its folder, but it can't open windows, use the \
                        network or start threads. To run everything there, choose the safe box as \
                        the compiler in Settings.",
);

/// What the status bar says about building.
#[derive(Clone, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Building,
    /// The words, and whether it went well.
    Done(String, bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Run,
    RunChecked,
    /// To find threads that get in each other's way.
    RunRaces,
    /// To see which lines it reaches.
    RunCovered,
    /// To see where it spends its time.
    RunProfiled,
    /// To see who asks for memory.
    RunMemory,
    /// To change its numbers while it runs.
    RunLive,
    /// Where no protection of the computer can block it.
    RunBoxed,
    /// Step by step.
    Debug,
    /// Again and again, to know how long it takes.
    Time,
    /// Its tests, without a terminal.
    Test,
    Build,
    /// Fast and small, to give it to others.
    Share,
}

impl Goal {
    /// What someone wants to know, if the program is measured.
    pub(super) fn measures(self) -> Option<What> {
        match self {
            Self::RunProfiled => Some(What::Time),
            Self::RunMemory => Some(What::Memory),
            _ => None,
        }
    }
}

pub(super) const NO_MAIN: &str = msg("Open the C or C++ file that has main, then run it.");

/// What to run: a file, or a program that the project describes.
#[derive(Clone, PartialEq)]
pub struct Target {
    pub main: PathBuf,
    /// Several programs can start in the same file, with other arguments.
    pub program: Option<String>,
    /// The name that CMake or Make has for it, if one of them builds it.
    pub built_as: Option<String>,
}

impl Target {
    /// It has no file of its own, so the one that describes it stands for it.
    pub fn of_tool(folder: &Path, name: &str) -> Self {
        Self {
            main: folder.join(clover_cmake::FILE_NAME),
            program: None,
            built_as: Some(name.to_owned()),
        }
    }
}

impl From<PathBuf> for Target {
    fn from(main: PathBuf) -> Self {
        Self {
            main,
            program: None,
            built_as: None,
        }
    }
}

#[derive(Default)]
pub struct Runner {
    /// `None` while they are looked for.
    pub compilers: Option<Vec<Compiler>>,
    /// The places from the settings that were looked at last.
    own_compilers: Vec<String>,
    pub state: State,
    /// How far a build is, if anyone knows.
    pub progress: Option<String>,
    pub problems: Vec<Diagnostic>,
    /// A file with problems was changed after they were found.
    pub outdated: bool,
    pub details: String,
    pub(super) turns: Turns,
    pub(super) building: Option<(Arc<AtomicBool>, Task<()>)>,
    /// The task that runs as a part of it.
    pub(super) task: Option<WeakEntity<TerminalView>>,
    /// The program of the last run, for "Run" in a header or another file.
    pub(super) last: Option<Target>,
    /// What to do once CMake has read the project.
    pub(super) waiting_for_tool: Option<(Target, Goal)>,
}

impl Runner {
    pub fn new() -> Self {
        Self {
            turns: clover_build::turns(),
            ..Self::default()
        }
    }

    pub fn stop(&mut self) {
        if let Some((stop, _)) = &self.building {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// What ran last, if its file is still there.
    pub fn last_target(&self) -> Option<Target> {
        let last = self.last.clone();
        last.filter(|target| target.main.is_file())
    }

    pub fn is_building(&self) -> bool {
        self.building.is_some()
    }

    pub fn mark_outdated(&mut self, changed: &Path) {
        let is_about = |problem: &Diagnostic| {
            problem.file == changed || problem.file.parent() == Some(changed)
        };
        self.outdated |= self.problems.iter().any(is_about);
    }
}

/// The tests that CMake or Meson wrote down for one build, and what starts them.
pub(super) struct ListedTests {
    /// CTest or Meson.
    pub starter: PathBuf,
    /// Where they were built.
    pub place: PathBuf,
    pub configuration: String,
    pub tests: Vec<Listed>,
}

/// Everything about a program that is decided before it is built.
pub(super) struct Plan {
    pub target: Target,
    pub title: String,
    pub folder: PathBuf,
    pub arguments: Vec<String>,
    /// Where it runs.
    pub place: PathBuf,
    pub environment: BTreeMap<String, String>,
    pub input: Option<PathBuf>,
    /// How much it is optimized, in the words of its compiler or of its project.
    pub level: String,
    pub compiler: Compiler,
    /// Folders with libraries of the project, for `PATH` on Windows.
    pub search: Vec<PathBuf>,
    /// The program counts its lines.
    pub recorder: Option<Recorder>,
    /// The program is measured.
    pub profiler: Option<Profiler>,
    /// The program writes down its mistakes.
    pub reporter: Option<Reporter>,
    /// The program can show charts, pictures and sound.
    pub draws: bool,
    /// The numbers that can change while it runs.
    pub numbers: live::Numbers,
    /// For a program that goes to others.
    pub notices: Notices,
    /// Where a tool of the project built it.
    pub tool_place: Option<PathBuf>,
    /// What the project lists, of this build.
    pub listed: Option<ListedTests>,
    /// When all files were saved for this build.
    pub saved: SystemTime,
}

impl Plan {
    /// `program` has what the project says about how to start it.
    pub fn new(
        target: Target,
        title: String,
        folder: &Path,
        program: Option<&Program>,
        compiler: Compiler,
    ) -> Result<Self, String> {
        let mut plan = Self {
            target,
            title,
            place: folder.to_owned(),
            folder: folder.to_owned(),
            arguments: Vec::new(),
            environment: BTreeMap::new(),
            input: None,
            level: String::new(),
            compiler,
            search: Vec::new(),
            recorder: None,
            profiler: None,
            reporter: None,
            draws: false,
            numbers: live::Numbers::default(),
            notices: Notices::default(),
            tool_place: None,
            listed: None,
            saved: SystemTime::now(),
        };
        if let Some(program) = program {
            let launch = program.launch(folder)?;
            plan.arguments = launch.arguments;
            plan.place = launch.folder;
            plan.environment = launch.environment;
            plan.input = launch.input;
        }
        Ok(plan)
    }

    /// Makes the program ready to count its lines, if it was built for that. Adds the
    /// variables that it needs.
    pub fn record(&mut self, program: &Path, root: &Path) -> Result<Option<Recording>, String> {
        let Some(recorder) = self.recorder.clone() else {
            return Ok(None);
        };
        let (recording, variables) =
            Recording::start(recorder, program, &self.title, root, self.saved)?;
        self.environment.extend(variables);
        Ok(Some(recording))
    }

    /// The same for a program that is measured.
    pub fn measure(&mut self, root: &Path) -> Result<Option<Measuring>, String> {
        let Some(profiler) = self.profiler.clone() else {
            return Ok(None);
        };
        let (measuring, variables) = Measuring::start(profiler, &self.title, root, self.saved)?;
        self.environment.extend(variables);
        Ok(Some(measuring))
    }

    /// The same for a program with checks.
    pub fn check(
        &mut self,
        root: &Path,
        files: Arc<Vec<PathBuf>>,
    ) -> Result<Option<Checking>, String> {
        let Some(reporter) = self.reporter.clone() else {
            return Ok(None);
        };
        let variables = reporter
            .start(|name| self.environment.get(name).cloned())
            .map_err(|error| {
                t!(
                    "The last reports of the checks can't be removed: {error}",
                    error
                )
            })?;
        self.environment.extend(variables);
        Ok(Some(Checking::new(reporter, root, files)))
    }

    /// Gives the program a place for what it draws, if it was built for that. Without
    /// one it only draws nothing.
    pub fn draw(&mut self) {
        if self.draws
            && let Ok(path) = alone::prepare()
        {
            let path = path.to_string_lossy().into_owned();
            self.environment.insert(alone::VARIABLE.to_owned(), path);
        }
    }

    /// Folders that a program needs in `PATH` to find its libraries.
    pub fn library_folders(&self) -> Vec<PathBuf> {
        let mut folders = self.compiler.library_folders();
        folders.extend(self.search.iter().cloned());
        folders
    }

    /// The file that was asked for.
    pub fn main(&self) -> &Path {
        &self.target.main
    }
}

/// Adds what a build needs to be measured.
pub(super) fn profiler_for(
    main: &Path,
    options: &mut Options,
    compiler: &Compiler,
    what: What,
) -> Result<Profiler, String> {
    let object = match what {
        What::Time => &mut options.profiler,
        What::Memory => &mut options.memory,
    };
    // Its place depends only on there being one.
    *object = Some(PathBuf::new());
    let output = output_folder(main, options, compiler.boxed);
    let profiler = Profiler::new(compiler, &output, what)?;
    let object = match what {
        What::Time => &mut options.profiler,
        What::Memory => &mut options.memory,
    };
    *object = Some(profiler.object.clone());
    Ok(profiler)
}

/// Adds what a drawing of the memory needs. Debugging works without it too.
pub(super) fn note_memory(main: &Path, options: &mut Options, compiler: &Compiler) {
    let output = output_folder(main, options, compiler.boxed);
    options.heap = clover_debug::heap::object(compiler, &output).ok();
}

/// What lets programs of this compiler draw in the app. Without it, the headers save a
/// web page, as everywhere else.
fn drawings_for(compiler: &Compiler) -> Option<PathBuf> {
    // Programs in the safe box only reach the folder of the project.
    if compiler.boxed {
        return None;
    }
    let folder = parts_for(compiler, "drawings");
    part::object(compiler, &folder, "drawings", alone::SOURCE, &[]).ok()
}

/// The place of a small part that this compiler makes for many programs.
pub(super) fn parts_for(compiler: &Compiler, name: &str) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    (&compiler.c, &compiler.version, &compiler.target).hash(&mut hasher);
    let name = format!("{name}-{:016x}", hasher.finish());
    places::cache().join("parts").join(name)
}

impl Workbench {
    pub(super) fn find_compilers(&mut self, cx: &mut Context<Self>) {
        let own = settings(cx).build.own_compilers.clone();
        self.runner.own_compilers.clone_from(&own);
        let places_of_own = own.clone();
        let work = cx
            .background_executor()
            .spawn(async move { clover_build::compilers(&places_of_own) });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                // Another search already started.
                if this.runner.own_compilers == own {
                    this.use_compilers(found, cx);
                }
            });
        })
        .detach();
    }

    fn use_compilers(&mut self, found: Vec<Compiler>, cx: &mut Context<Self>) {
        self.settings_view.update(cx, |view, cx| {
            view.set_compilers(found.clone(), cx);
        });
        self.runner.compilers = Some(found);
        self.set_up_code(cx);
        // Also when there is only the safe box.
        self.assembly_changed(cx);
        cx.notify();
    }

    /// Looks again after someone added or removed a place.
    pub(super) fn follow_own_compilers(&mut self, cx: &mut Context<Self>) {
        if self.runner.own_compilers != settings(cx).build.own_compilers {
            self.find_compilers(cx);
        }
    }

    pub(super) fn compiler(&self, cx: &App) -> Option<&Compiler> {
        let compilers = self.runner.compilers.as_ref()?;
        let chosen = Path::new(&settings(cx).build.compiler);
        clover_build::chosen(compilers, chosen)
    }

    pub(super) fn safe_box(&self) -> Option<&Compiler> {
        let mut all = self.runner.compilers.iter().flatten();
        all.find(|compiler| compiler.boxed)
    }

    /// The folder that the paths of a program start from, with its project file.
    pub(super) fn project_folder(&self, main: &Path) -> PathBuf {
        let inside = self
            .folder
            .clone()
            .filter(|folder| main.starts_with(folder));
        inside
            .or_else(|| main.parent().map(Path::to_owned))
            .unwrap_or_default()
    }

    /// What "Run" means now, if nobody chose a program.
    pub(super) fn open_program(&self, cx: &App) -> Option<Target> {
        let active = self
            .active_document()
            .or_else(|| self.document_of_blocks(cx))
            .or_else(|| {
                // The map is about a file, so Run still means that one.
                let is_map = matches!(self.active_tab(), Some(Tab::CodeMap(_)));
                self.last_document.as_ref()?.upgrade().filter(|_| is_map)
            })
            .map(|document| document.read(cx).path.clone());
        let source = active.filter(|path| language::of_source(path).is_some() || is_notebook(path));
        source
            .map(Target::from)
            .or_else(|| self.runner.last_target())
    }

    pub(super) fn plan(&self, target: Target, compiler: Compiler) -> Result<Plan, String> {
        let folder = self.project_folder(&target.main);
        let project = clover_project::load(&folder)?;
        let program = match &target.program {
            Some(name) => project.program(name),
            None => project.program_of(&folder, &target.main),
        };
        let title = match program {
            Some(program) => program.name.clone(),
            None => {
                let name = target.main.file_name().unwrap_or_default();
                name.to_string_lossy().into_owned()
            }
        };
        Plan::new(target, title, &folder, program, compiler)
    }

    pub(super) fn run(&mut self, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_debugged_test();
        let target = match self.chosen_program(cx) {
            Ok(chosen) => chosen.or_else(|| self.open_program(cx)),
            Err(problem) => return failed(problem, window, cx),
        };
        let Some(target) = target else {
            if self.run_some_target(goal, window, cx) {
                return;
            }
            return tell(t(NO_MAIN), window, cx);
        };
        self.run_target(target, goal, window, cx);
    }

    pub(super) fn run_target(
        &mut self,
        target: Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_and_build(target, goal, false, window, cx);
    }

    /// The same for one whose tasks ran already.
    pub(super) fn run_prepared(
        &mut self,
        target: Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_and_build(target, goal, true, window, cx);
    }

    fn save_and_build(
        &mut self,
        target: Target,
        goal: Goal,
        is_prepared: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.runner.is_building() {
            return;
        }
        if is_notebook(&target.main) {
            match goal {
                Goal::Share => return tell(t(NO_NOTEBOOK), window, cx),
                Goal::Time | Goal::RunLive => return tell(t(NO_MAIN), window, cx),
                _ => {}
            }
            if let Some(document) = self.open_file(&target.main, window, cx)
                && document.read(cx).notebook().is_some()
            {
                self.run_cells(&document, Which::All, goal, window, cx);
            }
            return;
        }
        let untitled = self.documents().into_iter().find(|document| {
            let document = document.read(cx);
            document.untitled && document.path == target.main
        });
        // Code that was written here is the user's own. Building asks too: a
        // project can choose options that make the compiler run its code.
        if untitled.is_none() && !self.session.is_trusted(&target.main) {
            let folder = self.project_folder(&target.main);
            let again = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.save_and_build(target.clone(), goal, is_prepared, window, cx);
            };
            return self.ask_trust(folder, goal, again, window, cx);
        }
        if let Some(document) = untitled {
            // It has no place yet, but the compiler needs a file.
            let source = document.read(cx).source(cx);
            let folder = target.main.parent().map_or(Ok(()), fs::create_dir_all);
            let written = folder.and_then(|()| save::write(&target.main, source.as_bytes()));
            if let Err(error) = written {
                return failed(t!("The program can't be built: {error}", error), window, cx);
            }
        }
        let saved = self.save_all(cx);
        cx.spawn_in(window, async move |this, cx| {
            // What failed already said why.
            if saved.await && (is_prepared || Self::prepare_build(&this, &target, goal, cx).await) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.start_build(target, goal, window, cx)
                });
            }
            if goal == Goal::Test {
                let _ = this.update(cx, |this, cx| this.give_up_unbuilt_tests(cx));
            }
        })
        .detach();
    }

    pub(super) fn ask_trust(
        &mut self,
        folder: PathBuf,
        goal: Goal,
        again: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = folder
            .file_name()
            .unwrap_or(folder.as_os_str())
            .to_string_lossy()
            .into_owned();
        let this = cx.entity();
        ask(
            t!("Do you trust the code in {name}?", name),
            t(
                "A program can do everything that you can on this computer, such as reading and deleting files. Only run code that you wrote or trust. This is asked once for each folder.",
            ),
            vec![
                Answer::close(t("Cancel")),
                Answer::new(
                    if matches!(goal, Goal::Build | Goal::Share) {
                        t("Trust and build")
                    } else {
                        t("Trust and run")
                    },
                    move |window, cx| {
                        this.update(cx, |this, cx| {
                            this.session.trust(&folder);
                            this.set_up_code(cx);
                            this.save_session(cx);
                            again(this, window, cx);
                        });
                    },
                )
                .main(),
            ],
            window,
            cx,
        );
    }

    fn start_build(
        &mut self,
        target: Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.build_with_tool(&target, goal, window, cx) else {
            return;
        };
        let compiler = if goal == Goal::RunBoxed {
            self.safe_box()
        } else {
            self.compiler(cx)
        };
        let Some(compiler) = compiler.cloned() else {
            return self.explain_missing_compiler(goal, window, cx);
        };
        if goal == Goal::Debug
            && let Some(why) = compiler.problem_with_debugging()
        {
            return failed(why, window, cx);
        }
        if goal == Goal::Share && compiler.boxed {
            return failed(t(parcel::NOT_BOXED), window, cx);
        }
        if goal == Goal::Share && compiler.wsl.is_some() {
            return failed(t(parcel::NOT_IN_WSL), window, cx);
        }
        let mut plan = match self.plan(target, compiler.clone()) {
            Ok(plan) => plan,
            Err(problem) => return failed(problem, window, cx),
        };
        let project = match clover_project::load(&plan.folder) {
            Ok(project) => project,
            Err(problem) => return failed(problem, window, cx),
        };
        let mut options = project.options(&plan.folder, &settings(cx).build.options);
        self.add_known_options(&plan.target.main, &mut options, cx);
        options.checks |= goal == Goal::RunChecked;
        if goal == Goal::RunRaces {
            if let Some(why) = Options::problem_with_races(&compiler) {
                return failed(why, window, cx);
            }
            (options.checks, options.races) = (false, true);
        }
        options.debugged = goal == Goal::Debug;
        if options.debugged {
            note_memory(&plan.target.main, &mut options, &compiler);
        }
        options.coverage = self.counts_lines(goal);
        options.shared = goal == Goal::Share;
        if goal == Goal::Time {
            self.speed.set_level(&mut options);
        }
        if goal == Goal::RunLive
            && let Err(why) = live::prepare(&mut options, &compiler)
        {
            return failed(why, window, cx);
        }
        plan.level = format!("-O{}", options.optimization.id());
        if let Some(what) = goal.measures() {
            match profiler_for(&plan.target.main, &mut options, &compiler, what) {
                Ok(profiler) => plan.profiler = Some(profiler),
                Err(why) => return failed(why, window, cx),
            }
        }
        options.drawings = drawings_for(&compiler);
        plan.draws = options.drawings.is_some();
        if matches!(goal, Goal::Test | Goal::Time) {
            // Tests have no place for it, and need no words about that.
            let name = alone::VARIABLE.to_owned();
            plan.environment.entry(name).or_default();
        }
        for (name, value) in options.environment(&compiler) {
            plan.environment
                .entry(name.to_owned())
                .or_insert(value.to_owned());
        }
        let known = self.folder.as_ref() == Some(&plan.folder);
        let is_untitled = plan.target.main.starts_with(places::data());
        let listed = self.files.clone();
        if goal != Goal::Test {
            self.runner.last = Some(plan.target.clone());
            self.last_cells = None;
        }
        self.runner.state = State::Building;
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, turns) = (stop.clone(), self.runner.turns.clone());
        let output = output_folder(&plan.target.main, &options, compiler.boxed);
        if options.coverage {
            match Recorder::new(&compiler, &output) {
                Ok(recorder) => plan.recorder = Some(recorder),
                Err(why) => {
                    self.runner.state = State::Idle;
                    return failed(why, window, cx);
                }
            }
        }
        plan.reporter = options
            .has_reports(&compiler)
            .then(|| Reporter::new(&compiler, &output));
        let started = std::time::Instant::now();
        let (built_main, folder) = (plan.target.main.clone(), plan.folder.clone());
        let source = fs::read_to_string(&plan.target.main).unwrap_or_default();
        let others = match (is_untitled, known) {
            (true, _) => Others::Nothing,
            (_, true) => Others::Known(self.files.clone()),
            _ => Others::In(folder.clone()),
        };
        let libraries = match libraries_of(&project) {
            Ok(ids) => self.libraries.update(cx, |libraries, cx| {
                let program = Including {
                    main: source,
                    folders: headers_of_project(&options, &plan.folder),
                    others,
                };
                libraries.prepare(ids, Some(program), &compiler, stop.clone(), cx)
            }),
            Err(problem) => {
                self.runner.state = State::Idle;
                return failed(problem, window, cx);
            }
        };
        let sharing = (goal == Goal::Share).then(|| {
            (
                self.libraries.read(cx).shelf().clone(),
                plan.notices.clone(),
            )
        });
        let numbers = options.live.is_some().then(|| plan.numbers.clone());
        let work = cx.background_executor().spawn(async move {
            let ready = match libraries.await {
                Ok(ready) => ready,
                Err(outcome) => return Ok(outcome),
            };
            if let Some((shelf, notices)) = sharing {
                let main = fs::read_to_string(&built_main).unwrap_or_default();
                *notices.lock().expect("no thread fails") =
                    make_shareable(&mut options, &ready, &main, &folder, &shelf);
            }
            options.ready.splice(0..0, ready);
            // New files belong to nothing else. Other files outside the open
            // folder can use what is beside them.
            let files = if is_untitled {
                vec![built_main.clone()]
            } else if known {
                // A file that was just made may not be in the list yet.
                let mut files = listed.to_vec();
                if !files.contains(&built_main) {
                    files.push(built_main.clone());
                }
                files
            } else {
                let beside = files::list(&folder)?.into_iter();
                beside
                    .filter(|entry| !entry.is_folder)
                    .map(|entry| entry.path)
                    .collect()
            };
            let make = |options: &Options| {
                build(&Request {
                    compiler: &compiler,
                    options,
                    main: &built_main,
                    files: &files,
                    folder: &folder,
                    output: &output,
                    stop: &stopped,
                })
            };
            turns.take(&output, || match &numbers {
                Some(numbers) => {
                    live::build_live(numbers, &mut options, &files, &folder, &output, make)
                }
                None => make(&options),
            })
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let outcome = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.runner.building = None;
                this.built(outcome, plan, goal, took(started.elapsed()), window, cx);
                cx.notify();
            });
        });
        self.runner.building = Some((stop, task));
        cx.notify();
    }

    pub(super) fn built(
        &mut self,
        outcome: std::io::Result<Outcome>,
        plan: Plan,
        goal: Goal,
        time: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (problems, details, state) = match &outcome {
            Ok(Outcome::Built {
                warnings, sources, ..
            }) => {
                let time: &dyn std::fmt::Display = &time;
                let words = match (sources.len(), plan.compiler.boxed) {
                    // CMake doesn't say how many.
                    (0 | 1, false) => t!("Built in {time}", time),
                    (0 | 1, true) => t!("Built for the safe box in {time}", time),
                    (count, false) => plural(
                        count,
                        "Built from {count} file in {time}",
                        "Built from {count} files in {time}",
                        &[("time", time)],
                    ),
                    (count, true) => plural(
                        count,
                        "Built from {count} file for the safe box in {time}",
                        "Built from {count} files for the safe box in {time}",
                        &[("time", time)],
                    ),
                };
                let state = State::Done(words, true);
                (warnings.clone(), String::new(), state)
            }
            Ok(Outcome::Failed { problems, details }) => {
                let state = State::Done(t("The build failed").into(), false);
                (problems.clone(), details.clone(), state)
            }
            Ok(Outcome::NoMain { .. }) | Ok(Outcome::Stopped) => {
                (Vec::new(), String::new(), State::Idle)
            }
            Err(_) => (
                Vec::new(),
                String::new(),
                State::Done(t("The build failed").into(), false),
            ),
        };
        self.runner.state = state;
        self.runner.details = details;
        let problems = match goal {
            Goal::Test => self.all_test_problems(&problems),
            _ => problems,
        };
        self.show_problems(problems, cx);
        match outcome {
            Ok(Outcome::Built { program, .. }) => {
                self.finish_build(program, plan, goal, window, cx);
            }
            Ok(Outcome::Failed { problems, .. }) if goal == Goal::Test => {
                let words = t("These tests can't be built.");
                self.tests_not_built(&plan.target, problems, words, window, cx);
            }
            Ok(Outcome::Failed { problems, .. }) => {
                self.show_panel(Panel::Problems, cx);
                if !self.misses_tool(&plan.target, goal, window, cx) {
                    self.offer_library(&problems, plan.target, goal, window, cx);
                }
            }
            Ok(Outcome::Stopped) if goal == Goal::Test => self.stop_tests(cx),
            Ok(Outcome::Stopped) => {}
            Ok(Outcome::NoMain { .. }) if goal == Goal::Test => {
                let words = t(
                    "Nothing here starts these tests: no file that belongs to them has main, and no library of the project brings one.",
                );
                self.tests_not_built(&plan.target, Vec::new(), words, window, cx);
            }
            Ok(Outcome::NoMain { programs }) => {
                self.choose_program(&plan, programs, goal, window, cx)
            }
            Err(error) => {
                if goal == Goal::Test {
                    self.stop_tests(cx);
                }
                failed(t!("The compiler can't start: {error}", error), window, cx);
            }
        }
        // They wait for every build.
        self.next_tests(window, cx);
    }

    /// Does what the program was built for.
    pub(super) fn use_program(
        &mut self,
        program: PathBuf,
        mut plan: Plan,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match goal {
            Goal::Build => {}
            Goal::Share => self.pack_program(program, plan, window, cx),
            Goal::Debug => {
                self.take_debugged_test(&mut plan);
                self.start_debugging(program, plan, window, cx);
            }
            Goal::Time => self.measure_speed(program, plan, window, cx),
            Goal::Test => self.tests_built(program, plan, window, cx),
            _ => self.start_program(program, plan, window, cx),
        }
    }

    /// Puts what the compiler said into the open files.
    pub(super) fn show_problems(&mut self, problems: Vec<Diagnostic>, cx: &mut Context<Self>) {
        self.runner.problems = problems;
        self.runner.outdated = false;
        for document in self.documents() {
            let path = document.read(cx).path.clone();
            self.mark_problems(&path, cx);
        }
        cx.notify();
    }

    fn choose_program(
        &mut self,
        plan: &Plan,
        programs: Vec<PathBuf>,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.short_path(&plan.target.main);
        let this = cx.entity();
        let mut answers = vec![Answer::close(t("Cancel"))];
        let most = 3;
        answers.extend(programs.iter().take(most).map(|program| {
            let (this, program) = (this.clone(), program.clone());
            let name = t!("Run {place}", place = self.short_path(&program));
            Answer::new(name, move |window, cx| {
                this.update(cx, |this, cx| {
                    this.run_target(program.clone().into(), goal, window, cx)
                });
            })
        }));
        let detail = match programs.len() {
            0 => t("Programs start in a function called main, and no file of this folder that uses this one has it.").to_owned(),
            count if count > most => t!("Programs start in a function called main. {count} programs use this file. Open the one you want and run it.", count),
            _ => t("Programs start in a function called main. These programs use this file.").to_owned(),
        };
        if programs.is_empty() {
            answers = vec![Answer::close("OK").main()];
        } else if let Some(last) = answers.pop() {
            answers.push(last.main());
        }
        ask(t!("{name} has no main", name), detail, answers, window, cx);
    }

    pub(super) fn explain_missing_compiler(
        &mut self,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.runner.compilers.is_none() {
            return tell(
                t("Still looking for the compiler. Try again in a moment."),
                window,
                cx,
            );
        }
        if goal == Goal::RunBoxed {
            let detail = if cfg!(windows) {
                t("It should be beside the app. Install Clover Notebook again.")
            } else {
                t(
                    "It only comes with the app for Windows, which often blocks programs that were just built. Use Run instead.",
                )
            };
            return ask(
                t("The safe box isn't here"),
                detail,
                vec![Answer::close("OK").main()],
                window,
                cx,
            );
        }
        let this = cx.entity();
        let detail = if cfg!(not(target_os = "linux")) {
            t("The compiler that belongs to the app is missing. Install Clover Notebook again.")
        } else {
            t(
                "Install clang or gcc with the package manager of your system, for example with “sudo apt install clang”, then try again.",
            )
        };
        ask(
            t("No compiler found"),
            detail,
            vec![
                Answer::close(t("Close")),
                Answer::new(t("Look again"), move |_, cx| {
                    this.update(cx, |this, cx| this.find_compilers(cx));
                })
                .main(),
            ],
            window,
            cx,
        );
    }

    fn start_program(
        &mut self,
        program: PathBuf,
        mut plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = self
            .folder
            .clone()
            .filter(|root| plan.folder.starts_with(root));
        let root = root.unwrap_or(plan.folder.clone());
        let recording = match plan.record(&program, &root) {
            Ok(recording) => recording,
            Err(problem) => return failed(problem, window, cx),
        };
        let measuring = match plan.measure(&root) {
            Ok(measuring) => measuring,
            Err(problem) => return failed(problem, window, cx),
        };
        let checking = match plan.check(&root, self.files.clone()) {
            Ok(checking) => checking,
            Err(problem) => return failed(problem, window, cx),
        };
        let numbers = plan.numbers.lock().expect("no thread fails").take();
        let numbers = match numbers {
            Some(build) => match Board::new(&places::cache().join("live"), &build.values) {
                Ok(board) => {
                    let place = board.path().to_string_lossy().into_owned();
                    let name = clover_live::VARIABLE.to_owned();
                    plan.environment.insert(name, place);
                    Some((build, board))
                }
                Err(error) => {
                    return failed(t!("The program can't start: {error}", error), window, cx);
                }
            },
            None => None,
        };
        plan.draw();
        let search = plan.library_folders();
        let title = plan.title;
        let (program, mut arguments) = plan.compiler.launch(&program, &plan.environment);
        arguments.extend(plan.arguments.into_iter().map(Into::into));
        let command = Command {
            program,
            arguments,
            folder: plan.place,
            environment: plan
                .environment
                .into_iter()
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
            search,
            input: plan.input,
        };
        let started = self.start_named_terminal(title, Purpose::Program, &command, cx);
        if let Err(error) = started {
            let (target, is_boxed) = (plan.target, plan.compiler.boxed);
            return self.explain_start(error, target, is_boxed, window, cx);
        }
        if let Some((build, board)) = numbers {
            self.go_live(self.terminals[self.terminal].entity_id(), build, board, cx);
        }
        if let Some(recording) = recording {
            self.record(self.terminals[self.terminal].entity_id(), recording);
        }
        if let Some(measuring) = measuring {
            self.measure(self.terminals[self.terminal].entity_id(), measuring);
        }
        if let Some(checking) = checking {
            self.check(self.terminals[self.terminal].entity_id(), checking);
        }
        if std::mem::take(&mut self.rerun.is_starting) {
            // Whoever saves goes on writing.
            if !self.is_apart() {
                self.show_panel(Panel::Terminal, cx);
            }
        } else {
            self.reveal_terminal(window, cx);
        }
    }

    /// Why a program can't start, and what can be done about it.
    pub(super) fn explain_start(
        &mut self,
        error: StartError,
        target: Target,
        is_boxed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = error
            .blocked
            .map_or(t("The program can't start"), |reason| reason.title());
        let mut detail = match error.blocked {
            Some(reason) => reason.explanation().to_owned(),
            None => error.message,
        };
        let mut answers = vec![Answer::close(t("Close")).main()];
        // CMake can't build for the box.
        let can_help = error.blocked.is_some() && !is_boxed && target.built_as.is_none();
        if can_help && self.safe_box().is_some() {
            detail.push_str(t(SAFE_BOX));
            let this = cx.entity();
            let run = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.run_target(target.clone(), Goal::RunBoxed, window, cx)
                });
            };
            answers = vec![
                Answer::close(t("Close")),
                Answer::new(t("Run in the safe box"), run).main(),
            ];
        }
        ask(title, detail, answers, window, cx);
    }

    /// Starts a program or a task in its own tab. One that runs again takes the place of
    /// its last run.
    pub(super) fn start_named_terminal(
        &mut self,
        title: String,
        purpose: Purpose,
        command: &Command,
        cx: &mut Context<Self>,
    ) -> Result<(), StartError> {
        let known = self.terminals.iter().position(|terminal| {
            let terminal = terminal.read(cx);
            terminal.purpose == purpose && terminal.title == title
        });
        self.terminal = known.unwrap_or_else(|| {
            self.add_terminal(title, purpose, cx);
            self.terminals.len() - 1
        });
        let terminal = self.terminals[self.terminal].clone();
        let clear = settings(cx).terminal.clear;
        terminal.update(cx, |terminal, cx| {
            if clear {
                terminal.clear(cx);
            }
            terminal.start(command, cx)
        })
    }

    /// Its window can be another one, while files are always in the main one.
    fn open_from_terminal(
        &mut self,
        path: PathBuf,
        line: Option<u32>,
        column: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let (main, this) = (self.window, cx.weak_entity());
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                window.activate_window();
                let _ = this.update(cx, |this, cx| {
                    let (line, column) = (line.unwrap_or(1), column.unwrap_or(1));
                    this.go_to_place(&path, line, column, window, cx);
                });
            });
        });
    }

    /// Whether the keyboard is in a terminal, whose output Find is about then.
    pub(super) fn find_in_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let terminal = self.terminals.get(self.terminal).cloned();
        let terminal = terminal.filter(|it| it.read(cx).has_keys(window, cx));
        let Some(terminal) = terminal else {
            return false;
        };
        terminal.update(cx, |terminal, cx| terminal.open_finder(window, cx));
        true
    }

    fn add_terminal(&mut self, title: String, purpose: Purpose, cx: &mut Context<Self>) {
        let terminal = cx.new(|cx| TerminalView::new(title, purpose, cx));
        cx.subscribe(&terminal, |this, terminal, event, cx| {
            match event {
                TerminalEvent::Problems => return this.show_panel(Panel::Problems, cx),
                TerminalEvent::Open(path, line, column) => {
                    return this.open_from_terminal(path.clone(), *line, *column, cx);
                }
                TerminalEvent::Ended => {}
            }
            this.read_recording(terminal.entity_id(), cx);
            this.read_measured(terminal.entity_id(), cx);
            this.read_reports(terminal.entity_id(), cx);
            this.live
                .update(cx, |live, cx| live.end(terminal.entity_id(), cx));
            cx.notify();
        })
        .detach();
        self.terminals.push(terminal);
    }

    pub(super) fn new_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder.clone().unwrap_or_else(places::home);
        let mut command = Command::shell(folder);
        let shell = settings(cx).terminal.shell.clone();
        if !shell.is_empty() {
            command.program = shell.into();
            command.arguments.clear();
        }
        let name = command
            .program
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.add_terminal(name, Purpose::Shell, cx);
        self.terminal = self.terminals.len() - 1;
        let terminal = self.terminals[self.terminal].clone();
        if let Err(error) = terminal.update(cx, |terminal, cx| terminal.start(&command, cx)) {
            self.terminals.pop();
            self.terminal = self.terminals.len().saturating_sub(1);
            return failed(
                t!(
                    "The terminal can't start: {message}",
                    message = error.message
                ),
                window,
                cx,
            );
        }
        self.reveal_terminal(window, cx);
    }

    pub(super) fn close_terminal(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let terminal = self.terminals.remove(index);
        terminal.read(cx).stop();
        self.live
            .update(cx, |live, cx| live.end(terminal.entity_id(), cx));
        if self.terminal > index || self.terminal >= self.terminals.len() {
            self.terminal = self.terminal.saturating_sub(1);
        }
        if self.is_apart() {
            if self.terminals.is_empty() {
                self.dock_terminals(cx);
            } else {
                self.reveal_terminal(window, cx);
            }
        } else {
            if self.terminals.is_empty() {
                self.panel = None;
            }
            self.focus_editor(window, cx);
        }
        cx.notify();
    }

    pub(super) fn running_program(&self, cx: &App) -> Option<&Entity<TerminalView>> {
        self.terminals.iter().find(|terminal| {
            let terminal = terminal.read(cx);
            terminal.purpose != Purpose::Shell && terminal.is_running()
        })
    }

    /// Whether there is something that Stop would end.
    pub(super) fn is_running(&self, cx: &App) -> bool {
        self.running_program(cx).is_some()
            || self.running_notebook(cx).is_some()
            || self.testing.is_running()
            || self.speed.is_running()
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        self.runner.stop();
        self.runner.waiting_for_tool = None;
        self.stop_tests(cx);
        self.stop_measuring(cx);
        if let Some(notebook) = self.running_notebook(cx) {
            notebook.update(cx, |notebook, _| notebook.stop());
        }
        self.debugger.update(cx, |debugger, cx| debugger.stop(cx));
        let task = self.runner.task.as_ref().and_then(WeakEntity::upgrade);
        if let Some(terminal) = task.as_ref().or(self.running_program(cx)) {
            terminal.read(cx).stop();
        }
    }

    /// Forgets all compiled files, for the rare case that something is wrong
    /// with them.
    pub(super) fn clean_build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.runner.is_building() {
            return;
        }
        let folder = places::cache().join("build");
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                failed(
                    t!("The compiled files can't be removed: {error}", error),
                    window,
                    cx,
                );
            }
            _ => self.run(Goal::Build, window, cx),
        }
    }

    pub(super) fn next_problem(
        &mut self,
        is_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = self.exact_place(cx);
        let Some(problem) = beside(self.problems(cx), here, is_back) else {
            return tell(t("No problems. Build or run to look for some."), window, cx);
        };
        self.open_problem(&problem, window, cx);
    }

    pub(super) fn open_problem(
        &mut self,
        problem: &Diagnostic,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if problem.line == 0 {
            return;
        }
        let file = match problem.file.parent().filter(|path| is_notebook(path)) {
            Some(notebook) => notebook,
            None => &problem.file,
        };
        self.go_to_place(&problem.file, problem.line, problem.column, window, cx);
        self.mark_problems(file, cx);
    }
}

/// The problem after a place or before it, going around at the end. The cells of a
/// notebook come in their order, so cell 12 is after cell 2.
fn beside(
    mut problems: Vec<Diagnostic>,
    here: Option<(PathBuf, u32, u32)>,
    is_back: bool,
) -> Option<Diagnostic> {
    let key = |file: &Path, line, column| {
        let (file, cell) = cell_of(file).unwrap_or((file, 0));
        (file.to_owned(), cell, line, column)
    };
    let place = |problem: &Diagnostic| key(&problem.file, problem.line, problem.column);
    let here = here.map(|(file, line, column)| key(&file, line, column));
    problems.retain(|problem| problem.line > 0);
    problems.sort_by_key(place);
    let found = here.and_then(|here| {
        if is_back {
            problems.iter().rfind(|problem| place(problem) < here)
        } else {
            problems.iter().find(|problem| place(problem) > here)
        }
    });
    let around = if is_back {
        problems.last()
    } else {
        problems.first()
    };
    found.or(around).cloned()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn at(file: &str, line: u32) -> Diagnostic {
        let mut problem = Diagnostic::about_program(format!("{file} {line}"));
        problem.file = file.into();
        problem.line = line;
        problem.column = 1;
        problem
    }

    #[test]
    fn goes_from_one_problem_to_the_next() {
        let all = || vec![at("b.c", 2), at("", 0), at("a.c", 9), at("a.c", 3)];
        let go = |file: &str, line, is_back| {
            beside(all(), Some((file.into(), line, 1)), is_back).map(|found| found.message)
        };
        assert_eq!(go("a.c", 3, false).as_deref(), Some("a.c 9"));
        assert_eq!(go("a.c", 9, false).as_deref(), Some("b.c 2"));
        assert_eq!(go("b.c", 2, false).as_deref(), Some("a.c 3"));
        assert_eq!(go("a.c", 3, true).as_deref(), Some("b.c 2"));
        assert_eq!(go("b.c", 1, true).as_deref(), Some("a.c 9"));
        let cells = vec![at("a.ccnb/cell-12.c", 1), at("a.ccnb/cell-2.c", 5)];
        let second = beside(cells, Some(("a.ccnb/cell-2.c".into(), 5, 1)), false);
        assert_eq!(second.map(|found| found.line), Some(1));
        assert!(beside(vec![at("", 0)], None, false).is_none());
    }
}
