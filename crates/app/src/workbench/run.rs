//! Building and starting programs.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use clover_cells::alone;
use clover_cells::file::is_notebook;
use clover_cells::plan::Which;
use clover_cmake::listed::Listed;
use clover_coverage::Recorder;
use clover_profile::Profiler;
use clover_project::Program;
use clover_run::blocked::StartError;
use clover_run::terminal::Command;
use clover_toolchain::build::{Outcome, Request, Turns, build};
use clover_toolchain::compiler::{self, Compiler};
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::headers;
use clover_toolchain::language;
use clover_toolchain::options::Options;
use clover_toolchain::part;
use clover_toolchain::reports::Reporter;
use clover_workspace::{files, save};
use gpui_kit::{prelude::*, *};

use super::checks::Checking;
use super::coverage::Recording;
use super::libraries::{headers_of_project, libraries_of};
use super::profiler::Measuring;
use super::{Panel, Workbench};
use crate::ask::{Answer, ask, failed, tell};
use crate::libraries::{Including, Others};
use crate::places;
use crate::preferences::settings;
use crate::terminal_view::{TerminalEvent, TerminalView, took};

/// How often to look whether Apple's installer has finished.
const APPLE_PAUSE: Duration = Duration::from_secs(5);

/// The way out when a program is blocked.
const SAFE_BOX: &str = "\n\nIt can still run in the safe box, inside Clover Notebook. There it has the \
                        terminal and the files of its folder, but it can't open windows, use the \
                        network or start threads. To run everything there, choose the safe box as \
                        the compiler in Settings.";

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
    /// Where no protection of the computer can block it.
    RunBoxed,
    /// Step by step.
    Debug,
    /// Its tests, without a terminal.
    Test,
    Build,
}

pub(super) const NOT_BOXED: &str = "The debugger can't look into the safe box. Choose another compiler in Settings to debug this program.";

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
    /// What to do once Apple's compiler is installed.
    waiting_for_apple: Option<(Target, Goal)>,
    /// What to do once CMake has read the project.
    pub(super) waiting_for_tool: Option<(Target, Goal)>,
}

