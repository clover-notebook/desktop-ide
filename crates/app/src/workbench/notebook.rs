//! Building and starting the programs of notebooks. What a run changes in the
//! notebook itself is in `notebook/running.rs`.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use clover_build::libraries::{Including, Others, headers_of_project, libraries_of};
use clover_build::output_folder;
use clover_cells::file::Kind;
use clover_cells::plan::{Plan as Cells, Which};
use clover_cells::run::{Event, Launch, Running};
use clover_cells::session;
use clover_coverage::Recorder;
use clover_run::blocked::StartError;
use clover_settings::commands::Command;
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::options::Options;
use clover_toolchain::reports::Reporter;
use clover_words::t;
use clover_workspace::{files, save};
use gpui_kit::{prelude::*, *};

use super::Workbench;
use super::run::{Goal, NOT_BOXED, Plan, State, note_memory, profiler_for};
use crate::ask::{failed, tell};
use crate::document::Document;
use crate::notebook::{NotebookView, messages, set_options};
use crate::preferences::settings;
use crate::terminal_view::took;

/// New output is shown this often, however fast a program writes.
const SHOW_AFTER: Duration = Duration::from_millis(30);

/// Everything that its thread needs to build a notebook.
struct Work {
    source: String,
    support: String,
    is_cpp: bool,
    is_untitled: bool,
    /// The files of the open folder, if the notebook is in it.
    listed: Option<Arc<Vec<PathBuf>>>,
    output: PathBuf,
}

/// A notebook whose program is built.
pub(super) struct Started {
    pub view: Entity<NotebookView>,
    pub cells: Cells,
    pub plan: Plan,
    /// The step and the line where the debugger can stop first.
    pub first: Option<(usize, u32)>,
}

impl Started {
    /// How its program runs, without the program itself.
    pub fn launch(&self, cx: &App) -> Launch {
        let (input, _) = self.view.read(cx).past(&self.cells);
        Launch {
            program: PathBuf::new(),
            arguments: Vec::new(),
            folder: self.plan.place.clone(),
            environment: self.plan.environment.clone().into_iter().collect(),
            search: self.plan.compiler.library_folders(),
            replayed: self.cells.replayed,
            steps: self.cells.steps.len(),
            quiet_end: self.cells.quiet_end,
            input,
        }
    }
}

/// The program that is made of the cells.
fn main_name(is_cpp: bool) -> &'static str {
    if is_cpp { "notebook.cpp" } else { "notebook.c" }
}

impl Work {
    /// Writes the program into the folder of its build and finds the files that it
    /// may use.
    fn prepare(&self, folder: &Path) -> io::Result<(PathBuf, Vec<PathBuf>)> {
        // A notebook that has no place yet has no folder either.
        fs::create_dir_all(folder)?;
        fs::create_dir_all(&self.output)?;
        let main = self.output.join(main_name(self.is_cpp));
        let support = self.output.join("clover-support.c");
        save::write(&main, self.source.as_bytes())?;
        save::write(&support, self.support.as_bytes())?;
        let mut all = match &self.listed {
            _ if self.is_untitled => Vec::new(),
            Some(listed) => listed.to_vec(),
            None => {
                let beside = files::list(folder)?.into_iter();
                let beside = beside.filter(|entry| !entry.is_folder);
                beside.map(|entry| entry.path).collect()
            }
        };
        all.extend([main.clone(), support]);
        Ok((main, all))
    }
}

impl Workbench {
    pub(super) fn running_notebook(&self, cx: &App) -> Option<Entity<NotebookView>> {
        self.documents().into_iter().find_map(|document| {
            let view = document.read(cx).notebook()?;
            view.read(cx).is_running().then(|| view.clone())
        })
    }

