//! The program that is being debugged: where it stopped, its values, and the
//! places where it should stop. Everything that shows them asks here.

mod inside;
pub mod machine_view;
pub mod memory_view;
pub mod more_stops;
pub mod recording;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use clover_cells::plan::OUTSIDE_OF_CELLS;
use clover_debug::breakpoints::{Breakpoint, Function};
use clover_debug::followed::Followed;
use clover_debug::inline::{self, Known};
use clover_debug::session::{Ask, Event, Go, Launch, Placed, Session, Stop};
use clover_debug::values::{Frame, Scope, Thread, Variable, without_name};
use clover_words::t;
use gpui_kit::component::input::Rope;
use gpui_kit::{prelude::*, *};

use crate::anchors::{Anchors, Moved};
use crate::notebook::cell_of;
use recording::Recording;

/// Functions of a thread that are listed. A program that calls itself without
/// end has very many.
const MOST_FRAMES: usize = 100;
/// Parts of a variable that are listed at first.
pub const FIRST_PARTS: usize = 100;
/// Parts that are shown under the pointer.
const PARTS_IN_A_HINT: usize = 8;
/// A step is mostly over sooner than this. Emptying the panel for it would flicker.
const SHORT: Duration = Duration::from_millis(250);
const LONGEST_CONSOLE: usize = 1000;

/// macOS wants the person's password before a debugger that isn't Apple's looks into a
/// program. Its window can be behind ours, and until then nothing happens. After this
/// time without a sign of the program, it's most likely waiting for that.
const QUESTION: Option<Duration> = match cfg!(target_os = "macos") {
    true => Some(Duration::from_secs(3)),
    false => None,
};

/// What the names of groups start with, so that they can't be variables.
pub const LOCALS: &str = "locals";
pub const REGISTERS: &str = "Registers";
const WATCH: &str = "watch ";

pub enum DebuggerEvent {
    /// The program wants a terminal to run in.
    Terminal {
        number: i64,
        arguments: Vec<String>,
        environment: BTreeMap<String, String>,
    },
    /// It stopped, or someone chose another function.
    Show(PathBuf, u32),
    /// Someone looks at this line in a recording.
    Mark(PathBuf, u32),
    /// It goes on, and not only for a short step.
    Runs,
    /// There are new values for this file.
    Values(PathBuf),
    Failed(String),
    /// The system may be asking the person whether programs can be debugged.
    MayAsk,
    /// The condition of a breakpoint doesn't work, so the program stopped.
    BadCondition,
    Ended,
    /// Something changed that the next start of the app should know.
    Remember,
}

impl EventEmitter<DebuggerEvent> for Debugger {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Starting,
    Running,
    Stopped,
}

/// Everything about the moment when the program stopped.
pub struct Picture {
    pub stop: Stop,
    pub threads: Vec<Thread>,
    pub thread: i64,
    pub frames: Vec<Frame>,
    pub frame: usize,
    /// Global variables and registers, which are closed at first.
    groups: Vec<Scope>,
    parts: HashMap<String, Parts>,
    watched: Vec<(String, Result<Variable, String>)>,
    changed: HashSet<String>,
    /// Variables that this line is about to give their first value.
    being_made: HashSet<String>,
    /// The cells of a notebook in the order in which they run.
    order: Rc<[PathBuf]>,
    /// Values beside the lines of the open file.
    pub beside: Vec<(u32, String)>,
    /// Values that stop the program when they change.
    pub followed: Vec<Followed>,
}

struct Parts {
    reference: i64,
    variables: Vec<Variable>,
    /// How many were asked for.
    most: usize,
}

/// One line of the list of variables.
pub struct Line {
    /// Its name with those of everything around it, which stays the same when the
    /// program goes on.
    pub path: String,
    pub depth: usize,
    pub content: Content,
}

pub enum Content {
    Group(String, bool),
    Variable {
        /// Its name, with the place only if another one has the same.
        label: String,
        variable: Variable,
        /// Where it is changed, if it can be.
        parent: Option<i64>,
        open: bool,
        changed: bool,
        /// The program hasn't reached it yet, so its value means nothing.
        is_later: bool,
    },
    Problem(String, String),
    /// There are more parts than those that are listed.
    More(String, usize),
}