impl Runner {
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

/// The tests that CMake wrote down for one build, and what starts them.
pub(super) struct ListedTests {
    pub ctest: PathBuf,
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
    /// What the project lists for CTest, of this build.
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
            compiler,
            search: Vec::new(),
            recorder: None,
            profiler: None,
            reporter: None,
            draws: false,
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
            .map_err(|error| format!("The last reports of the checks can't be removed: {error}"))?;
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

/// A folder for the compiled files of a program, another for each kind of build, so that
/// changing between them doesn't compile everything again.
pub(super) fn output_folder(main: &Path, options: &Options, boxed: bool) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    main.hash(&mut hasher);
    let name = main.file_stem().unwrap_or_default().to_string_lossy();
    let kinds = [
        (boxed, "-boxed"),
        (options.checks, "-checked"),
        (options.races, "-threads"),
        (options.debugged, "-debug"),
        (options.coverage, "-coverage"),
        (options.profiler.is_some(), "-profile"),
    ];
    let kinds = kinds.iter().filter(|(on, _)| *on);
    let kind: String = kinds.map(|(_, name)| *name).collect();
    places::cache()
        .join("build")
        .join(format!("{name}-{:016x}{kind}", hasher.finish()))
}

/// Adds what a build needs to be measured.
pub(super) fn profiler_for(
    main: &Path,
    options: &mut Options,
    compiler: &Compiler,
) -> Result<Profiler, String> {
    // Its place depends only on there being one.
    options.profiler = Some(PathBuf::new());
    let output = output_folder(main, options, compiler.boxed);
    let profiler = Profiler::new(compiler, &output)?;
    options.profiler = Some(profiler.object.clone());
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
    let mut hasher = DefaultHasher::new();
    (&compiler.c, &compiler.version, &compiler.target).hash(&mut hasher);
    let name = format!("drawings-{:016x}", hasher.finish());
    let folder = places::cache().join("parts").join(name);
    part::object(compiler, &folder, "drawings", alone::SOURCE, &[]).ok()
}

impl Workbench {
    pub(super) fn find_compilers(&mut self, cx: &mut Context<Self>) {
        let own = settings(cx).build.own_compilers.clone();
        self.runner.own_compilers.clone_from(&own);
        let places_of_own = own.clone();
        let work = cx.background_executor().spawn(async move {
            let mut found = compiler::find_all(&places::toolchain(), &places::safe_box());
            let own: Vec<_> = places_of_own.into_iter().map(PathBuf::from).collect();
            // The safe box stays the last.
            let place = found.iter().position(|compiler| compiler.boxed);
            let others = compiler::find_others(&found, &own);
            let place = place.unwrap_or(found.len());
            found.splice(place..place, others);
            // Without them, only programs that include one don't build.
            let headers = headers::unpack(&places::cache()).ok();
            for compiler in &mut found {
                compiler.headers.clone_from(&headers);
            }
            found
        });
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
        compilers
            .iter()
            .find(|compiler| compiler.c == chosen)
            .or(compilers.first())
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
        let target = match self.chosen_program() {
            Ok(chosen) => chosen.or_else(|| self.open_program(cx)),
            Err(problem) => return failed(problem, window, cx),
        };
        let Some(target) = target else {
            if self.run_some_target(goal, window, cx) {
                return;
            }
            return tell(
                "Open the C or C++ file that has main, then run it.",
                window,
                cx,
            );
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
                return failed(format!("The program can't be built: {error}"), window, cx);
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
            format!("Do you trust the code in {name}?"),
            "A program can do everything that you can on this computer, such as reading and deleting files. Only run code that you wrote or trust. This is asked once for each folder.",
            vec![
                Answer::close("Cancel"),
                Answer::new(
                    if goal == Goal::Build {
                        "Trust and build"
                    } else {
                        "Trust and run"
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
            return self.explain_missing_compiler(target, goal, window, cx);
        };
        if goal == Goal::Debug && compiler.boxed {
            return failed(NOT_BOXED, window, cx);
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
        if goal == Goal::RunProfiled {
            match profiler_for(&plan.target.main, &mut options, &compiler) {
                Ok(profiler) => plan.profiler = Some(profiler),
                Err(why) => return failed(why, window, cx),
            }
        }
        options.drawings = drawings_for(&compiler);
        plan.draws = options.drawings.is_some();
        if goal == Goal::Test {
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
            .then(|| Reporter::new(&output));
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
        let work = cx.background_executor().spawn(async move {
            match libraries.await {
                Ok(ready) => options.ready.splice(0..0, ready),
                Err(outcome) => return Ok(outcome),
            };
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
            turns.take(&output, || {
                build(&Request {
                    compiler: &compiler,
                    options: &options,
                    main: &built_main,
                    files: &files,
                    folder: &folder,
                    output: &output,
                    stop: &stopped,
                })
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
                let files = match sources.len() {
                    // CMake doesn't say how many.
                    0 | 1 => String::new(),
                    count => format!(" from {count} files"),
                };
                let place = match plan.compiler.boxed {
                    true => " for the safe box",
                    false => "",
                };
                let state = State::Done(format!("Built{files}{place} in {time}"), true);
                (warnings.clone(), String::new(), state)
            }
            Ok(Outcome::Failed { problems, details }) => {
                let state = State::Done("The build failed".into(), false);
                (problems.clone(), details.clone(), state)
            }
            Ok(Outcome::NoMain { .. }) | Ok(Outcome::Stopped) => {
                (Vec::new(), String::new(), State::Idle)
            }
            Err(_) => (
                Vec::new(),
                String::new(),
                State::Done("The build failed".into(), false),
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
                let words = "These tests can't be built.";
                self.tests_not_built(&plan.target, problems, words, window, cx);
            }
            Ok(Outcome::Failed { problems, .. }) => {
                self.show_panel(Panel::Problems, cx);
                // A project of CMake gets its libraries through CMake.
                if plan.target.built_as.is_none()
                    && !self.misses_tool(&plan.target, goal, window, cx)
                {
                    self.offer_library(&problems, plan.target, goal, window, cx);
                }
            }
            Ok(Outcome::Stopped) if goal == Goal::Test => self.stop_tests(cx),
            Ok(Outcome::Stopped) => {}
            Ok(Outcome::NoMain { .. }) if goal == Goal::Test => {
                let words = "Nothing here starts these tests: no file that belongs to them has main, and no library of the project brings one.";
                self.tests_not_built(&plan.target, Vec::new(), words, window, cx);
            }
            Ok(Outcome::NoMain { programs }) => {
                self.choose_program(&plan, programs, goal, window, cx)
            }
            Err(error) => {
                if goal == Goal::Test {
                    self.stop_tests(cx);
                }
                failed(format!("The compiler can't start: {error}"), window, cx);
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
            Goal::Debug => {
                self.take_debugged_test(&mut plan);
                self.start_debugging(program, plan, window, cx);
            }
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
        let mut answers = vec![Answer::close("Cancel")];
        let most = 3;
        answers.extend(programs.iter().take(most).map(|program| {
            let (this, program) = (this.clone(), program.clone());
            let name = format!("Run {}", self.short_path(&program));
            Answer::new(name, move |window, cx| {
                this.update(cx, |this, cx| {
                    this.run_target(program.clone().into(), goal, window, cx)
                });
            })
        }));
        let detail = match programs.len() {
            0 => "Programs start in a function called main, and no file of this folder that uses this one has it.".to_owned(),
            count if count > most => format!("Programs start in a function called main. {count} programs use this file. Open the one you want and run it."),
            _ => "Programs start in a function called main. These programs use this file.".to_owned(),
        };
        if programs.is_empty() {
            answers = vec![Answer::close("OK").main()];
        } else if let Some(last) = answers.pop() {
            answers.push(last.main());
        }
        ask(format!("{name} has no main"), detail, answers, window, cx);
    }

    pub(super) fn explain_missing_compiler(
        &mut self,
        target: Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.runner.compilers.is_none() {
            return tell(
                "Still looking for the compiler. Try again in a moment.",
                window,
                cx,
            );
        }
        if goal == Goal::RunBoxed {
            let detail = if cfg!(windows) {
                "It should be beside the app. Install Clover Notebook again."
            } else {
                "It only comes with the app for Windows, which often blocks programs that were just built. Use Run instead."
            };
            return ask(
                "The safe box isn't here",
                detail,
                vec![Answer::close("OK").main()],
                window,
                cx,
            );
        }
        let this = cx.entity();
        if cfg!(target_os = "macos") {
            return ask(
                "Install Apple's compiler?",
                "Apple gives it away for free, but doesn't let apps include it. Its installer opens next: choose Install there. It takes a few minutes, and your program starts by itself afterwards.",
                vec![
                    Answer::close("Not now"),
                    Answer::new("Open the installer", move |window, cx| {
                        this.update(cx, |this, cx| {
                            this.install_apple_tools(target.clone(), goal, window, cx);
                        });
                    })
                    .main(),
                ],
                window,
                cx,
            );
        }
        let detail = if cfg!(windows) {
            "The compiler that belongs to the app is missing. Install Clover Notebook again."
        } else {
            "Install clang or gcc with the package manager of your system, for example with “sudo apt install clang”, then try again."
        };
        ask(
            "No compiler found",
            detail,
            vec![
                Answer::close("Close"),
                Answer::new("Look again", move |_, cx| {
                    this.update(cx, |this, cx| this.find_compilers(cx));
                })
                .main(),
            ],
            window,
            cx,
        );
    }

    /// Opens Apple's installer, waits for it and then does what was asked for.
    fn install_apple_tools(
        &mut self,
        target: Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Where Apple's window was closed without installing, this only ends with
        // the app. Asking again opens the installer again, and one wait is enough.
        let first = self.runner.waiting_for_apple.is_none();
        self.runner.waiting_for_apple = Some((target, goal));
        let timer = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let opened = timer.spawn(async { compiler::install_apple_tools() }).await;
            if let Err(error) = opened {
                let _ = this.update_in(cx, |this, window, cx| {
                    if first {
                        this.runner.waiting_for_apple = None;
                    }
                    failed(format!("Apple's installer can't open: {error}"), window, cx);
                });
                return;
            }
            if !first {
                return;
            }
            let found = loop {
                timer.timer(APPLE_PAUSE).await;
                let found = timer
                    .spawn(async { compiler::find_all(&places::toolchain(), &places::safe_box()) })
                    .await;
                if !found.is_empty() {
                    break found;
                }
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.use_compilers(found, cx);
                if let Some((target, goal)) = this.runner.waiting_for_apple.take() {
                    tell("The compiler is installed.", window, cx);
                    this.run_target(target, goal, window, cx);
                }
            });
        })
        .detach();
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
        let started = self.start_program_terminal(title, &command, cx);
        if let Err(error) = started {
            let (target, is_boxed) = (plan.target, plan.compiler.boxed);
            return self.explain_start(error, target, is_boxed, window, cx);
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
        self.reveal_terminal(window, cx);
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
            .map_or("The program can't start", |reason| reason.title());
        let mut detail = match error.blocked {
            Some(reason) => reason.explanation().to_owned(),
            None => error.message,
        };
        let mut answers = vec![Answer::close("Close").main()];
        // CMake can't build for the box.
        let can_help = error.blocked.is_some() && !is_boxed && target.built_as.is_none();
        if can_help && self.safe_box().is_some() {
            detail.push_str(SAFE_BOX);
            let this = cx.entity();
            let run = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.run_target(target.clone(), Goal::RunBoxed, window, cx)
                });
            };
            answers = vec![
                Answer::close("Close"),
                Answer::new("Run in the safe box", run).main(),
            ];
        }
        ask(title, detail, answers, window, cx);
    }

    /// Starts a program in its own tab. One that runs again takes the place of its
    /// last run.
    pub(super) fn start_program_terminal(
        &mut self,
        title: String,
        command: &Command,
        cx: &mut Context<Self>,
    ) -> Result<(), StartError> {
        let known = self.terminals.iter().position(|terminal| {
            let terminal = terminal.read(cx);
            terminal.is_program && terminal.title == title
        });
        self.terminal = known.unwrap_or_else(|| {
            self.add_terminal(title, true, cx);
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

    fn add_terminal(&mut self, title: String, is_program: bool, cx: &mut Context<Self>) {
        let terminal = cx.new(|cx| TerminalView::new(title, is_program, cx));
        cx.subscribe(&terminal, |this, terminal, event, cx| {
            if matches!(event, TerminalEvent::Problems) {
                return this.show_panel(Panel::Problems, cx);
            }
            this.read_recording(terminal.entity_id(), cx);
            this.read_measured(terminal.entity_id(), cx);
            this.read_reports(terminal.entity_id(), cx);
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
        self.add_terminal(name, false, cx);
        self.terminal = self.terminals.len() - 1;
        let terminal = self.terminals[self.terminal].clone();
        if let Err(error) = terminal.update(cx, |terminal, cx| terminal.start(&command, cx)) {
            self.terminals.pop();
            self.terminal = self.terminals.len().saturating_sub(1);
            return failed(
                format!("The terminal can't start: {}", error.message),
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
            terminal.is_program && terminal.is_running()
        })
    }

    /// Whether there is something that Stop would end.
    pub(super) fn is_running(&self, cx: &App) -> bool {
        self.running_program(cx).is_some()
            || self.running_notebook(cx).is_some()
            || self.testing.is_running()
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        self.runner.stop();
        self.runner.waiting_for_tool = None;
        self.stop_tests(cx);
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
                    format!("The compiled files can't be removed: {error}"),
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
        let here = self.place(cx);
        let mut places: Vec<_> = self
            .runner
            .problems
            .iter()
            .filter(|problem| problem.line > 0)
            .collect();
        places.sort_by_key(|problem| (problem.file.clone(), problem.line, problem.column));
        let next = here.and_then(|here| {
            let here = (here.path, here.line, here.column);
            let at = |problem: &&&Diagnostic| {
                let place = (problem.file.clone(), problem.line, problem.column);
                if is_back { place < here } else { place > here }
            };
            if is_back {
                places.iter().rfind(at)
            } else {
                places.iter().find(at)
            }
        });
        let first = if is_back {
            places.last()
        } else {
            places.first()
        };
        let Some(problem) = next.or(first).map(|&problem| problem.clone()) else {
            return tell("No problems. Build or run to look for some.", window, cx);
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
