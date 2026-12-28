//! Debugging: starts the debugger, gives its program a terminal, and shows where
//! it stopped.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_debug::breakpoints::Breakpoint;
use clover_debug::lldb;
use clover_debug::session::{Go, Launch};
use clover_run::terminal::Command as Start;
use clover_settings::commands::Command;
use gpui_kit::{prelude::*, *};

use super::notebook::Started;
use super::run::{Goal, Plan};
use super::{Panel, Side, Workbench};
use crate::ask::{Answer, ask, failed, tell};
use crate::bookmarks;
use crate::breakpoint_form;
use crate::coverage;
use crate::debug_marks;
use crate::debug_panel::{DebugPanel, DebugPanelEvent};
use crate::debugger::{Cells, Debugger, DebuggerEvent, State, has_text};
use crate::document::Document;
use crate::look::{c, look, u};
use crate::notebook::{cell_of, file_of};
use crate::profiler;
use crate::widgets::{command_button, row};

/// The program that the debugger is about to start.
pub struct Debugged {
    program: Program,
    /// The panel came up by itself once. After that, people decide.
    shown: bool,
}

/// How it gets its input and shows its output.
enum Program {
    Terminal(String, Start),
    /// In the cells of a notebook.
    Cells(Rc<Started>),
}

impl Workbench {
    pub(super) fn start_debugging(
        &mut self,
        program: PathBuf,
        plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(debugger) = lldb::find(&plan.compiler) else {
            return explain_missing_debugger(window, cx);
        };
        let search = plan.library_folders();
        let launch = Launch {
            program,
            arguments: plan.arguments,
            folder: plan.place.clone(),
            environment: plan.environment.clone(),
        };
        let environment = plan.environment.into_iter();
        self.debugged = Some(Debugged {
            program: Program::Terminal(
                plan.title,
                Start {
                    folder: plan.place,
                    environment: environment
                        .map(|(name, value)| (name.into(), value.into()))
                        .collect(),
                    search,
                    input: plan.input,
                    ..Start::default()
                },
            ),
            shown: false,
        });
        let started = self.debugger.update(cx, |state, cx| {
            state.start(&debugger, &launch, plan.folder, Cells::default(), cx)
        });
        if let Err(error) = started {
            failed(format!("The debugger can't start: {error}"), window, cx);
        }
    }

    /// The program was built for the debugger, see `clover_cells::plan`.
    pub(super) fn debug_cells(
        &mut self,
        program: PathBuf,
        started: Started,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (plan, steps) = (&started.plan, &started.cells);
        let view = started.view.clone();
        let Some(debugger) = lldb::find(&plan.compiler) else {
            view.update(cx, |view, cx| view.give_up(cx));
            return explain_missing_debugger(window, cx);
        };
        let launch = Launch {
            program,
            arguments: plan.arguments.clone(),
            folder: plan.place.clone(),
            environment: plan.environment.clone(),
        };
        let order = steps.paths(plan.main());
        let folder = plan.folder.clone();
        let cells = Cells {
            gate: steps.gate(),
            order: order.clone().into(),
        };
        // Without a breakpoint the program would be over before anyone sees it.
        let first = started.first.filter(|_| {
            let breakpoints = &self.debugger.read(cx).breakpoints;
            let mut own = breakpoints.iter().filter(|known| !known.off);
            !own.any(|known| order.contains(&known.file))
        });
        self.debugged = Some(Debugged {
            program: Program::Cells(Rc::new(started)),
            shown: false,
        });
        let started = self.debugger.update(cx, |state, cx| {
            if let Some((step, line)) = first {
                state.stop_first_at(&order[step], line);
            }
            state.start(&debugger, &launch, folder, cells, cx)
        });
        if let Err(error) = started {
            self.debugged = None;
            view.update(cx, |view, cx| view.give_up(cx));
            failed(format!("The debugger can't start: {error}"), window, cx);
        }
    }