    pub(super) fn run_notebook_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self
            .active_document()
            .and_then(|document| document.read(cx).notebook().cloned());
        let Some(view) = view else {
            return tell(t("Open a notebook first."), window, cx);
        };
        view.update(cx, |view, cx| match command {
            Command::RunCell => view.run_chosen(false, window, cx),
            Command::RunCellAndNext => view.run_chosen(true, window, cx),
            Command::RunThrough => view.run_through(cx),
            Command::DebugCell => view.debug_chosen(cx),
            Command::AddCodeCell => view.add(Kind::Code, cx),
            Command::AddMarkdownCell => view.add(Kind::Markdown, cx),
            Command::DuplicateCell => view.duplicate(cx),
            Command::MoveCellUp => view.move_cell(false, cx),
            Command::MoveCellDown => view.move_cell(true, cx),
            Command::DeleteCell => view.remove(cx),
            Command::RestoreCell => view.restore(cx),
            Command::ClearOutputs => view.clear_outputs(cx),
            Command::RestartNotebook => view.restart(cx),
            _ => {}
        });
    }

    pub(super) fn run_cells(
        &mut self,
        document: &Entity<Document>,
        which: Which,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let read = document.read(cx);
        let Some(view) = read.notebook().cloned() else {
            return;
        };
        if self.runner.is_building() || view.read(cx).is_busy() {
            return;
        }
        let path = read.path.clone();
        if !read.untitled && !self.session.is_trusted(&path) {
            let folder = self.project_folder(&path);
            let document = document.clone();
            let again = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.run_cells(&document, which, goal, window, cx);
            };
            return self.ask_trust(folder, goal, again, window, cx);
        }
        // The cells as they are now, whatever is typed until the files are saved.
        let cells = match view.read(cx).plan(which, cx) {
            Ok(cells) => cells,
            Err(problem) => return tell(problem, window, cx),
        };
        view.update(cx, |view, cx| view.begin(&cells.0, cx));
        self.last_cells = Some((document.downgrade(), which));
        let saved = self.save_all(cx);
        let document = document.clone();
        cx.spawn_in(window, async move |this, cx| {
            let is_saved = saved.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !is_saved {
                    // A failed save already said why.
                    return view.update(cx, |view, cx| view.give_up(cx));
                }
                let begun = this.build_cells(&document, &view, cells, goal, window, cx);
                if let Err(problem) = begun {
                    view.update(cx, |view, cx| view.give_up(cx));
                    if !problem.is_empty() {
                        failed(problem, window, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn debug_last_cells(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((document, which)) = self.last_cells.clone() else {
            return;
        };
        if let Some(document) = document.upgrade() {
            self.run_cells(&document, which, Goal::Debug, window, cx);
        }
    }

    /// An error without words was already explained.
    fn build_cells(
        &mut self,
        document: &Entity<Document>,
        view: &Entity<NotebookView>,
        (mut cells, support): (Cells, String),
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let path = document.read(cx).path.clone();
        let compiler = if goal == Goal::RunBoxed {
            self.safe_box()
        } else {
            self.compiler(cx)
        };
        let Some(compiler) = compiler.cloned() else {
            self.explain_missing_compiler(goal, window, cx);
            return Err(String::new());
        };
        if goal == Goal::Debug && compiler.boxed {
            return Err(t(NOT_BOXED).into());
        }
        let mut plan = self.plan(path.clone().into(), compiler.clone())?;
        let project = clover_project::load(&plan.folder)?;
        let mut options = project.options(&plan.folder, &settings(cx).build.options);
        options.checks |= goal == Goal::RunChecked;
        if goal == Goal::RunRaces {
            if let Some(why) = Options::problem_with_races(&compiler) {
                return Err(why.into());
            }
            (options.checks, options.races) = (false, true);
        }
        options.debugged = goal == Goal::Debug;
        options.coverage = goal == Goal::RunCovered;
        if options.debugged {
            note_memory(&path, &mut options, &compiler);
            cells.for_debugger(&path);
            options.extra.insert(0, session::QUIET_LINE_0.to_owned());
        }
        if goal == Goal::RunProfiled {
            plan.profiler = Some(profiler_for(&path, &mut options, &compiler)?);
        }
        let output = output_folder(&path, &options, compiler.boxed);
        if options.coverage {
            plan.recorder = Some(Recorder::new(&compiler, &output)?);
        }
        plan.reporter = options
            .has_reports(&compiler)
            .then(|| Reporter::new(&output));
        options.defines.extend(session::definitions(compiler.boxed));
        set_options(&mut options, &path, &plan.folder);
        for (name, value) in options.environment(&compiler) {
            plan.environment
                .entry(name.to_owned())
                .or_insert(value.to_owned());
        }
        let library_ids = libraries_of(&project)?;
        let is_known = self.folder.as_ref() == Some(&plan.folder);
        let work = Work {
            source: cells.source.clone(),
            support,
            is_cpp: view.read(cx).is_cpp(),
            is_untitled: document.read(cx).untitled,
            listed: is_known.then(|| self.files.clone()),
            output,
        };
        self.runner.last = Some(path.clone().into());

        self.runner.state = State::Building;
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, turns) = (stop.clone(), self.runner.turns.clone());
        let folder = plan.folder.clone();
        let program = Including {
            main: work.source.clone(),
            folders: headers_of_project(&options, &plan.folder),
            others: match &work.listed {
                Some(files) => Others::Known(files.clone()),
                None if work.is_untitled => Others::Nothing,
                None => Others::In(folder.clone()),
            },
        };
        let libraries = self.libraries.update(cx, |libraries, cx| {
            libraries.prepare(library_ids, Some(program), &compiler, stop.clone(), cx)
        });
        let started = Instant::now();
        let work = cx.background_executor().spawn(async move {
            options.ready = match libraries.await {
                Ok(ready) => ready,
                Err(outcome) => return Ok(outcome),
            };
            let output = work.output.clone();
            turns.take(&output, || {
                let (main, files) = work.prepare(&folder)?;
                build(&Request {
                    compiler: &compiler,
                    options: &options,
                    main: &main,
                    files: &files,
                    folder: &folder,
                    output: &output,
                    stop: &stopped,
                })
            })
        });
        let view = view.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            let outcome = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.runner.building = None;
                let time = took(started.elapsed());
                this.built_cells(&view, outcome, cells, plan, goal, time, window, cx);
                cx.notify();
            });
        });
        self.runner.building = Some((stop, task));
        cx.notify();
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // They all come from one place.
    fn built_cells(
        &mut self,
        view: &Entity<NotebookView>,
        outcome: io::Result<Outcome>,
        cells: Cells,
        mut plan: Plan,
        goal: Goal,
        time: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let notebook = plan.main().to_owned();
        self.runner.details.clear();
        let bad = || State::Done(t("The build failed").into(), false);
        match outcome {
            Ok(Outcome::Built {
                program, warnings, ..
            }) => {
                self.runner.state = State::Done(t!("Built in {time}", time), true);
                self.show_problems(messages(warnings, &cells, &notebook), cx);
                if goal == Goal::Build {
                    return view.update(cx, |view, cx| view.give_up(cx));
                }
                let root = self.project_folder(&notebook);
                let recording = match plan.record(&program, &root) {
                    Ok(recording) => recording,
                    Err(problem) => {
                        view.update(cx, |view, cx| view.give_up(cx));
                        return failed(problem, window, cx);
                    }
                };
                if let Some((recording, recorder)) = recording.zip(plan.recorder.as_ref()) {
                    let read = view.read(cx);
                    let main = recorder.output().join(main_name(read.is_cpp()));
                    let recording = recording.with_cells(&notebook, main, cells.clone());
                    self.record(view.entity_id(), recording);
                }
                match plan.measure(&root) {
                    Ok(None) => {}
                    Ok(Some(measuring)) => {
                        let measuring = measuring.with_cells(&notebook, cells.clone());
                        self.measure(view.entity_id(), measuring);
                    }
                    Err(problem) => {
                        view.update(cx, |view, cx| view.give_up(cx));
                        return failed(problem, window, cx);
                    }
                }
                if goal != Goal::Debug {
                    match plan.check(&root, self.files.clone()) {
                        Ok(None) => {}
                        Ok(Some(checking)) => {
                            let checking = checking.with_cells(&notebook, cells.clone());
                            self.check(view.entity_id(), checking);
                        }
                        Err(problem) => {
                            view.update(cx, |view, cx| view.give_up(cx));
                            return failed(problem, window, cx);
                        }
                    }
                }
                let which = self.last_cells.as_ref().map(|(_, which)| *which);
                let is_whole = which == Some(Which::All);
                let started = Started {
                    view: view.clone(),
                    first: cells.first_line(is_whole),
                    cells,
                    plan,
                };
                if goal == Goal::Debug {
                    self.debug_cells(program, started, window, cx);
                } else {
                    self.start_cells(&program, &started, window, cx);
                }
            }
            Ok(Outcome::Failed { problems, details }) => {
                self.runner.state = bad();
                let problems = messages(problems, &cells, &notebook);
                view.update(cx, |view, cx| view.failed(&problems, &details, cx));
                self.offer_library(&problems, notebook.into(), goal, window, cx);
                self.runner.details = details;
                self.show_problems(problems, cx);
            }
            Ok(Outcome::Stopped | Outcome::NoMain { .. }) => {
                self.runner.state = State::Idle;
                view.update(cx, |view, cx| view.give_up(cx));
            }
            Err(error) => {
                self.runner.state = bad();
                view.update(cx, |view, cx| view.give_up(cx));
                failed(t!("The compiler can't start: {error}", error), window, cx);
            }
        }
    }

    fn start_cells(
        &mut self,
        program: &Path,
        started: &Started,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plan = &started.plan;
        let (program, mut arguments) = plan.compiler.launch(program, &plan.environment);
        arguments.extend(plan.arguments.iter().map(Into::into));
        let launch = Launch {
            program: program.clone(),
            arguments,
            ..started.launch(cx)
        };
        if let Err(error) = self.launch_cells(started, launch, window, cx) {
            started.view.update(cx, |view, cx| view.give_up(cx));
            let error = StartError::of(&error, &program);
            let is_boxed = plan.compiler.boxed;
            self.explain_start(error, plan.main().to_owned().into(), is_boxed, window, cx);
        }
    }

    /// Starts the program, whose output goes to the cells from now on.
    pub(super) fn launch_cells(
        &mut self,
        started: &Started,
        launch: Launch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let (_, times) = started.view.read(cx).past(&started.cells);
        let (send, events) = async_channel::unbounded();
        let running = Running::start(launch, times, move |event| {
            let _ = send.try_send(event);
        })?;
        let view = &started.view;
        view.update(cx, |view, cx| view.launched(running, cx));
        let (id, view) = (view.entity_id(), view.downgrade());
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let mut together = vec![event];
                while let Ok(event) = events.try_recv() {
                    together.push(event);
                }
                let is_over = matches!(together.last(), Some(Event::Ended(_)));
                let taken = view.update(cx, |view, cx| view.take(together, cx));
                if taken.is_err() || is_over {
                    break;
                }
                cx.background_executor().timer(SHOW_AFTER).await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.read_recording(id, cx);
                this.read_measured(id, cx);
                this.read_reports(id, cx);
                // Run takes the place of Stop again.
                cx.notify();
                if std::mem::take(&mut this.debugs_again) {
                    this.debug_last_cells(window, cx);
                }
            });
        })
        .detach();
        Ok(())
    }
}

/// Such as "notes.ccnb, cell 3, line 2".
pub(super) fn place_in_cell(notebook: &str, cell: &OsStr, line: u32) -> String {
    let name = cell.to_string_lossy();
    match crate::notebook::cell_number(&name) {
        Some(number) => t!(
            "{notebook}, cell {number}, line {line}",
            notebook,
            number,
            line
        ),
        // It has another text by now, or is gone.
        None => t!(
            "{notebook}, a cell that ran before, line {line}",
            notebook,
            line
        ),
    }
}