struct Run {
    session: Rc<Session>,
    state: State,
    picture: Option<Picture>,
    /// What became of the breakpoints, by their file and line.
    placed: HashMap<(PathBuf, u32), Placed>,
    looking: Option<Task<()>>,
    clearing: Option<Task<()>>,
    _listening: Task<()>,
    /// Waits for the time when the system may be asking something. `None` once the
    /// debugger has the program.
    asking: Option<Task<()>>,
    has_joined: bool,
    /// Functions that this program doesn't have.
    missing: HashSet<String>,
    /// Someone wanted to know when a value changes.
    follows: bool,
    /// It ran one instruction, so what is shown is where it is, also without code.
    is_exact: bool,
    /// Someone was told that a condition can't be checked. Once is enough.
    warned: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Said {
    /// By the debugger, or by a breakpoint.
    Debugger(String),
    Question(String),
    Answer(String),
    Problem(String),
}

#[derive(Default)]
pub struct Debugger {
    pub breakpoints: Vec<Breakpoint>,
    pub functions: Vec<Function>,
    pub watches: Vec<String>,
    /// Stop when C++ throws an exception.
    pub at_exceptions: bool,
    /// The open folder. Breakpoints elsewhere come last in the list.
    pub project: Option<PathBuf>,
    /// Where "Run to the cursor" goes. It is forgotten at the next stop.
    until: Option<Breakpoint>,
    /// The folder of the user's own code, which matters more after a crash.
    folder: PathBuf,
    run: Option<Run>,
    /// The cells that are being debugged, if it is a notebook.
    cells: Cells,
    /// Moves the breakpoints with the code.
    anchors: Anchors,
    /// What is open in the list of variables, and how many of its parts show.
    open: HashMap<String, usize>,
    pub console: Vec<Said>,
    /// The line whose number is under the pointer.
    pointed: Option<(PathBuf, u32)>,
    /// Counts starts, so that the last words of an old program don't matter.
    starts: u64,
    pictures: u64,
    stops: u64,
    recording: Recording,
    records_next: bool,
    /// Someone looks at the drawing of the memory.
    draws: bool,
    drawing: Option<Task<()>>,
}

/// What is special when the program is a notebook.
#[derive(Clone)]
pub struct Cells {
    /// What must be true for a breakpoint to count, see `Plan::gate`.
    pub gate: Option<String>,
    /// The cells in the order in which they run.
    pub order: Rc<[PathBuf]>,
    /// Their code.
    pub texts: HashMap<PathBuf, Vec<String>>,
}

impl Default for Cells {
    fn default() -> Self {
        Self {
            gate: None,
            order: Rc::new([]),
            texts: HashMap::new(),
        }
    }
}

impl Debugger {
    /// With what the last start of the app knew.
    pub fn new(
        breakpoints: Vec<Breakpoint>,
        functions: Vec<Function>,
        watches: Vec<String>,
        at_exceptions: bool,
    ) -> Self {
        Self {
            breakpoints,
            functions,
            watches,
            at_exceptions,
            ..Self::default()
        }
    }

    /// Those of the open folder with their places in the list of all, then the others.
    pub fn listed_breakpoints(&self) -> [Vec<(usize, Breakpoint)>; 2] {
        let all = self.breakpoints.iter().cloned().enumerate();
        let (here, elsewhere) = all.partition(|(_, known)| {
            let folder = self.project.as_ref();
            folder.is_none_or(|folder| known.file.starts_with(folder))
        });
        [here, elsewhere]
    }

    pub fn is_active(&self) -> bool {
        self.run.is_some()
    }

    pub fn state(&self) -> Option<State> {
        self.run.as_ref().map(|run| run.state)
    }

    pub fn is_stopped(&self) -> bool {
        self.state() == Some(State::Stopped)
    }

    pub fn picture(&self) -> Option<&Picture> {
        self.run.as_ref()?.picture.as_ref()
    }

    /// The line where the program is, in the function that is shown.
    pub fn here(&self) -> Option<(&Path, u32)> {
        self.marked().or_else(|| self.picture()?.here())
    }

    pub fn status(&self) -> Option<(String, bool)> {
        let run = self.run.as_ref()?;
        Some(match (run.state, &run.picture) {
            (State::Starting, _) => (t("Starting the debugger…").into(), true),
            _ if self.recording.is_going() => (
                t!("Recording step {steps}", steps = self.recording.steps.len()),
                true,
            ),
            (State::Stopped, Some(picture)) => (picture.words(), !picture.stop.is_crash()),
            _ => (t("Debugging").into(), true),
        })
    }

    // Starting and ending.

    pub fn start(
        &mut self,
        debugger: &Path,
        launch: &Launch,
        folder: PathBuf,
        cells: Cells,
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        self.open(folder, cells, false, cx, |on_event| {
            Session::start(debugger, launch, on_event)
        })
    }

    fn open(
        &mut self,
        folder: PathBuf,
        cells: Cells,
        has_joined: bool,
        cx: &mut Context<Self>,
        start: impl FnOnce(Box<dyn Fn(Event) + Send>) -> std::io::Result<Session>,
    ) -> std::io::Result<()> {
        self.run = None;
        self.console.clear();
        self.folder = folder;
        self.recording =
            Recording::new(std::mem::take(&mut self.records_next), cells.texts.clone());
        self.drawing = None;
        self.cells = cells;
        self.starts += 1;
        let number = self.starts;
        let (sender, events) = async_channel::unbounded();
        let session = start(Box::new(move |event| {
            let _ = sender.try_send(event);
        }))?;
        let listening = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let alive = this.update(cx, |this, cx| {
                    if this.starts == number {
                        this.on_event(event, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let asking = QUESTION.map(|time| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(time).await;
                let _ = this.update(cx, |_, cx| cx.emit(DebuggerEvent::MayAsk));
            })
        });
        self.run = Some(Run {
            session: Rc::new(session),
            state: State::Starting,
            picture: None,
            placed: HashMap::new(),
            looking: None,
            clearing: None,
            _listening: listening,
            asking,
            has_joined,
            missing: HashSet::new(),
            follows: false,
            is_exact: false,
            warned: false,
        });
        cx.notify();
        Ok(())
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        let Some(run) = &mut self.run else { return };
        match event {
            Event::Ready => {
                run.asking = None;
                run.session.stop_at_exceptions(self.at_exceptions);
                let mut files: Vec<_> = self.all_places().map(|place| place.file.clone()).collect();
                files.sort();
                files.dedup();
                for file in files {
                    self.send(&file, cx);
                }
                self.send_functions(cx);
                if let Some(run) = &mut self.run {
                    run.session.begin();
                    if run.has_joined {
                        run.state = State::Running;
                    }
                }
            }
            Event::Terminal {
                number,
                arguments,
                environment,
            } => {
                run.state = State::Running;
                cx.emit(DebuggerEvent::Terminal {
                    number,
                    arguments,
                    environment,
                });
            }
            Event::Stopped(stop) => {
                if self.recording.is_going() && self.record(&stop, cx) {
                    return;
                }
                let Some(run) = &mut self.run else { return };
                run.state = State::Stopped;
                run.clearing = None;
                self.stops += 1;
                if let Some(until) = self.until.take() {
                    self.send(&until.file, cx);
                }
                self.look(Some(stop), None, None, cx);
            }
            Event::Continued if self.recording.is_going() => return,
            Event::Continued => self.goes_on(cx),
            Event::Placed(placed) => {
                let known = |known: &Placed| known.id.is_some() && known.id == placed.id;
                if let Some(before) = run.placed.values_mut().find(|before| known(before)) {
                    *before = Placed {
                        line: placed.line.or(before.line),
                        ..placed
                    };
                }
            }
            Event::Said(words) => {
                let words = words.trim_end();
                // The program stops there every time, which looks like a mistake
                // of ours without the reason.
                if words.contains("error evaluating condition") && !run.warned {
                    run.warned = true;
                    cx.emit(DebuggerEvent::BadCondition);
                }
                if !words.is_empty() {
                    self.say(Said::Debugger(words.to_owned()));
                }
            }
            Event::Failed(problem) => {
                self.finish(cx);
                cx.emit(DebuggerEvent::Failed(problem));
            }
            Event::Ended => self.finish(cx),
        }
        cx.notify();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.until = None;
        self.end_recording();
        if self.run.take().is_some() {
            cx.emit(DebuggerEvent::Ended);
        }
        cx.notify();
    }

    /// Ends the program with the debugger.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop_recording();
        self.finish(cx);
    }