    pub(super) fn on_debugger(
        &mut self,
        debugger: &Entity<Debugger>,
        event: &DebuggerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DebuggerEvent::Terminal {
                number,
                arguments,
                environment,
            } => {
                let started = self.start_in_terminal(arguments, environment, window, cx);
                debugger.read(cx).in_terminal(*number, started);
            }
            DebuggerEvent::Show(path, line) => {
                if let Some(debugged) = &mut self.debugged
                    && !std::mem::replace(&mut debugged.shown, true)
                {
                    self.show_side(Side::Debug, cx);
                }
                // The program can have a window of its own in front of this one.
                if !window.is_window_active() {
                    window.activate_window();
                }
                if has_text(path) {
                    self.show_line(path.clone(), *line, window, cx);
                }
            }
            DebuggerEvent::Values(path) => {
                if let Some(source) = self.text_at(path, cx) {
                    debugger.update(cx, |debugger, cx| debugger.read_beside(&source, cx));
                }
            }
            DebuggerEvent::Runs => {
                if let Some(view) = self.running_notebook(cx) {
                    view.update(cx, |view, cx| view.goes_on(cx));
                }
            }
            DebuggerEvent::Failed(problem) => failed(problem.clone(), window, cx),
            DebuggerEvent::BadCondition => failed(
                "The condition of a breakpoint can't be checked, so the program stopped there. \
                 The debug console says why.",
                window,
                cx,
            ),
            DebuggerEvent::Ended => {
                let debugged = self.debugged.take();
                if let Some(Program::Cells(started)) = debugged.map(|debugged| debugged.program) {
                    started.view.update(cx, |view, cx| {
                        // Otherwise it ends with its program.
                        if !view.is_running() {
                            view.give_up(cx);
                        }
                    });
                }
                cx.notify();
            }
            DebuggerEvent::Remember => {
                let debugger = debugger.read(cx);
                self.session.breakpoints = debugger.breakpoints.clone();
                self.session.watches = debugger.watches.clone();
                self.session.stops_at_exceptions = debugger.at_exceptions;
                self.save_session(cx);
            }
        }
    }

    fn start_in_terminal(
        &mut self,
        arguments: &[String],
        environment: &BTreeMap<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Option<u32>, String> {
        let (Some(debugged), Some((program, rest))) = (&self.debugged, arguments.split_first())
        else {
            return Err("no program is being debugged".into());
        };
        let (title, start) = match &debugged.program {
            Program::Terminal(title, start) => (title.clone(), start),
            Program::Cells(started) => {
                let mut launch = started.launch(cx);
                launch.program = program.into();
                launch.arguments = rest.iter().map(Into::into).collect();
                launch.environment.extend(environment.clone());
                let started = started.clone();
                let result = self.launch_cells(&started, launch, window, cx);
                return result.map(|()| None).map_err(|error| error.to_string());
            }
        };
        let mut command = start.clone();
        command.program = program.into();
        command.arguments = rest.iter().map(Into::into).collect();
        let more = environment.iter();
        command
            .environment
            .extend(more.map(|(name, value)| (name.into(), value.into())));
        match self.start_program_terminal(title, &command, cx) {
            Ok(()) => {
                self.reveal_terminal(window, cx);
                Ok(None)
            }
            Err(error) => Err(error.message),
        }
    }

    fn show_line(&mut self, path: PathBuf, line: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.open_place(&path, window, cx) else {
            return;
        };
        let source = self.text_at(&path, cx).unwrap_or_default();
        document.update(cx, |document, cx| {
            let code = source.lines().nth(line.max(1) as usize - 1).unwrap_or("");
            let column = code.len() - code.trim_start().len() + 1;
            document.go_to(line, column as u32, window, cx);
        });
    }

    /// The text of an open file, or of a cell of an open notebook.
    fn text_at(&self, path: &Path, cx: &App) -> Option<String> {
        let document = self.document_at(file_of(path), cx)?;
        let document = document.read(cx);
        match cell_of(path) {
            Some((_, cell)) => {
                let text = document.notebook()?.read(cx).cell_text(cell, cx)?;
                Some(text.to_string())
            }
            None => Some(document.source(cx)),
        }
    }

    pub(super) fn on_debug_panel(
        &mut self,
        _: &Entity<DebugPanel>,
        event: &DebugPanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DebugPanelEvent::Show(path, line) => {
                self.remember_place(cx);
                self.show_line(path.clone(), *line, window, cx);
            }
            DebugPanelEvent::Options(breakpoint) => {
                breakpoint_form::open(self.debugger.clone(), breakpoint.clone(), window, cx);
            }
        }
    }

    /// Shows breakpoints in this document, and moves them with its lines.
    pub(super) fn follow_breakpoints(
        &mut self,
        document: &Entity<Document>,
        cx: &mut Context<Self>,
    ) {
        // The editors of cells come later, see `DocumentEvent::CellEditor`.
        let editor = document.read(cx).editor().cloned();
        // A file that is renamed can get a new editor, with other colors.
        if let Some(editor) = editor.filter(|editor| self.marked.insert(editor.entity_id())) {
            let place = debug_marks::Place::of_file(document);
            coverage::follow(&self.covered, &editor, place.clone(), cx);
            profiler::follow(&self.measured, &editor, place.clone(), cx);
            debug_marks::follow(&self.debugger, &editor, place, cx);
            let place = debug_marks::Place::of_text(document);
            bookmarks::follow(&self.bookmarks, &editor, place, cx);
        }
        self.move_breakpoints(document, cx);
    }

    pub(super) fn move_breakpoints(&self, document: &Entity<Document>, cx: &mut Context<Self>) {
        self.move_coverage(document, cx);
        self.move_profile(document, cx);
        self.move_bookmarks(document, cx);
        let document = document.read(cx);
        if let Some(view) = document.notebook() {
            let (path, view) = (document.path.clone(), view.clone());
            let names = view.read(cx).names();
            return self.debugger.update(cx, |debugger, cx| {
                let paths: Vec<_> = names.iter().map(|(_, name)| path.join(name)).collect();
                debugger.follow_cells(&path, view.entity_id(), names, cx);
                for (index, path) in paths.iter().enumerate() {
                    if debugger.has_breakpoints(path)
                        && let Some(text) = view.read(cx).cell_text(index, cx)
                    {
                        debugger.follow(path, &text, cx);
                    }
                }
            });
        }
        let Some(editor) = document.editor() else {
            return;
        };
        let (path, text) = (document.path.clone(), editor.read(cx).text().clone());
        self.debugger
            .update(cx, |debugger, cx| debugger.follow(&path, &text, cx));
    }

    /// The breakpoint at the cursor, or a new one for it.
    pub(super) fn breakpoint_here(&self, cx: &App) -> Option<Breakpoint> {
        let document = self.active_document()?;
        let document = document.read(cx);
        let path = match document.notebook() {
            Some(view) => view.read(cx).path_of_chosen()?,
            None => document.path_of_code()?.to_owned(),
        };
        let line = document.editor_in_use(cx)?.read(cx).cursor_position().line + 1;
        let known = self.debugger.read(cx).breakpoint(&path, line);
        let new = || Breakpoint::new(&path, line);
        Some(known.cloned().unwrap_or_else(new))
    }

    pub(super) fn run_debug_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let debugger = self.debugger.clone();
        let state = debugger.read(cx).state();
        let step = match command {
            Command::Debug | Command::Continue => Some(Go::On),
            Command::StepOver => Some(Go::Over),
            Command::StepInto => Some(Go::Into),
            Command::StepOut => Some(Go::Out),
            _ => None,
        };
        match command {
            Command::Debug if state.is_none() => {
                debugger.update(cx, |debugger, _| debugger.forget_cursor());
                self.run(Goal::Debug, window, cx);
            }
            Command::DebugPanel if self.side == Some(Side::Debug) => {
                self.side = None;
                self.focus_editor(window, cx);
            }
            Command::DebugPanel => self.show_side(Side::Debug, cx),
            Command::DebugConsole if self.panel == Some(Panel::Console) => {
                self.panel = None;
                self.focus_editor(window, cx);
            }
            Command::DebugConsole => {
                self.show_panel(Panel::Console, cx);
                self.debug_console
                    .update(cx, |console, cx| console.focus(window, cx));
            }
            Command::ToggleBreakpoint | Command::BreakpointOptions | Command::RunToCursor => {
                let Some(place) = self.breakpoint_here(cx) else {
                    return tell("Put the cursor in C or C++ code first.", window, cx);
                };
                match command {
                    Command::ToggleBreakpoint => debugger.update(cx, |debugger, cx| {
                        debugger.toggle_breakpoint(&place.file, place.line, cx);
                    }),
                    Command::BreakpointOptions => {
                        breakpoint_form::open(debugger, place, window, cx);
                    }
                    _ => {
                        debugger.update(cx, |debugger, cx| {
                            debugger.run_until(&place.file, place.line, cx);
                        });
                        if state.is_none() {
                            self.run(Goal::Debug, window, cx);
                        }
                    }
                }
            }
            Command::RemoveBreakpoints => {
                debugger.update(cx, |debugger, cx| debugger.remove_all_breakpoints(cx));
            }
            _ if state.is_none() => {
                tell("Start the program with Debug first.", window, cx);
            }
            Command::PauseProgram => debugger.update(cx, |debugger, cx| debugger.pause(cx)),
            Command::RestartDebug => {
                self.stop(cx);
                if self.last_cells.is_some() {
                    // The cells are only free once the program before is gone.
                    self.debugs_again = self.running_notebook(cx).is_some();
                    if !self.debugs_again {
                        self.debug_last_cells(window, cx);
                    }
                } else if let Some(target) = self.runner.last_target() {
                    self.run_target(target, Goal::Debug, window, cx);
                }
            }
            _ => {
                if let Some(step) = step {
                    debugger.update(cx, |debugger, cx| debugger.go(step, cx));
                }
            }
        }
    }

    /// The buttons over the code while a program is being debugged.
    pub(super) fn render_debug_bar(&self, cx: &App) -> Option<AnyElement> {
        let state = self.debugger.read(cx).state()?;
        let look = look(cx).clone();
        let is_stopped = state == State::Stopped;
        let button = |sign: &str, command: Command, works: bool| {
            command_button(sign, command, cx).when(!works, |button| button.opacity(0.4))
        };
        let go = if is_stopped {
            button("step-forward", Command::Continue, true)
        } else {
            button("pause", Command::PauseProgram, state == State::Running)
        };
        let bar = row()
            .id("debug-bar")
            .occlude()
            .p(u(4.))
            .gap(u(2.))
            .rounded(u(10.))
            .bg(c(look.pop))
            .border_1()
            .border_color(c(look.line))
            .shadow_md()
            .child(go)
            .child(button("redo-dot", Command::StepOver, is_stopped))
            .child(button("arrow-down-to-dot", Command::StepInto, is_stopped))
            .child(button("arrow-up-from-dot", Command::StepOut, is_stopped))
            .child(button("rotate-ccw", Command::RestartDebug, true))
            .child(button("square", Command::Stop, true));
        // Below the tabs, in the middle.
        let place = row()
            .absolute()
            .top(u(44.))
            .left_0()
            .right_0()
            .justify_center();
        Some(place.child(bar).into_any_element())
    }
}

fn explain_missing_debugger(window: &mut Window, cx: &mut App) {
    let detail = if cfg!(windows) {
        "The debugger that belongs to the app is missing. Install Clover Notebook again."
    } else if cfg!(target_os = "macos") {
        "It is part of Apple's Command Line Tools, from version 16 on. Look for an update in System Settings, under General and Software Update."
    } else {
        "Install LLDB with the package manager of your system, for example with “sudo apt install lldb”, then try again."
    };
    let answers = vec![Answer::close("OK").main()];
    ask("No debugger found", detail, answers, window, cx);
}
