//! Debugging: starts the debugger, gives its program a terminal, and shows where
//! it stopped.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_debug::breakpoints::{Breakpoint, Function};
use clover_debug::running::{self, Running};
use clover_debug::session::{Go, Launch};
use clover_debug::{expression, lldb};
use clover_run::terminal::Command as Start;
use clover_settings::commands::Command;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::wsl::Wsl;
use clover_words::t;
use gpui_kit::component::RopeExt;
use gpui_kit::{prelude::*, *};

use super::notebook::Started;
use super::run::{Goal, Plan};
use super::{Panel, Side, Workbench};
use crate::ask::{Answer, ask, ask_words, failed, tell, warn};
use crate::bookmarks;
use crate::breakpoint_form;
use crate::coverage;
use crate::debug_marks;
use crate::debug_panel::{DebugPanel, DebugPanelEvent};
use crate::debugger::{Cells, Debugger, DebuggerEvent, State, has_text};
use crate::document::Document;
use crate::look::{c, look, u};
use crate::notebook::{cell_of, file_of};
use crate::palette::Mode;
use crate::places;
use crate::profiler;
use crate::sticky;
use crate::terminal_view::Purpose;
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
    /// It ran before, and has its own place for that. This is its name.
    Elsewhere(String),
}

impl Workbench {
    pub(super) fn start_debugging(
        &mut self,
        program: PathBuf,
        mut plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(debugger) = lldb::find(&plan.compiler) else {
            return explain_missing_debugger(plan.compiler.linux(), window, cx);
        };
        plan.draw();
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
            failed(t!("The debugger can't start: {error}", error), window, cx);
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
            return explain_missing_debugger(plan.compiler.linux(), window, cx);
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
            texts: order
                .iter()
                .filter_map(|path| {
                    let (_, cell) = cell_of(path)?;
                    let text = view.read(cx).cell_text(cell, cx)?.to_string();
                    Some((path.clone(), text.lines().map(str::to_owned).collect()))
                })
                .collect(),
        };
        // Without a breakpoint the program would be over before anyone sees it.
        let first = started.first.filter(|_| {
            let breakpoints = &self.debugger.read(cx).breakpoints;
            let mut own = breakpoints.iter().filter(|known| !known.off);
            // A recording doesn't stop at them.
            self.debugger.read(cx).records_next() || !own.any(|known| order.contains(&known.file))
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
            failed(t!("The debugger can't start: {error}", error), window, cx);
        }
    }