    pub fn in_terminal(&self, number: i64, started: Result<Option<u32>, String>) {
        if let Some(run) = &self.run {
            run.session.in_terminal(number, started);
        }
    }

    fn say(&mut self, said: Said) {
        self.console.push(said);
        let more = self.console.len().saturating_sub(LONGEST_CONSOLE);
        self.console.drain(..more);
    }

    // Going on.

    pub fn go(&mut self, how: Go, cx: &mut Context<Self>) {
        let Some(run) = &self.run else { return };
        let Some(picture) = run.picture.as_ref().filter(|_| self.is_stopped()) else {
            return;
        };
        let answer = run.session.go(how, picture.thread);
        if let Some(run) = &mut self.run {
            run.is_exact = false;
        }
        self.goes_on(cx);
        cx.spawn(async move |this, cx| {
            if let Err(problem) = answer.get().await {
                let _ = this.update(cx, |this, cx| {
                    // It didn't move, so everything is as before.
                    if let Some(run) = &mut this.run {
                        run.state = State::Stopped;
                        run.clearing = None;
                        cx.emit(DebuggerEvent::Failed(t!(
                            "The program can't go on: {problem}",
                            problem
                        )));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn goes_on(&mut self, cx: &mut Context<Self>) {
        let Some(run) = &mut self.run else { return };
        run.state = State::Running;
        run.looking = None;
        run.clearing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHORT).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(run) = &mut this.run
                    && run.state == State::Running
                {
                    run.picture = None;
                    cx.emit(DebuggerEvent::Runs);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub fn pause(&self, cx: &mut Context<Self>) {
        let Some(run) = self.run.as_ref() else { return };
        if run.state != State::Running {
            return;
        }
        let session = run.session.clone();
        cx.spawn(async move |_, _| {
            // Any thread does, because all of them stop.
            let threads = session.threads().get().await;
            let first = threads.ok().and_then(|all| Some(all.threads.first()?.id));
            session.pause(first.unwrap_or_default());
        })
        .detach();
    }

    /// Goes on until the program is at this line, or stops before for another
    /// reason.
    pub fn run_until(&mut self, file: &Path, line: u32, cx: &mut Context<Self>) {
        self.until = Some(Breakpoint::new(file, line));
        self.send(file, cx);
        self.go(Go::On, cx);
    }

    /// Makes the next start stop here at first, unless it already has such a place.
    pub fn stop_first_at(&mut self, file: &Path, line: u32) {
        self.until
            .get_or_insert_with(|| Breakpoint::new(file, line));
    }

    /// The next start doesn't end at an old place of the cursor.
    pub fn forget_cursor(&mut self) {
        self.until = None;
        self.records_next = false;
    }

    // Looking at the program.

    /// Asks for everything that shows, and shows it at once when all is there.
    fn look(
        &mut self,
        stop: Option<Stop>,
        thread: Option<i64>,
        frame: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(run) = &mut self.run else { return };
        let before = run.picture.as_ref();
        let Some(stop) = stop.or_else(|| Some(before?.stop.clone())) else {
            return;
        };
        let thread = thread.or(stop.thread_id);
        let moved = frame.is_none();
        let frame = frame.or(run.is_exact.then_some(0));
        let wanted = Wanted {
            thread,
            frame,
            stop,
            open: self.open.clone(),
            watches: self.watches.clone(),
            folder: self.folder.clone(),
            order: self.cells.order.clone(),
            follows: run.follows,
        };
        let session = run.session.clone();
        run.looking = Some(cx.spawn(async move |this, cx| {
            let picture = look(&session, wanted).await;
            let _ = this.update(cx, |this, cx| this.show(picture, moved, cx));
        }));
    }

    fn show(&mut self, mut picture: Picture, moved: bool, cx: &mut Context<Self>) {
        let Some(run) = &mut self.run else { return };
        let place = picture.here().map(|(path, line)| (path.to_owned(), line));
        let is_same = run.picture.as_ref().and_then(Picture::here)
            == place.as_ref().map(|(path, line)| (path.as_path(), *line));
        if let Some(before) = &run.picture {
            picture.changed = picture.changes_since(before);
            if !moved && is_same {
                // Opening something doesn't make the last changes old.
                picture.changed.extend(before.changed.iter().cloned());
            }
        }
        run.picture = Some(picture);
        self.pictures += 1;
        if let Some((path, line)) = place {
            if moved || !is_same {
                cx.emit(DebuggerEvent::Show(path.clone(), line));
            }
            cx.emit(DebuggerEvent::Values(path));
        }
        if self.draws {
            self.draw_stop(!moved, cx);
        }
        cx.notify();
    }

    /// Finds the values to show beside the code, once the file is open.
    pub fn read_beside(&mut self, source: &str, cx: &mut Context<Self>) {
        let picture = self.run.as_mut().and_then(|run| run.picture.as_mut());
        let Some(picture) = picture else { return };
        let Some((_, line)) = picture.here() else {
            return;
        };
        let locals = picture.parts.get(LOCALS);
        let here = source.lines().nth(line as usize - 1).unwrap_or_default();
        picture.being_made = locals
            .iter()
            .flat_map(|locals| &locals.variables)
            .filter(|variable| inline::is_being_made(here, variable.plain_name()))
            .map(|variable| variable.name.clone())
            .collect();
        let known: Vec<_> = locals
            .iter()
            .flat_map(|locals| &locals.variables)
            // An address says nothing there.
            .filter(|variable| variable.shown() != "{…}" && !variable.is_address())
            .map(|variable| Known {
                name: variable.plain_name(),
                value: variable.shown(),
                declared_at: picture.declared_here(variable),
            })
            .collect();
        picture.beside = inline::beside(source, line, &known);
        cx.notify();
    }

    pub fn choose_frame(&mut self, frame: usize, cx: &mut Context<Self>) {
        let thread = self.picture().map(|picture| picture.thread);
        self.look(None, thread, Some(frame), cx);
    }

    pub fn choose_thread(&mut self, thread: i64, cx: &mut Context<Self>) {
        self.look(None, Some(thread), None, cx);
    }

    /// Asks again for the same place, after something changed.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        if let Some(picture) = self.picture().filter(|_| self.is_stopped()) {
            let (thread, frame) = (picture.thread, picture.frame);
            self.look(None, Some(thread), Some(frame), cx);
        }
    }

    /// Opens or closes something in the list of variables.
    pub fn toggle(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.open.remove(path).is_none() {
            self.open.insert(path.to_owned(), FIRST_PARTS);
        }
        self.look_again(cx);
        cx.notify();
    }

    pub fn show_more(&mut self, path: &str, cx: &mut Context<Self>) {
        let shown = self.open.entry(path.to_owned()).or_insert(FIRST_PARTS);
        *shown *= 4;
        self.look_again(cx);
    }

    pub fn change(&self, parent: i64, name: &str, value: &str, cx: &mut Context<Self>) {
        let Some(run) = self.run.as_ref().filter(|_| self.is_stopped()) else {
            return;
        };
        let answer = run.session.change(parent, name, value);
        let name = name.to_owned();
        cx.spawn(async move |this, cx| {
            let answer = answer.get().await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(_) => this.look_again(cx),
                Err(problem) => cx.emit(DebuggerEvent::Failed(t!(
                    "{name} keeps its value: {problem}",
                    name,
                    problem
                ))),
            });
        })
        .detach();
    }

    pub fn watch(&mut self, expression: &str, cx: &mut Context<Self>) {
        let expression = expression.trim();
        if expression.is_empty() || self.watches.iter().any(|known| known == expression) {
            return;
        }
        self.watches.push(expression.to_owned());
        self.look_again(cx);
        cx.emit(DebuggerEvent::Remember);
        cx.notify();
    }

    pub fn forget_watch(&mut self, expression: &str, cx: &mut Context<Self>) {
        self.watches.retain(|known| known != expression);
        self.look_again(cx);
        cx.emit(DebuggerEvent::Remember);
        cx.notify();
    }

    /// A question from the console. LLDB takes expressions and its own commands.
    pub fn ask(&mut self, question: &str, cx: &mut Context<Self>) {
        let question = question.trim();
        if question.is_empty() {
            return;
        }
        self.say(Said::Question(question.to_owned()));
        cx.notify();
        let Some(run) = &self.run else {
            return self.say(Said::Problem(t("No program is being debugged.").into()));
        };
        let frame = run.picture.as_ref().and_then(Picture::frame_id);
        let answer = run.session.evaluate(question, frame, Ask::Console);
        cx.spawn(async move |this, cx| {
            let answer = answer.get().await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(value) => {
                        let words = value.shown();
                        let words = words.trim_end();
                        if !words.is_empty() {
                            this.say(Said::Answer(words.to_owned()));
                        }
                        // It may have changed something.
                        this.look_again(cx);
                    }
                    Err(problem) => this.say(Said::Problem(problem.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The value of an expression for the hint under the pointer, in Markdown.
    pub fn explain(&self, expression: &str, cx: &App) -> Option<Task<Option<String>>> {
        let run = self.run.as_ref().filter(|_| self.is_stopped())?;
        let frame = run.picture.as_ref()?.frame_id()?;
        let (session, expression) = (run.session.clone(), expression.to_owned());
        Some(cx.spawn(async move |_| {
            let answer = session.evaluate(&expression, Some(frame), Ask::Hover);
            let value = answer.get().await.ok()?;
            let shown = value.shown();
            let shown = without_name(&shown);
            let mut words = format!("{expression} = {shown}");
            let has_parts = shown.contains('\n') || shown.starts_with('(');
            if value.variables_reference > 0 && !has_parts {
                let most = PARTS_IN_A_HINT + 1;
                let parts = session.variables(value.variables_reference, most);
                let parts = parts.get().await.ok()?.variables;
                for part in parts.iter().take(PARTS_IN_A_HINT) {
                    words += &format!("\n    {} = {}", part.name, part.shown());
                }
                if parts.len() > PARTS_IN_A_HINT {
                    words += "\n    …";
                }
            }
            Some(format!("```cpp\n{}\n```", words.replace("```", "'''")))
        }))
    }

    // Breakpoints.

    fn all_places(&self) -> impl Iterator<Item = &Breakpoint> {
        // A whole run is recorded without other stops.
        let own = self
            .breakpoints
            .iter()
            .filter(|_| !self.recording.is_going());
        own.chain(&self.until)
    }

    pub fn breakpoint(&self, file: &Path, line: u32) -> Option<&Breakpoint> {
        let mut all = self.breakpoints.iter();
        all.find(|breakpoint| breakpoint.line == line && breakpoint.file == file)
    }

    pub fn pointed(&self) -> Option<(&Path, u32)> {
        let (path, line) = self.pointed.as_ref()?;
        Some((path, *line))
    }

    pub fn point_at(&mut self, place: Option<(PathBuf, u32)>, cx: &mut Context<Self>) {
        self.pointed = place;
        cx.notify();
    }

    /// Why the program won't stop there, if the debugger says so.
    pub fn trouble(&self, breakpoint: &Breakpoint) -> Option<&str> {
        let placed = &self.run.as_ref()?.placed;
        let placed = placed.get(&(breakpoint.file.clone(), breakpoint.line))?;
        (!placed.verified && !breakpoint.off)
            .then_some(t("There is no code of this program at this line."))
    }

    /// Tells the debugger about the breakpoints of a file.
    fn send(&mut self, file: &Path, cx: &mut Context<Self>) {
        let Some(run) = &self.run else { return };
        let here: Vec<_> = self
            .all_places()
            .filter(|breakpoint| breakpoint.file == file && !breakpoint.off)
            .cloned()
            .map(|mut breakpoint| {
                let gate = self.cells.gate.as_ref().filter(|_| cell_of(file).is_some());
                if let Some(gate) = gate {
                    breakpoint.condition = both(gate, &breakpoint.condition);
                }
                breakpoint
            })
            .collect();
        let answer = run.session.stop_in_file(file, here.iter());
        let file = file.to_owned();
        cx.spawn(async move |this, cx| {
            let Ok(answer) = answer.get().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let Some(run) = &mut this.run else { return };
                run.placed.retain(|(known, _), _| *known != file);
                for (breakpoint, placed) in here.iter().zip(answer.breakpoints) {
                    let key = (file.clone(), breakpoint.line);
                    run.placed.insert(key, placed);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn breakpoints_changed(&mut self, file: &Path, cx: &mut Context<Self>) {
        self.breakpoints
            .sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        self.send(file, cx);
        cx.emit(DebuggerEvent::Remember);
        cx.notify();
    }

    pub fn toggle_breakpoint(&mut self, file: &Path, line: u32, cx: &mut Context<Self>) {
        if self.breakpoint(file, line).is_some() {
            self.remove_breakpoint(file, line, cx);
        } else {
            self.breakpoints.push(Breakpoint::new(file, line));
            self.breakpoints_changed(file, cx);
        }
    }

    pub fn remove_breakpoint(&mut self, file: &Path, line: u32, cx: &mut Context<Self>) {
        self.breakpoints
            .retain(|known| known.line != line || known.file != file);
        self.breakpoints_changed(file, cx);
    }

    /// Adds it, or replaces the one at its place.
    pub fn put_breakpoint(&mut self, breakpoint: Breakpoint, cx: &mut Context<Self>) {
        let file = breakpoint.file.clone();
        self.breakpoints
            .retain(|known| known.line != breakpoint.line || known.file != file);
        self.breakpoints.push(breakpoint);
        self.breakpoints_changed(&file, cx);
    }

    pub fn remove_all_breakpoints(&mut self, cx: &mut Context<Self>) {
        if !self.functions.is_empty() {
            self.functions.clear();
            self.functions_changed(cx);
        }
        let mut files: Vec<_> = self.breakpoints.drain(..).map(|known| known.file).collect();
        files.dedup();
        for file in files {
            self.breakpoints_changed(&file, cx);
        }
    }

    pub fn set_exceptions(&mut self, on: bool, cx: &mut Context<Self>) {
        self.at_exceptions = on;
        if let Some(run) = &self.run {
            run.session.stop_at_exceptions(on);
        }
        cx.emit(DebuggerEvent::Remember);
        cx.notify();
    }

    /// Moves the breakpoints of an open file with its lines.
    pub fn follow(&mut self, file: &Path, text: &Rope, cx: &mut Context<Self>) {
        self.recorded_text_changed(file);
        match self.anchors.follow(&mut self.breakpoints, file, text) {
            Moved::Nothing => return,
            Moved::Lines => {}
            Moved::Marks => {
                cx.emit(DebuggerEvent::Remember);
                cx.notify();
            }
        }
        let picture = self.run.as_mut().and_then(|run| run.picture.as_mut());
        if let Some(picture) = picture {
            picture.beside.clear();
        }
    }

    /// Moves breakpoints with the cells of an open notebook, see `Anchors`.
    pub fn follow_cells(
        &mut self,
        notebook: &Path,
        view: EntityId,
        cells: Vec<(u64, String)>,
        cx: &mut Context<Self>,
    ) {
        let all = &mut self.breakpoints;
        if self.anchors.follow_cells(all, notebook, view, cells) {
            all.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
            cx.emit(DebuggerEvent::Remember);
            cx.notify();
        }
    }

    /// Whether any place of this file is in the list.
    pub fn has_breakpoints(&self, file: &Path) -> bool {
        self.breakpoints.iter().any(|known| known.file == file)
    }

    /// A file or a folder has another place now.
    pub fn moved(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        if self.anchors.moved(&mut self.breakpoints, from, to) {
            cx.emit(DebuggerEvent::Remember);
            cx.notify();
        }
    }

    pub fn deleted(&mut self, path: &Path, cx: &mut Context<Self>) {
        let before = self.breakpoints.len();
        self.breakpoints
            .retain(|breakpoint| !breakpoint.file.starts_with(path));
        if self.breakpoints.len() != before {
            cx.emit(DebuggerEvent::Remember);
            cx.notify();
        }
    }
}

/// What to ask about a program that stopped.
struct Wanted {
    stop: Stop,
    thread: Option<i64>,
    /// Without one it is the function where something happened.
    frame: Option<usize>,
    open: HashMap<String, usize>,
    watches: Vec<String>,
    folder: PathBuf,
    order: Rc<[PathBuf]>,
    follows: bool,
}

async fn look(session: &Session, wanted: Wanted) -> Picture {
    let threads = session.threads().get().await;
    let threads = threads.map(|answer| answer.threads).unwrap_or_default();
    let first = threads.first().map(|thread| thread.id);
    let thread = wanted.thread.or(first).unwrap_or_default();
    let frames = session.frames(thread, MOST_FRAMES).get().await;
    let frames = frames.map(|answer| answer.stack_frames).unwrap_or_default();
    let reason = wanted.stop.reason.as_str();
    let is_step = matches!(reason, "step" | "breakpoint" | "function breakpoint")
        && wanted.stop.changed().is_none();
    let frame = wanted
        .frame
        .unwrap_or_else(|| interesting(&frames, &wanted.folder, is_step));
    let mut picture = Picture {
        stop: wanted.stop,
        threads,
        thread,
        frame: frame.min(frames.len().saturating_sub(1)),
        frames,
        groups: Vec::new(),
        parts: HashMap::new(),
        watched: Vec::new(),
        changed: HashSet::new(),
        being_made: HashSet::new(),
        order: wanted.order,
        beside: Vec::new(),
        followed: Vec::new(),
    };
    if wanted.follows {
        picture.followed = more_stops::followed(session).await.unwrap_or_default();
    }
    let Some(id) = picture.frame_id() else {
        return picture;
    };
    let scopes = session.scopes(id).get().await;
    let mut todo = Vec::new();
    for scope in scopes.map(|answer| answer.scopes).unwrap_or_default() {
        if scope.is_local() {
            todo.push((
                LOCALS.to_owned(),
                scope.variables_reference,
                FIRST_PARTS * 4,
            ));
        } else {
            if let Some(&most) = wanted.open.get(&scope.name) {
                todo.push((scope.name.clone(), scope.variables_reference, most));
            }
            picture.groups.push(scope);
        }
    }
    for expression in wanted.watches {
        let answer = session.evaluate(&expression, Some(id), Ask::Watch);
        let answer = answer.get().await;
        let path = format!("{WATCH}{expression}");
        let watched = match answer {
            Ok(value) => {
                let variable = Variable::of(&expression, value);
                if let Some(&most) = wanted.open.get(&path)
                    && variable.has_parts()
                {
                    todo.push((path, variable.variables_reference, most));
                }
                Ok(variable)
            }
            Err(problem) => {
                let words = problem.to_string();
                Err(words.lines().next().unwrap_or_default().to_owned())
            }
        };
        picture.watched.push((expression, watched));
    }
    while let Some((path, reference, most)) = todo.pop() {
        // One more tells whether there are more.
        let answer = session.variables(reference, most + 1).get().await;
        let mut variables = answer.map(|answer| answer.variables).unwrap_or_default();
        if path == LOCALS {
            // The arguments of `main`, which a notebook doesn't show.
            variables.retain(|variable| {
                let file = variable.declared_in().and_then(Path::file_name);
                file.is_none_or(|name| name != OUTSIDE_OF_CELLS)
            });
            if !picture.order.is_empty() {
                keep_innermost(&mut variables);
            }
            for variable in variables.iter_mut().filter(|one| one.is_reference()) {
                // Its name alone gives the address again.
                let itself = format!("*&{}", variable.plain_name());
                let answer = session.evaluate(&itself, Some(id), Ask::Watch);
                if let Ok(value) = answer.get().await {
                    variable.follow(value);
                }
            }
        }
        for variable in variables.iter().take(most).filter(|one| one.has_parts()) {
            let inner = inside(&path, &variable.name);
            if let Some(&most) = wanted.open.get(&inner) {
                todo.push((inner, variable.variables_reference, most));
            }
        }
        let parts = Parts {
            reference,
            variables,
            most,
        };
        picture.parts.insert(path, parts);
    }
    picture
}

/// A cell that ran again made its variables again, and hides those from before.
fn keep_innermost(variables: &mut Vec<Variable>) {
    let mut seen = HashSet::new();
    variables.reverse();
    variables.retain(|variable| seen.insert(variable.plain_name().to_owned()));
    variables.reverse();
}

/// Both must be true.
fn both(gate: &str, condition: &str) -> String {
    if condition.is_empty() {
        gate.to_owned()
    } else {
        format!("({gate}) && ({condition})")
    }
}

/// The function to show first. After a crash inside of the C library that is the
/// function of the user's own code that called it.
fn interesting(frames: &[Frame], folder: &Path, is_step: bool) -> usize {
    let has_code = |frame: &Frame| frame.place().is_some_and(|(path, _)| has_text(path));
    if is_step && frames.first().is_some_and(has_code) {
        return 0;
    }
    let is_own = |frame: &Frame| {
        has_code(frame)
            && frame
                .place()
                .is_some_and(|(path, _)| path.starts_with(folder))
    };
    let own = frames.iter().position(is_own);
    own.or_else(|| frames.iter().position(has_code))
        .unwrap_or_default()
}

/// Whether the app can show it. A notebook without a place isn't on the disk yet.
pub fn has_text(path: &Path) -> bool {
    cell_of(path).is_some() || path.is_file()
}

fn inside(path: &str, name: &str) -> String {
    format!("{path}\n{name}")
}

impl Picture {
    pub fn frame_id(&self) -> Option<i64> {
        self.frames.get(self.frame).map(|frame| frame.id)
    }

    fn here(&self) -> Option<(&Path, u32)> {
        self.frames.get(self.frame)?.place()
    }

    /// The line that declares a variable, in the file that is shown. In a notebook,
    /// other cells come before all of its lines or after them.
    fn declared_here(&self, variable: &Variable) -> Option<u32> {
        let line = variable.declared_at()?;
        let place = |path: &Path| self.order.iter().rposition(|step| step == path);
        let declared = variable.declared_in().and_then(place);
        let here = self.here().and_then(|(path, _)| place(path));
        Some(match declared.zip(here) {
            Some((declared, here)) if declared < here => 0,
            Some((declared, here)) if declared > here => u32::MAX,
            _ => line,
        })
    }

    /// The variables that show, one line each.
    pub fn variables(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        self.add_parts(LOCALS, 0, &mut lines);
        for group in &self.groups {
            let open = self.parts.contains_key(&group.name);
            // A program without global variables needs no empty group.
            let label = match group.name.as_str() {
                "Globals" => t("Global variables"),
                "Registers" => t("Registers"),
                other => other,
            };
            lines.push(Line {
                path: group.name.clone(),
                depth: 0,
                content: Content::Group(label.to_owned(), open),
            });
            self.add_parts(&group.name, 1, &mut lines);
        }
        lines
    }

    pub fn watched(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for (expression, answer) in &self.watched {
            let path = format!("{WATCH}{expression}");
            let content = match answer {
                Ok(variable) => Content::Variable {
                    label: expression.clone(),
                    variable: variable.clone(),
                    parent: None,
                    open: self.parts.contains_key(&path),
                    is_later: false,
                    changed: self.changed.contains(&path),
                },
                Err(problem) => Content::Problem(expression.clone(), problem.clone()),
            };
            lines.push(Line {
                path: path.clone(),
                depth: 0,
                content,
            });
            self.add_parts(&path, 1, &mut lines);
        }
        lines
    }

    fn add_parts(&self, path: &str, depth: usize, lines: &mut Vec<Line>) {
        let Some(parts) = self.parts.get(path) else {
            return;
        };
        let line = self.here().map_or(u32::MAX, |(_, line)| line);
        for variable in parts.variables.iter().take(parts.most) {
            let declared = self.declared_here(variable).filter(|_| path == LOCALS);
            let name = variable.plain_name();
            // Most have no other name, and there can be thousands of them.
            let is_only = name.len() == variable.name.len() || {
                let same = |other: &&Variable| other.plain_name() == name;
                parts.variables.iter().filter(same).nth(1).is_none()
            };
            let inner = inside(path, &variable.name);
            lines.push(Line {
                path: inner.clone(),
                depth,
                content: Content::Variable {
                    label: if is_only { name } else { &variable.name }.to_owned(),
                    variable: variable.clone(),
                    parent: Some(parts.reference),
                    open: self.parts.contains_key(&inner),
                    is_later: declared.is_some_and(|declared| {
                        declared > line
                            || declared == line && self.being_made.contains(&variable.name)
                    }),
                    changed: self.changed.contains(&inner),
                },
            });
            self.add_parts(&inner, depth + 1, lines);
        }
        if parts.variables.len() > parts.most {
            lines.push(Line {
                path: inside(path, ""),
                depth,
                content: Content::More(path.to_owned(), parts.most),
            });
        }
    }

    fn values(&self) -> HashMap<String, &str> {
        let parts = self.parts.iter().flat_map(|(path, parts)| {
            let variables = parts.variables.iter();
            variables.map(|variable| (inside(path, &variable.name), variable.value.as_str()))
        });
        let watched = self.watched.iter().filter_map(|(expression, answer)| {
            let value = answer.as_ref().ok()?.value.as_str();
            Some((format!("{WATCH}{expression}"), value))
        });
        parts.chain(watched).collect()
    }

    /// Which values are different since the last stop in the same function.
    fn changes_since(&self, before: &Self) -> HashSet<String> {
        let name = |picture: &Self| {
            let frame = picture.frames.get(picture.frame);
            frame.map(|frame| frame.name.clone())
        };
        if name(self) != name(before) {
            return HashSet::new();
        }
        let before = before.values();
        self.values()
            .into_iter()
            .filter(|(path, value)| before.get(path).is_some_and(|before| before != value))
            .map(|(path, _)| path)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use serde_json::json;

    use super::*;

    fn frame(name: &str, path: &Path, line: u32) -> Frame {
        let source = json!({ "path": path });
        let frame = json!({ "id": 1, "name": name, "source": source, "line": line });
        serde_json::from_value(frame).unwrap()
    }

    fn variable(name: &str, value: &str, line: u32) -> Variable {
        let place = json!({ "declaration": { "line": line } });
        let variable =
            json!({ "name": name, "value": value, "type": "int", "$__lldb_extensions": place });
        serde_json::from_value(variable).unwrap()
    }

    fn picture(function: &str, line: u32, variables: Vec<Variable>) -> Picture {
        let parts = Parts {
            reference: 1,
            variables,
            most: 2,
        };
        Picture {
            stop: Stop::default(),
            threads: Vec::new(),
            thread: 1,
            frames: vec![frame(function, Path::new("/project/main.c"), line)],
            frame: 0,
            groups: Vec::new(),
            parts: HashMap::from([(LOCALS.to_owned(), parts)]),
            watched: Vec::new(),
            changed: HashSet::new(),
            being_made: HashSet::new(),
            order: Rc::new([]),
            beside: Vec::new(),
            followed: Vec::new(),
        }
    }

    #[test]
    fn breakpoints_of_other_folders_come_last() {
        let files = ["/b/other.c", "/a/one.c", "/a/two.c"];
        let all = files.map(|file| Breakpoint::new(Path::new(file), 1));
        let mut debugger = Debugger::new(all.to_vec(), Vec::new(), Vec::new(), false);
        let places = |debugger: &Debugger| {
            let lists = debugger.listed_breakpoints();
            lists.map(|list| list.iter().map(|(place, _)| *place).collect::<Vec<_>>())
        };
        assert_eq!(places(&debugger), [vec![0, 1, 2], vec![]]);
        debugger.project = Some("/a".into());
        assert_eq!(places(&debugger), [vec![1, 2], vec![0]]);
    }

    #[test]
    fn a_crash_shows_the_own_code_that_led_to_it() {
        let folder = tempfile::tempdir().unwrap();
        let (own, other) = (folder.path().join("own"), folder.path().join("system.c"));
        std::fs::create_dir(&own).unwrap();
        let main = own.join("main.c");
        std::fs::write(&main, "").unwrap();
        std::fs::write(&other, "").unwrap();
        let missing = Path::new("/build/libc/strlen.c");
        let frames = [
            frame("strlen", missing, 5),
            frame("helper", &other, 5),
            frame("main", &main, 5),
        ];
        assert_eq!(interesting(&frames, &own, false), 2);
        // A step into such a function was asked for.
        assert_eq!(interesting(&frames[1..], &own, true), 0);
        assert_eq!(interesting(&frames[..1], &own, false), 0);
    }

    #[test]
    fn a_cell_that_ran_twice_shows_its_variables_once() {
        let mut all = vec![
            variable("a @ cell-2.c:1", "1", 1),
            variable("b", "2", 2),
            variable("a @ cell-2.c:1", "3", 1),
        ];
        let label = |lines: Vec<Line>| {
            lines.into_iter().find_map(|line| match line.content {
                Content::Variable { label, .. } => Some(label),
                _ => None,
            })
        };
        let twice = picture("main", 5, all.clone()).variables();
        assert_eq!(label(twice).unwrap(), "a @ cell-2.c:1");
        keep_innermost(&mut all);
        assert_eq!(
            all.iter().map(Variable::shown).collect::<Vec<_>>(),
            ["2", "3"]
        );
        let once = picture("main", 5, all.split_off(1)).variables();
        assert_eq!(label(once).unwrap(), "a");
    }

    #[test]
    fn variables_of_later_cells_mean_nothing_yet() {
        let cells = ["cell-3.c", "cell-1.c", "cell-2.c"];
        let cells = cells.map(|cell| Path::new("/a/notes.ccnb").join(cell));
        let of = |cell: usize| {
            let place = json!({ "declaration": { "line": 4, "path": cells[cell] } });
            let variable = json!({ "name": "a", "$__lldb_extensions": place });
            serde_json::from_value::<Variable>(variable).unwrap()
        };
        let mut picture = picture("main", 5, Vec::new());
        picture.order = cells.to_vec().into();
        picture.frames = vec![frame("main", &cells[1], 2)];
        let found = [0, 1, 2].map(|cell| picture.declared_here(&of(cell)));
        assert_eq!(found, [Some(0), Some(4), Some(u32::MAX)]);
    }

    #[test]
    fn marks_what_changed_in_the_same_function() {
        let before = picture(
            "main",
            5,
            vec![variable("a", "1", 1), variable("b", "2", 2)],
        );
        let after = picture(
            "main",
            6,
            vec![variable("a", "1", 1), variable("b", "3", 2)],
        );
        let changed = after.changes_since(&before);
        assert_eq!(changed, HashSet::from([inside(LOCALS, "b")]));
        let elsewhere = picture("other", 6, vec![variable("b", "4", 2)]);
        assert!(elsewhere.changes_since(&before).is_empty());
    }

    #[test]
    fn lists_variables_that_mean_something_and_offers_more() {
        let all = vec![
            variable("a", "1", 1),
            variable("later", "-7", 9),
            variable("c", "3", 1),
        ];
        let lines = picture("main", 5, all).variables();
        let later: Vec<_> = lines
            .iter()
            .filter_map(|line| match &line.content {
                Content::Variable { is_later, .. } => Some(*is_later),
                _ => None,
            })
            .collect();
        assert_eq!(later, [false, true]);
        assert!(matches!(lines.last().unwrap().content, Content::More(_, 2)));
    }
}
