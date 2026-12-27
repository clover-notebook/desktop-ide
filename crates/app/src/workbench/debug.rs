//! Debugging: starts the debugger, gives its program a terminal, and shows where
//! it stopped.

use std::collections::BTreeMap;
use std::path::PathBuf;

use clover_debug::breakpoints::Breakpoint;
use clover_debug::lldb;
use clover_debug::session::{Go, Launch};
use clover_run::terminal::Command as Start;
use clover_settings::commands::Command;
use gpui_kit::{prelude::*, *};

use super::run::{Goal, Plan};
use super::{Panel, Side, Workbench};
use crate::ask::{Answer, ask, failed, tell};
use crate::breakpoint_form;
use crate::debug_marks;
use crate::debug_panel::{DebugPanel, DebugPanelEvent};
use crate::debugger::{Debugger, DebuggerEvent, State};
use crate::document::Document;
use crate::look::{c, look, u};
use crate::widgets::{command_button, row};

/// The program that the debugger is about to start.
pub struct Debugged {
    title: String,
    start: Start,
    /// The panel came up by itself once. After that, people decide.
    shown: bool,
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
        let launch = Launch {
            program,
            arguments: plan.arguments,
            folder: plan.place.clone(),
            environment: plan.environment.clone(),
        };
        let environment = plan.environment.into_iter();
        self.debugged = Some(Debugged {
            title: plan.title,
            start: Start {
                folder: plan.place,
                environment: environment
                    .map(|(name, value)| (name.into(), value.into()))
                    .collect(),
                search: plan.compiler.library_folders(),
                input: plan.input,
                ..Start::default()
            },
            shown: false,
        });
        let started = self.debugger.update(cx, |state, cx| {
            state.start(&debugger, &launch, plan.folder, cx)
        });
        if let Err(error) = started {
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
                if path.is_file() {
                    self.show_line(path.clone(), *line, window, cx);
                }
            }
            DebuggerEvent::Values(path) => {
                if let Some(document) = self.document_at(path, cx) {
                    let source = document.read(cx).source(cx);
                    debugger.update(cx, |debugger, cx| debugger.read_beside(&source, cx));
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
                self.debugged = None;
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
        let mut command = debugged.start.clone();
        command.program = program.into();
        command.arguments = rest.iter().map(Into::into).collect();
        let more = environment.iter();
        command
            .environment
            .extend(more.map(|(name, value)| (name.into(), value.into())));
        let title = debugged.title.clone();
        match self.start_program_terminal(title, &command, cx) {
            Ok(()) => {
                self.reveal_terminal(window, cx);
                Ok(None)
            }
            Err(error) => Err(error.message),
        }
    }

    fn show_line(&mut self, path: PathBuf, line: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.open_file(&path, window, cx) else {
            return;
        };
        document.update(cx, |document, cx| {
            let source = document.source(cx);
            let code = source.lines().nth(line.max(1) as usize - 1).unwrap_or("");
            let column = code.len() - code.trim_start().len() + 1;
            document.go_to(line, column as u32, window, cx);
        });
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
        let editor = document.read(cx).editor().map(Entity::entity_id);
        // A file that is renamed can get a new editor, with other colors.
        if editor.is_some_and(|editor| self.marked.insert(editor)) {
            debug_marks::follow(&self.debugger, document, cx);
        }
        self.move_breakpoints(document, cx);
    }

    pub(super) fn move_breakpoints(&self, document: &Entity<Document>, cx: &mut Context<Self>) {
        let document = document.read(cx);
        let Some(editor) = document.editor() else {
            return;
        };
        let (path, text) = (document.path.clone(), editor.read(cx).text().clone());
        self.debugger
            .update(cx, |debugger, cx| debugger.follow(&path, &text, cx));
    }

    /// The breakpoint at the cursor, or a new one for it.
    fn breakpoint_here(&self, cx: &App) -> Option<Breakpoint> {
        let document = self.active_document()?;
        let document = document.read(cx);
        if !matches!(document.language, "c" | "cpp") {
            return None;
        }
        let line = document.editor()?.read(cx).cursor_position().line + 1;
        let known = self.debugger.read(cx).breakpoint(&document.path, line);
        let new = || Breakpoint::new(&document.path, line);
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
                    return tell("Put the cursor in a C or C++ file first.", window, cx);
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
                if let Some(target) = self.runner.last_target() {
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