    /// Lists the programs that run on this computer.
    fn choose_running(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder.clone().unwrap_or_default();
        // The programs that we built are in our cache.
        let folders = [folder, places::cache().join("build")];
        let list = cx
            .background_executor()
            .spawn(async move { running::list(&folders) });
        cx.spawn_in(window, async move |this, cx| {
            let list = list.await;
            let _ = this.update_in(cx, |this, window, cx| match list {
                Ok(list) => this.open_palette(Mode::Programs(list), window, cx),
                Err(why) => failed(t!("Programs can't be listed: {why}", why), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn join_program(
        &mut self,
        program: &Running,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.debugger.read(cx).is_active() {
            return tell(t("Stop debugging the other program first."), window, cx);
        }
        // The list has no programs of WSL, so another debugger looks into these.
        let compiler = self.compiler(cx).filter(|it| it.wsl.is_none());
        let compiler = compiler.or_else(|| {
            let mut all = self.runner.compilers.iter().flatten();
            all.find(|it| it.wsl.is_none() && !it.boxed)
        });
        if let Some(why) = compiler.and_then(Compiler::problem_with_debugging) {
            return tell(why, window, cx);
        }
        let Some(debugger) = compiler.and_then(lldb::find) else {
            return explain_missing_debugger(None, window, cx);
        };
        self.debugged = Some(Debugged {
            program: Program::Elsewhere(program.name.clone()),
            shown: false,
        });
        let folder = self.folder.clone().unwrap_or_default();
        let joined = self
            .debugger
            .update(cx, |state, cx| state.join(&debugger, program, folder, cx));
        match joined {
            Ok(()) => {
                self.show_side(Side::Debug, cx);
                let words = t(
                    "The debugger looks into {}. Pause it, or wait for a breakpoint. When you stop debugging, the program goes on.",
                );
                tell(words.replace("{}", &program.name), window, cx);
            }
            Err(error) => failed(t!("The debugger can't start: {error}", error), window, cx),
        }
    }

    /// The value under the cursor stops the program from now on when it changes.
    fn stop_at_change_here(&self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self
            .active_document()
            .and_then(|document| document.read(cx).editor_in_use(cx));
        let name = editor.and_then(|editor| {
            let editor = editor.read(cx);
            let (text, place) = (editor.text(), editor.cursor_position());
            let line = text.slice_line(place.line as usize).to_string();
            let column = editor.cursor() - text.line_start_offset(place.line as usize);
            expression::at(&line, column).map(str::to_owned)
        });
        match name.filter(|_| self.debugger.read(cx).is_stopped()) {
            Some(name) => self
                .debugger
                .update(cx, |debugger, cx| debugger.stop_at_change(&name, cx)),
            None => tell(
                t(
                    "Pause the program first, and put the cursor on a variable that the function knows.",
                ),
                window,
                cx,
            ),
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
            DebuggerEvent::Mark(path, line) => self.mark_recorded(path, *line, window, cx),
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
            DebuggerEvent::Failed(problem) => {
                let program = self.debugged.as_ref().map(|debugged| &debugged.program);
                let words = match program {
                    Some(Program::Elsewhere(name)) if !debugger.read(cx).is_active() => {
                        cant_join(name, problem)
                    }
                    _ if was_not_allowed(problem) => t(
                        "macOS didn’t let the debugger look into the program. Start it again and enter the password of an administrator of this Mac.",
                    )
                    .to_owned(),
                    _ => problem.clone(),
                };
                failed(words, window, cx);
            }
            DebuggerEvent::MayAsk => warn(
                t(
                    "macOS may be asking for your password now, so that programs can be debugged. \
                     Its window can be behind this one.",
                ),
                window,
                cx,
            ),
            DebuggerEvent::BadCondition => failed(
                t(
                    "The condition of a breakpoint can't be checked, so the program stopped there. \
                 The debug console says why.",
                ),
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
                self.session.stop_functions = debugger.functions.clone();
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
            return Err(t("no program is being debugged").into());
        };
        let (title, start) = match &debugged.program {
            Program::Terminal(title, start) => (title.clone(), start),
            Program::Elsewhere(_) => return Err(t("it runs already").into()),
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
        match self.start_named_terminal(title, Purpose::Program, &command, cx) {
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
            DebugPanelEvent::Memory(place) => {
                self.show_below_code(Panel::Memory, cx);
                self.memory
                    .update(cx, |memory, cx| memory.show(place, window, cx));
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
            debug_marks::follow(&self.debugger, &editor, place.clone(), cx);
            self.follow_test_signs(document, &editor, place, cx);
            if let Some(language) = document.read(cx).language_with_braces() {
                let lines = sticky::follow(&editor, language, cx);
                self.sticky.insert(document.entity_id(), lines);
            }
            let place = debug_marks::Place::of_text(document);
            bookmarks::follow(&self.bookmarks, &editor, place, cx);
        }
        self.move_breakpoints(document, cx);
    }

    pub(super) fn move_breakpoints(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        self.move_coverage(document, cx);
        self.move_profile(document, cx);
        self.move_numbers(document, cx);
        self.move_bookmarks(document, cx);
        self.move_deeper_mistakes(document, cx);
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

    fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        self.focus_editor(window, cx);
    }

    fn show_below_code(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.below_code.insert(panel);
        self.show_panel(panel, cx);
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
            Command::Record if state.is_some() => {
                tell(t("Stop debugging the other program first."), window, cx);
            }
            Command::Record => self.record_run(window, cx),
            Command::Drawing => self.show_drawing(window, cx),
            Command::DebugPanel if self.side == Some(Side::Debug) => {
                self.side = None;
                self.focus_editor(window, cx);
            }
            Command::DebugPanel => self.show_side(Side::Debug, cx),
            Command::DebugConsole if self.panel == Some(Panel::Console) => {
                self.close_panel(window, cx);
            }
            Command::DebugConsole => {
                self.show_panel(Panel::Console, cx);
                self.debug_console
                    .update(cx, |console, cx| console.focus(window, cx));
            }
            Command::Memory if self.panel == Some(Panel::Memory) => self.close_panel(window, cx),
            Command::Memory => {
                self.show_below_code(Panel::Memory, cx);
                self.memory
                    .update(cx, |memory, cx| memory.focus(window, cx));
            }
            Command::MachineCode if self.panel == Some(Panel::Machine) => {
                self.close_panel(window, cx);
            }
            Command::MachineCode => self.show_below_code(Panel::Machine, cx),
            Command::ToggleBreakpoint | Command::BreakpointOptions | Command::RunToCursor => {
                let Some(place) = self.breakpoint_here(cx) else {
                    return tell(t("Put the cursor in C or C++ code first."), window, cx);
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
            Command::JoinProgram => self.choose_running(window, cx),
            Command::StopInFunction => ask_function(debugger, window, cx),
            Command::StopAtChange => self.stop_at_change_here(window, cx),
            Command::RemoveBreakpoints => {
                debugger.update(cx, |debugger, cx| debugger.remove_all_breakpoints(cx));
            }
            _ if state.is_none() => {
                tell(t("Start the program with Debug first."), window, cx);
            }
            Command::PauseProgram => debugger.update(cx, |debugger, cx| debugger.pause(cx)),
            Command::StepInstruction | Command::StepIntoInstruction => {
                let over = command == Command::StepInstruction;
                debugger.update(cx, |debugger, cx| debugger.go_one(over, cx));
            }
            Command::RestartDebug if debugger.read(cx).has_joined() => {
                tell(
                    t("This program was started outside of the app, so start it again there."),
                    window,
                    cx,
                );
            }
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
            .bg(look.floating())
            .border_1()
            .border_color(c(look.line))
            .shadow_md()
            .child(go)
            .child(button("redo-dot", Command::StepOver, is_stopped))
            .child(button("arrow-down-to-dot", Command::StepInto, is_stopped))
            .child(button("arrow-up-from-dot", Command::StepOut, is_stopped))
            .child(button("rotate-ccw", Command::RestartDebug, true))
            .child(button("square", Command::Stop, true));
        // Below the tabs, in the middle, but not over the steps of a drawing.
        let drawing = match self.panes.len() {
            2 => self.place_of_drawing().map(|(pane, ..)| pane),
            _ => None,
        };
        let place = row()
            .absolute()
            .top(u(44.))
            .left(relative(if drawing == Some(0) { 0.5 } else { 0. }))
            .right(relative(if drawing == Some(1) { 0.5 } else { 0. }))
            .justify_center();
        Some(place.child(bar).into_any_element())
    }
}

/// The program stops whenever something calls the function.
pub fn ask_function(debugger: Entity<Debugger>, window: &mut Window, cx: &mut App) {
    ask_words(
        t("Stop in a function"),
        t(
            "The program stops whenever something calls it. Functions of libraries work too, such as malloc.",
        ),
        String::new(),
        t("Add"),
        move |name, _, cx| {
            // Some people write it as a call.
            let name = name.trim().trim_end_matches("()").trim().to_owned();
            if !name.is_empty() {
                let function = Function { name, off: false };
                debugger.update(cx, |debugger, cx| debugger.put_function(function, cx));
            }
        },
        window,
        cx,
    );
}

/// Someone closed the question of macOS, or typed a wrong password. LLDB then only
/// advises to look through the messages of the system.
fn was_not_allowed(problem: &str) -> bool {
    cfg!(target_os = "macos") && problem.contains("Not allowed to attach")
}

fn cant_join(name: &str, problem: &str) -> String {
    let why = if cfg!(target_os = "linux") {
        t(
            " Many Linux systems only allow it for programs that the debugger started itself. “sudo sysctl kernel.yama.ptrace_scope=0” allows it until the next start of the computer.",
        )
    } else if cfg!(target_os = "macos") {
        t(" macOS only allows it for programs that you built yourself.")
    } else {
        t(" Programs that run as administrator can't be joined.")
    };
    let problem = problem.trim_end_matches('.');
    t!(
        "The debugger can't look into {name}: {problem}.{why}",
        name,
        problem,
        why
    )
}

fn explain_missing_debugger(linux: Option<Wsl>, window: &mut Window, cx: &mut App) {
    let missing;
    let detail = if let Some(linux) = linux {
        missing = t!(
            "{name} is missing in {linux}. Install it there first, such as with {command}",
            name = "LLDB",
            linux = linux.distribution,
            command = "sudo apt install lldb"
        );
        &missing
    } else if cfg!(not(target_os = "linux")) {
        t("The debugger that belongs to the app is missing. Install Clover Notebook again.")
    } else {
        t(
            "Install LLDB with the package manager of your system, for example with “sudo apt install lldb”, then try again.",
        )
    };
    let answers = vec![Answer::close("OK").main()];
    ask(t("No debugger found"), detail, answers, window, cx);
}
