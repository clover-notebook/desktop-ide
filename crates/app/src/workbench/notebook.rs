//! Building and starting the programs of notebooks. What a run changes in the
//! notebook itself is in `notebook/running.rs`.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use clover_cells::file::Kind;
use clover_cells::plan::{Plan as Cells, Which};
use clover_cells::run::{Event, Launch, Running};
use clover_cells::session;
use clover_run::blocked::StartError;
use clover_settings::commands::Command;
use clover_toolchain::build::{Outcome, Request, build};
use clover_workspace::{files, save};
use gpui_kit::{prelude::*, *};

use super::Workbench;
use super::run::{Goal, Plan, State, output_folder};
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

impl Work {
    /// Writes the program into the folder of its build and finds the files that it
    /// may use.
    fn prepare(&self, folder: &Path) -> io::Result<(PathBuf, Vec<PathBuf>)> {
        // A notebook that has no place yet has no folder either.
        fs::create_dir_all(folder)?;
        fs::create_dir_all(&self.output)?;
        let extension = if self.is_cpp { "cpp" } else { "c" };
        let main = self.output.join(format!("notebook.{extension}"));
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
            return tell("Open a notebook first.", window, cx);
        };
        view.update(cx, |view, cx| match command {
            Command::RunCell => view.run_chosen(false, window, cx),
            Command::RunCellAndNext => view.run_chosen(true, window, cx),
            Command::RunThrough => view.run_through(cx),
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
        if goal == Goal::Debug {
            return tell(
                "The debugger can't stop in notebooks yet. Copy the code to a source file to debug it.",
                window,
                cx,
            );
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

    /// An error without words was already explained.
    fn build_cells(
        &mut self,
        document: &Entity<Document>,
        view: &Entity<NotebookView>,
        (cells, support): (Cells, String),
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
            self.explain_missing_compiler(path.into(), goal, window, cx);
            return Err(String::new());
        };
        let mut plan = self.plan(path.clone().into(), compiler.clone())?;
        let project = clover_project::load(&plan.folder)?;
        let mut options = project.options(&plan.folder, &settings(cx).build.options);
        options.checks |= goal == Goal::RunChecked;
        let output = output_folder(&path, &options, compiler.boxed);
        options.defines.extend(session::definitions(compiler.boxed));
        set_options(&mut options, &path, &plan.folder);
        for (name, value) in options.environment(&compiler) {
            plan.environment
                .entry(name.to_owned())
                .or_insert(value.to_owned());
        }
        let library_ids = self.libraries_of(&project, &plan.folder, &cells.source, cx)?;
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
        let libraries = self.libraries.update(cx, |libraries, cx| {
            libraries.prepare(library_ids, &compiler, stop.clone(), cx)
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
        plan: Plan,
        goal: Goal,
        time: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let notebook = plan.main().to_owned();
        self.runner.details.clear();
        let bad = || State::Done("The build failed".into(), false);
        match outcome {
            Ok(Outcome::Built {
                program, warnings, ..
            }) => {
                self.runner.state = State::Done(format!("Built in {time}"), true);
                self.show_problems(messages(warnings, &cells, &notebook), cx);
                if goal == Goal::Build {
                    return view.update(cx, |view, cx| view.give_up(cx));
                }
                self.start_cells(view, &program, cells, plan, window, cx);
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
                failed(format!("The compiler can't start: {error}"), window, cx);
            }
        }
    }

    fn start_cells(
        &mut self,
        view: &Entity<NotebookView>,
        program: &Path,
        cells: Cells,
        plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = plan.compiler.library_folders();
        let (program, mut arguments) = plan.compiler.launch(program, &plan.environment);
        arguments.extend(plan.arguments.iter().map(Into::into));
        let (input, times) = view.read(cx).past(&cells);
        let launch = Launch {
            program: program.clone(),
            arguments,
            folder: plan.place.clone(),
            environment: plan.environment.clone().into_iter().collect(),
            search,
            replayed: cells.replayed,
            steps: cells.steps.len(),
            quiet_end: cells.quiet_end,
            input,
        };
        let (send, events) = async_channel::unbounded();
        let running = Running::start(launch, times, move |event| {
            let _ = send.try_send(event);
        });
        match running {
            Ok(running) => view.update(cx, |view, cx| view.launched(running, cx)),
            Err(error) => {
                view.update(cx, |view, cx| view.give_up(cx));
                let error = StartError::of(&error, &program);
                let is_boxed = plan.compiler.boxed;
                return self.explain_start(
                    error,
                    plan.main().to_owned().into(),
                    is_boxed,
                    window,
                    cx,
                );
            }
        }
        let view = view.downgrade();
        cx.spawn(async move |this, cx| {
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
            // Run takes the place of Stop again.
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
}

/// Such as "notes.ccnb, cell 3, line 2".
pub(super) fn place_in_cell(notebook: &str, cell: &OsStr, line: u32) -> String {
    let name = cell.to_string_lossy();
    match crate::notebook::cell_number(&name) {
        Some(number) => format!("{notebook}, cell {number}, line {line}"),
        // It has another text by now, or is gone.
        None => format!("{notebook}, a cell that ran before, line {line}"),
    }
}
