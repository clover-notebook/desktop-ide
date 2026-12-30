//! One run of a program under the debugger.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use clover_toolchain::process;
use clover_toolchain::wsl::{self, Wsl};
use clover_wire::{read, write};
use clover_words::t;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value as Json, json};

use crate::breakpoints::Breakpoint;
use crate::values::{Frame, Scope, Thread, Value, Variable};

/// How long the debugger may take to end the program and itself.
const PATIENCE: Duration = Duration::from_secs(3);

/// The program to look at.
#[derive(Clone, Debug, Default)]
pub struct Launch {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub folder: PathBuf,
    pub environment: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The debugger wants to hear where to stop. The program starts once
    /// [`Session::begin`] was called.
    Ready,
    /// The program needs a terminal. The number belongs into the answer.
    Terminal {
        number: i64,
        arguments: Vec<String>,
        environment: BTreeMap<String, String>,
    },
    Stopped(Stop),
    /// It runs again.
    Continued,
    /// It found out more about a place to stop.
    Placed(Placed),
    /// Something that the debugger or a message of a breakpoint says.
    Said(String),
    /// The program can't be started or looked at, and why.
    Failed(String),
    /// The program ended, or the debugger let go of it.
    Ended,
}

/// Why and where it stopped.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stop {
    pub reason: String,
    pub description: String,
    pub text: String,
    pub thread_id: Option<i64>,
}

/// Someone or something asked for a pause, in the words of Windows.
const BREAK: &str = "0x80000003";

impl Stop {
    /// To pause a program, Windows starts one more thread in it, which only stops. That
    /// one says nothing about the program, so this shows the thread that was `asked`.
    fn after_pause(self, asked: Option<i64>) -> Self {
        match asked {
            Some(thread) if self.description.contains(BREAK) => Self {
                reason: "pause".into(),
                // No thread has this number, so it isn't known which one was meant.
                thread_id: Some(thread)
                    .filter(|thread| *thread != 0)
                    .or(self.thread_id),
                ..Self::default()
            },
            _ => self,
        }
    }

    /// In words that say what happened.
    pub fn words(&self) -> String {
        let detail = format!("{} {}", self.description, self.text);
        let crash = [
            ("SIGSEGV", t("It used memory that isn't its own")),
            ("EXC_BAD_ACCESS", t("It used memory that isn't its own")),
            ("0xc0000005", t("It used memory that isn't its own")),
            (
                t("Access violation"),
                t("It used memory that isn't its own"),
            ),
            ("SIGBUS", t("It used memory that doesn't exist")),
            ("SIGFPE", t("It divided by zero")),
            ("EXC_ARITHMETIC", t("It divided by zero")),
            ("0xc0000094", t("It divided by zero")),
            ("0xc00000fd", t("Too many functions called each other")),
            ("SIGABRT", t("It ended itself with abort")),
            ("SIGILL", t("It reached code that can't run")),
            ("EXC_BAD_INSTRUCTION", t("It reached code that can't run")),
            ("SIGTRAP", t("Paused by the program itself")),
            (BREAK, t("Paused by the program itself")),
        ];
        if let Some((_, words)) = crash.iter().find(|(sign, _)| detail.contains(sign)) {
            return (*words).to_owned();
        }
        match self.reason.as_str() {
            _ if self.changed().is_some() => t("Paused after a value changed").into(),
            "breakpoint" | "function breakpoint" => t("Paused at a breakpoint").into(),
            "step" | "pause" | "goto" | "entry" => t("Paused").into(),
            // Clang and GCC both name the function that throws.
            "exception" if detail.contains("Throw") || detail.contains("throw") => {
                t("It threw an exception").into()
            }
            // This is how LLDB stops a program that was asked to pause.
            "exception" | "signal" if detail.contains("SIGSTOP") => t("Paused").into(),
            _ => match self.description.trim() {
                "" => t("Paused").into(),
                other => t!("Paused: {other}", other),
            },
        }
    }

    /// The number of the followed variable that changed.
    pub fn changed(&self) -> Option<i64> {
        let starts = ["watchpoint ", "data breakpoint "];
        let number = starts
            .iter()
            .find_map(|start| self.description.strip_prefix(start))?;
        number.trim().parse().ok()
    }

    /// The program did something that it can't go on after.
    pub fn is_crash(&self) -> bool {
        self.words().starts_with("It ") || self.words().starts_with("Too")
    }
}

/// What became of a breakpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Placed {
    pub id: Option<i64>,
    /// There is code at this place.
    pub verified: bool,
    pub line: Option<u32>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The debugger has ended.
    Gone,
    /// It can't answer, and says why.
    Refused(String),
}

/// Clang names a file that nobody has, as in `<user expression 5>:1:1: use of …`.
fn plain_problem(reason: &str) -> &str {
    let after_name = reason.strip_prefix("<user expression ");
    let message = after_name.and_then(|rest| rest.splitn(4, ':').nth(3));
    message.unwrap_or(reason).trim()
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Gone => formatter.write_str(t("the debugger has stopped")),
            Self::Refused(reason) => formatter.write_str(plain_problem(reason)),
        }
    }
}

impl std::error::Error for Failure {}

/// How a program goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    On,
    /// To the next line, past the functions that this one calls.
    Over,
    Into,
    /// To where this function was called.
    Out,
}

/// The sort of question, which decides what LLDB does with the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// An expression that the user keeps an eye on.
    Watch,
    /// What the pointer is at. It must not change anything.
    Hover,
    /// An expression, or a command of LLDB such as `register read`.
    Console,
}

type Reply = async_channel::Sender<Result<Json, Failure>>;
/// `None` once the debugger has ended, so that nobody waits for it any more.
type Waiting = Arc<Mutex<Option<HashMap<i64, Reply>>>>;

/// What the debugger can do, from its first answer.
type Abilities = Arc<Mutex<Json>>;

/// The thread for which someone asked for a pause that hasn't come yet.
type Pausing = Arc<Mutex<Option<i64>>>;

#[derive(Clone)]
struct Line {
    outgoing: mpsc::Sender<Json>,
    waiting: Waiting,
    next: Arc<AtomicI64>,
}

pub struct Session {
    line: Line,
    abilities: Abilities,
    pausing: Pausing,
    /// The program ran before the debugger came, so it stays when that goes.
    has_joined: bool,
    child: Option<Child>,
}

impl Session {
    /// `on_event` is called from another thread.
    pub fn start(
        debugger: &Path,
        launch: &Launch,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let is_in_linux = Wsl::of(debugger).is_some();
        let mut start = start_message(launch, is_in_linux || cfg!(not(windows)));
        if is_in_linux && !launch.environment.contains_key("LANG") {
            // Without it, Linux writes other letters than those of English as signs.
            let variables = start["env"].as_array_mut();
            variables
                .into_iter()
                .for_each(|all| all.push("LANG=C.UTF-8".into()));
        }
        Self::open(debugger, "launch", start, on_event)
    }

    /// Looks at a program that already runs.
    pub fn join(
        debugger: &Path,
        process: u32,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let start = json!({ "pid": process, "enableAutoVariableSummaries": true, "preRunCommands": before_run(cfg!(not(windows))) });
        Self::open(debugger, "attach", start, on_event)
    }

    fn open(
        debugger: &Path,
        how: &'static str,
        start: Json,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let (mut command, linux) = wsl::wrap(process::command(debugger));
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other(t("the debugger has no input or output")));
        };
        let (outgoing, messages) = mpsc::channel::<Json>();
        let inside = linux.clone();
        thread::spawn(move || {
            for mut message in messages {
                if let Some(linux) = &inside {
                    name_inside(linux, &mut message["arguments"]);
                }
                if write(&mut input, &message).is_err() {
                    return;
                }
            }
        });
        let session = Self {
            line: Line {
                outgoing,
                waiting: Arc::new(Mutex::new(Some(HashMap::new()))),
                next: Arc::new(AtomicI64::new(1)),
            },
            abilities: Arc::new(Mutex::new(Json::Null)),
            pausing: Pausing::default(),
            has_joined: how == "attach",
            child: Some(child),
        };

        let hello = session.line.ask(
            "initialize",
            json!({
                "clientID": "clover-notebook",
                "adapterID": "lldb",
                "linesStartAt1": true,
                "columnsStartAt1": true,
                "pathFormat": "path",
                "supportsVariableType": true,
                "supportsRunInTerminalRequest": true,
            }),
        );
        let debugger = debugger.to_owned();
        let (line, abilities) = (session.line.clone(), session.abilities.clone());
        let pausing = session.pausing.clone();
        let on_event = move |event| match event {
            Event::Stopped(stop) => {
                let asked = lock(&pausing).take();
                on_event(Event::Stopped(stop.after_pause(asked)));
            }
            other => on_event(other),
        };
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            let mut hello = Some(hello);
            let mut started = None;
            while let Some(mut message) = read(&mut output) {
                if let Some(linux) = &linux {
                    match message["type"].as_str() {
                        Some("request") => start_inside(linux, &debugger, &mut message),
                        _ => name_outside(linux, &mut message["body"]),
                    }
                }
                receive(message, &line, &on_event);
                if let Some(answer) = hello.as_ref().and_then(Answer::<Json>::now) {
                    hello = None;
                    *lock(&abilities) = answer.unwrap_or_default();
                    started = Some(line.ask::<Json>(how, start.clone()));
                }
                if let Some(answer) = started.as_ref().and_then(Answer::<Json>::now) {
                    started = None;
                    if let Err(error) = answer {
                        on_event(Event::Failed(error.to_string()));
                    }
                }
            }
            lock(&line.waiting).take();
            on_event(Event::Ended);
        });
        Ok(session)
    }

    /// Tells it that the program was started in a terminal, or why it wasn't.
    pub fn in_terminal(&self, number: i64, started: Result<Option<u32>, String>) {
        let (worked, body, message) = match started {
            Ok(process) => (true, json!({ "processId": process }), Json::Null),
            Err(problem) => (false, Json::Null, problem.into()),
        };
        self.line.send(json!({
            "type": "response", "request_seq": number, "command": "runInTerminal",
            "success": worked, "body": body, "message": message,
        }));
    }

    /// Replaces the places to stop in one file. The answer has one entry for each
    /// that isn't switched off, in the same order.
    pub fn stop_in_file<'a>(
        &self,
        file: &Path,
        breakpoints: impl Iterator<Item = &'a Breakpoint>,
    ) -> Answer<BreakpointsAnswer> {
        let wanted: Vec<_> = breakpoints
            .filter(|breakpoint| !breakpoint.off)
            .map(|breakpoint| {
                let mut wanted = json!({ "line": breakpoint.line });
                let more = [
                    ("condition", &breakpoint.condition),
                    ("hitCondition", &breakpoint.hits),
                    ("logMessage", &breakpoint.message),
                ];
                for (name, value) in more {
                    if !value.is_empty() {
                        wanted[name] = value.as_str().into();
                    }
                }
                wanted
            })
            .collect();
        let source =
            json!({ "path": file, "name": file.file_name().map(|name| name.to_string_lossy()) });
        let body = json!({ "source": source, "breakpoints": wanted, "sourceModified": false });
        self.line.ask("setBreakpoints", body)
    }

    /// Replaces the functions to stop in, also those of libraries. The condition is for
    /// all of them.
    pub fn stop_in_functions<'a>(
        &self,
        names: impl Iterator<Item = &'a str>,
        condition: &str,
    ) -> Answer<BreakpointsAnswer> {
        let wanted: Vec<_> = names
            .map(|name| match condition {
                "" => json!({ "name": name }),
                condition => json!({ "name": name, "condition": condition }),
            })
            .collect();
        self.line
            .ask("setFunctionBreakpoints", json!({ "breakpoints": wanted }))
    }

    /// Stops the program from now on when this variable changes, such as `ship.speed`.
    /// It is one that the function knows, and LLDB forgets it when that has ended.
    pub fn follow(&self, variable: &str, frame: i64) -> Answer<Value> {
        // The way for this in the protocol only came with version 19, and it goes on
        // after the end of the function, when the place belongs to something else.
        self.command(&format!("watchpoint set variable {variable}"), Some(frame))
    }

    pub fn follow_no_more(&self, number: i64) -> Answer<Value> {
        self.command(&format!("watchpoint delete {number}"), None)
    }

    /// See `followed::read`.
    pub fn followed(&self) -> Answer<Value> {
        self.command("watchpoint list -v", None)
    }

    /// Bytes from the place that an expression points to. See `memory::read`.
    pub fn memory(&self, place: &str, count: usize, frame: Option<i64>) -> Answer<Value> {
        // Version 18 ends when it gets the question that the protocol has for this.
        let command = format!(
            "memory read --force --format x --size 1 --num-per-line 16 --count {count} -- {place}"
        );
        self.command(&command, frame)
    }

    /// The instructions of a function that is running. See `machine::read`.
    pub fn machine(&self, frame: i64) -> Answer<Value> {
        // Only these processors have two ways to write them.
        let flavor = match cfg!(target_arch = "x86_64") {
            true => " --flavor intel",
            false => "",
        };
        let command = format!("disassemble --frame --mixed --force{flavor}");
        self.command(&command, Some(frame))
    }

    /// Runs one instruction of the program.
    pub fn go_one(&self, over: bool, frame: i64) -> Answer<Value> {
        let command = match over {
            true => "thread step-inst-over",
            false => "thread step-inst",
        };
        self.command(command, Some(frame))
    }

    pub(crate) fn command(&self, command: &str, frame: Option<i64>) -> Answer<Value> {
        if let Some(frame) = frame {
            // This is how LLDB learns which function its commands are about. The frame
            // of a command alone doesn't tell it in version 18.
            drop(self.scopes(frame));
        }
        self.evaluate(&format!("`{command}"), frame, Ask::Console)
    }

    /// Stops when C++ throws an exception, also one that is caught later.
    pub fn stop_at_exceptions(&self, on: bool) {
        // LLDB and GDB name it differently.
        let abilities = lock(&self.abilities);
        let known = abilities["exceptionBreakpointFilters"].as_array();
        let known = known.into_iter().flatten();
        let filters: Vec<_> = known
            .filter_map(|filter| filter["filter"].as_str())
            .filter(|name| on && matches!(*name, "cpp_throw" | "throw"))
            .collect();
        let body = json!({ "filters": filters });
        drop(self.line.ask::<Json>("setExceptionBreakpoints", body));
    }

    /// Everything is said, so the program can start.
    pub fn begin(&self) {
        drop(self.line.ask::<Json>("configurationDone", json!({})));
    }

    pub fn go(&self, how: Go, thread: i64) -> Answer<Json> {
        let command = match how {
            Go::On => "continue",
            Go::Over => "next",
            Go::Into => "stepIn",
            Go::Out => "stepOut",
        };
        self.line.ask(command, json!({ "threadId": thread }))
    }

    pub fn pause(&self, thread: i64) {
        *lock(&self.pausing) = Some(thread);
        drop(
            self.line
                .ask::<Json>("pause", json!({ "threadId": thread })),
        );
    }

    pub fn threads(&self) -> Answer<ThreadsAnswer> {
        self.line.ask("threads", json!({}))
    }

    /// The functions of a thread, the running one first, and at most `most`.
    pub fn frames(&self, thread: i64, most: usize) -> Answer<FramesAnswer> {
        let body = json!({ "threadId": thread, "startFrame": 0, "levels": most });
        self.line.ask("stackTrace", body)
    }

    pub fn scopes(&self, frame: i64) -> Answer<ScopesAnswer> {
        self.line.ask("scopes", json!({ "frameId": frame }))
    }

    /// The variables of a scope, or the parts of a variable. A large array has
    /// more than anyone reads, so only some of them are asked for.
    pub fn variables(&self, reference: i64, most: usize) -> Answer<VariablesAnswer> {
        let body = json!({ "variablesReference": reference, "start": 0, "count": most });
        self.line.ask("variables", body)
    }

    pub fn evaluate(&self, expression: &str, frame: Option<i64>, ask: Ask) -> Answer<Value> {
        let context = match ask {
            Ask::Watch => "watch",
            Ask::Hover => "hover",
            Ask::Console => "repl",
        };
        let mut body = json!({ "expression": expression, "context": context });
        if let Some(frame) = frame {
            body["frameId"] = frame.into();
        }
        self.line.ask("evaluate", body)
    }

    /// Changes a variable, which is one of the parts of `parent`.
    pub fn change(&self, parent: i64, name: &str, value: &str) -> Answer<Json> {
        let body = json!({ "variablesReference": parent, "name": name, "value": value });
        self.line.ask("setVariable", body)
    }

    /// Ends the program, or lets go of one that ran before. [`Event::Ended`] follows.
    pub fn stop(&self) {
        let body = json!({ "restart": false, "terminateDebuggee": !self.has_joined });
        drop(self.line.ask::<Json>("disconnect", body));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
        let Some(mut child) = self.child.take() else {
            return;
        };
        thread::spawn(move || {
            for _ in 0..PATIENCE.as_millis() / 50 {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

/// The names that a debugger in WSL has for the files in a question.
fn name_inside(linux: &Wsl, arguments: &mut Json) {
    let change = |place: Option<&mut Json>| {
        if let Some(place) = place
            && let Some(name) = place.as_str()
        {
            *place = linux.inside(name).into();
        }
    };
    for place in ["/program", "/cwd", "/source/path"] {
        change(arguments.pointer_mut(place));
    }
    let variables = arguments.pointer_mut("/env").and_then(Json::as_array_mut);
    for variable in variables.into_iter().flatten() {
        change(Some(variable));
    }
}

/// The names that Windows has for the files in an answer.
fn name_outside(linux: &Wsl, answer: &mut Json) {
    match answer {
        Json::Array(all) => all.iter_mut().for_each(|one| name_outside(linux, one)),
        Json::Object(all) => {
            for (name, value) in all {
                match value.as_str().filter(|path| path.starts_with('/')) {
                    Some(path) if name == "path" => *value = json!(linux.file(path)),
                    _ => name_outside(linux, value),
                }
            }
        }
        _ => {}
    }
}

/// What has to start in our terminal, so that it starts in WSL.
fn start_inside(linux: &Wsl, debugger: &Path, request: &mut Json) {
    let wanted = &mut request["arguments"];
    let Some(arguments) = wanted["args"].as_array_mut().filter(|all| !all.is_empty()) else {
        return;
    };
    let text = |value: &Json| value.as_str().unwrap_or_default().to_owned();
    // It is the debugger itself, which then becomes the program.
    let first = arguments.remove(0);
    let first = first.as_str().map_or(debugger, Path::new);
    let variables = wanted["env"].as_object().into_iter().flatten();
    let variables: Vec<_> = variables
        .map(|(name, value)| (name.clone(), text(value)))
        .collect();
    let (starter, before) = linux.start(first, variables);
    let mut all = vec![json!(starter)];
    all.extend(before.iter().map(|it| it.to_string_lossy().into()));
    all.append(wanted["args"].as_array_mut().unwrap_or(&mut Vec::new()));
    wanted["args"] = all.into();
    wanted["env"] = Json::Null;
}

fn start_message(launch: &Launch, has_signals: bool) -> Json {
    let environment: Vec<_> = launch
        .environment
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    json!({
        "program": launch.program,
        "args": launch.arguments,
        "cwd": launch.folder,
        "env": environment,
        // Up to version 20, and since then.
        "runInTerminal": true,
        "console": "integratedTerminal",
        // Shows a structure as its parts, `{x:1, y:2}`. Unlike the values that
        // need functions of the program, this runs none of its code.
        "enableAutoVariableSummaries": true,
        "stopOnEntry": false,
        "preRunCommands": before_run(has_signals),
    })
}

/// Commands of LLDB before a program starts or is joined.
fn before_run(has_signals: bool) -> &'static [&'static str] {
    if !has_signals {
        return &[];
    }
    // The program would stop each time its terminal gets another size. The question
    // mark keeps the answer out of the console.
    &["?process handle SIGWINCH --stop false --notify false --pass true"]
}

#[derive(Debug, Deserialize)]
pub struct BreakpointsAnswer {
    #[serde(default)]
    pub breakpoints: Vec<Placed>,
}

#[derive(Debug, Deserialize)]
pub struct ThreadsAnswer {
    #[serde(default)]
    pub threads: Vec<Thread>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FramesAnswer {
    #[serde(default)]
    pub stack_frames: Vec<Frame>,
    /// How many there are, if the debugger counted them.
    #[serde(default)]
    pub total_frames: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ScopesAnswer {
    #[serde(default)]
    pub scopes: Vec<Scope>,
}

#[derive(Debug, Deserialize)]
pub struct VariablesAnswer {
    #[serde(default)]
    pub variables: Vec<Variable>,
}

/// What the debugger will say, in the end.
pub struct Answer<T> {
    result: async_channel::Receiver<Result<Json, Failure>>,
    kind: std::marker::PhantomData<fn() -> T>,
}

impl<T: DeserializeOwned> Answer<T> {
    fn read(result: Result<Json, Failure>) -> Result<T, Failure> {
        serde_json::from_value(result?).map_err(|error| Failure::Refused(error.to_string()))
    }

    fn now(&self) -> Option<Result<T, Failure>> {
        match self.result.try_recv() {
            Ok(result) => Some(Self::read(result)),
            Err(async_channel::TryRecvError::Empty) => None,
            Err(async_channel::TryRecvError::Closed) => Some(Err(Failure::Gone)),
        }
    }

    pub async fn get(self) -> Result<T, Failure> {
        let result = self.result.recv().await;
        Self::read(result.unwrap_or(Err(Failure::Gone)))
    }

    /// For tests and threads that have nothing else to do.
    pub fn wait(self) -> Result<T, Failure> {
        let result = self.result.recv_blocking();
        Self::read(result.unwrap_or(Err(Failure::Gone)))
    }
}

impl Line {
    fn send(&self, mut message: Json) {
        message["seq"] = self.next.fetch_add(1, Ordering::Relaxed).into();
        let _ = self.outgoing.send(message);
    }

    fn ask<T>(&self, command: &str, arguments: Json) -> Answer<T> {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, result) = async_channel::bounded(1);
        if let Some(waiting) = lock(&self.waiting).as_mut() {
            waiting.insert(number, reply);
            let _ = self.outgoing.send(json!({
                "seq": number, "type": "request", "command": command, "arguments": arguments,
            }));
        }
        Answer {
            result,
            kind: std::marker::PhantomData,
        }
    }
}

/// A thread that stopped in the middle doesn't make the list wrong.
fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn receive(mut message: Json, line: &Line, on_event: &impl Fn(Event)) {
    let body = message["body"].take();
    match message["type"].as_str() {
        Some("response") => {
            let number = message["request_seq"].as_i64();
            let reply = number.and_then(|number| lock(&line.waiting).as_mut()?.remove(&number));
            let result = if message["success"].as_bool() == Some(true) {
                Ok(body)
            } else {
                let detail = body["error"]["format"].as_str();
                let detail = detail.or(message["message"].as_str());
                Err(Failure::Refused(clean(detail.unwrap_or(t("no reason")))))
            };
            if let Some(reply) = reply {
                let _ = reply.try_send(result);
            }
        }
        Some("event") => {
            if let Some(event) = event(message["event"].as_str().unwrap_or_default(), body) {
                on_event(event);
            }
        }
        Some("request") => {
            let number = message["seq"].as_i64().unwrap_or_default();
            let command = message["command"].as_str().unwrap_or_default().to_owned();
            if command == "runInTerminal" {
                on_event(terminal(number, &message["arguments"]));
            } else {
                line.send(json!({
                    "type": "response", "request_seq": number, "command": command,
                    "success": false, "message": t("not supported"),
                }));
            }
        }
        _ => {}
    }
}

fn terminal(number: i64, wanted: &Json) -> Event {
    let text = |value: &Json| value.as_str().unwrap_or_default().to_owned();
    let environment = wanted["env"].as_object().into_iter().flatten();
    Event::Terminal {
        number,
        arguments: wanted["args"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .collect(),
        environment: environment
            .map(|(name, value)| (name.clone(), text(value)))
            .collect(),
    }
}

fn event(name: &str, mut body: Json) -> Option<Event> {
    Some(match name {
        "initialized" => Event::Ready,
        "stopped" => Event::Stopped(serde_json::from_value(body).unwrap_or_default()),
        "continued" => Event::Continued,
        "breakpoint" => {
            Event::Placed(serde_json::from_value(body["breakpoint"].take()).unwrap_or_default())
        }
        "output" => {
            // The program writes into its terminal. This is only the debugger, and
            // its statistics are for nobody.
            let about = body["category"].as_str().unwrap_or("console");
            if about == "telemetry" {
                return None;
            }
            Event::Said(body["output"].as_str()?.to_owned())
        }
        "terminated" => Event::Ended,
        _ => return None,
    })
}

/// Messages of LLDB start with "error: " and can have several lines.
fn clean(message: &str) -> String {
    let message = message.trim();
    message
        .strip_prefix("error: ")
        .unwrap_or(message)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const IN_WSL: &str = r"\\wsl.localhost\Ubuntu\usr\bin\lldb-dap-18";

    #[test]
    fn names_files_as_a_debugger_in_wsl_does() {
        let linux = Wsl::of(Path::new(IN_WSL)).unwrap();
        let launch = Launch {
            program: r"C:\my work\out\main".into(),
            arguments: vec![r"C:\as it is".into()],
            folder: r"\\wsl.localhost\Ubuntu\home\zoé".into(),
            environment: [("DRAWN".to_owned(), r"C:\t\a".to_owned())].into(),
        };
        let mut start = start_message(&launch, true);
        name_inside(&linux, &mut start);
        assert_eq!(start["program"], "/mnt/c/my work/out/main");
        assert_eq!(start["args"], json!([r"C:\as it is"]));
        assert_eq!(start["cwd"], "/home/zoé");
        assert_eq!(start["env"], json!(["DRAWN=/mnt/c/t/a"]));
        let mut stops = json!({ "source": { "path": r"C:\my work\main.c" }, "breakpoints": [] });
        name_inside(&linux, &mut stops);
        assert_eq!(stops["source"]["path"], "/mnt/c/my work/main.c");

        let mut answer = json!({ "stackFrames": [
            { "line": 3, "source": { "path": "/mnt/c/my work/main.c" } },
            { "line": 9, "name": "/not/a/path", "source": { "path": "/usr/include/stdio.h" } },
        ] });
        name_outside(&linux, &mut answer);
        let frames = answer["stackFrames"].as_array().unwrap();
        assert_eq!(frames[0]["source"]["path"], "C:/my work/main.c");
        let system = r"//wsl.localhost/Ubuntu/usr/include/stdio.h";
        assert_eq!(frames[1]["source"]["path"], system);
        assert_eq!(frames[1]["name"], "/not/a/path");
    }

    #[test]
    fn starts_programs_in_wsl_from_our_terminal() {
        let linux = Wsl::of(Path::new(IN_WSL)).unwrap();
        let mut request = json!({ "arguments": {
            "args": ["/usr/bin/lldb-dap-18", "--launch-target", "/mnt/c/out/main", "a b"],
            "env": { "LANG": "C.UTF-8" },
        } });
        start_inside(&linux, Path::new(IN_WSL), &mut request);
        let Event::Terminal {
            arguments,
            environment,
            ..
        } = terminal(1, &request["arguments"])
        else {
            unreachable!();
        };
        assert!(arguments[0].ends_with("wsl.exe"), "{arguments:?}");
        let rest = "-d Ubuntu --exec /usr/bin/env LANG=C.UTF-8 /usr/bin/lldb-dap-18 \
                    --launch-target /mnt/c/out/main";
        assert_eq!(arguments[1..arguments.len() - 1].join(" "), rest);
        assert_eq!(arguments.last().unwrap(), "a b");
        assert!(environment.is_empty());
    }

    #[test]
    fn says_problems_without_a_file_that_nobody_has() {
        let reason = "<user expression 5>:1:1: use of undeclared identifier 'a::b'";
        let shown = Failure::Refused(reason.into()).to_string();
        assert_eq!(shown, "use of undeclared identifier 'a::b'");
        let other = Failure::Refused("invalid thread".into());
        assert_eq!(other.to_string(), "invalid thread");
    }

    #[test]
    fn says_why_it_stopped() {
        let stop = |reason: &str, description: &str| {
            Stop {
                reason: reason.into(),
                description: description.into(),
                ..Stop::default()
            }
            .words()
        };
        assert_eq!(
            stop("breakpoint", "breakpoint 1.1"),
            "Paused at a breakpoint"
        );
        assert_eq!(stop("step", "step over"), "Paused");
        assert_eq!(
            stop("exception", "signal SIGSEGV: address not mapped"),
            "It used memory that isn't its own"
        );
        assert_eq!(stop("exception", "signal SIGSTOP"), "Paused");
        assert_eq!(stop("exception", "C++ Throw"), "It threw an exception");
        assert_eq!(stop("other", "something"), "Paused: something");
        assert_eq!(stop("other", ""), "Paused");
    }

    #[test]
    fn a_pause_on_windows_is_about_the_program() {
        let stop = Stop {
            reason: "exception".into(),
            description: "Exception 0x80000003 encountered at address 0x7ffcdce80570".into(),
            text: String::new(),
            thread_id: Some(9976),
        };
        let paused = stop.clone().after_pause(Some(4));
        assert_eq!(
            (paused.words().as_str(), paused.thread_id),
            ("Paused", Some(4))
        );
        // Nobody asked, so it was the program.
        let own = stop.after_pause(None);
        assert_eq!(own.words(), "Paused by the program itself");
        assert_eq!(own.thread_id, Some(9976));
        let crash = Stop {
            description: "signal SIGSEGV".into(),
            ..Stop::default()
        };
        assert_eq!(crash.clone().after_pause(Some(4)), crash);
    }

    #[test]
    fn reads_events() {
        let body = json!({"reason": "breakpoint", "threadId": 7, "allThreadsStopped": true});
        let Some(Event::Stopped(stop)) = event("stopped", body) else {
            panic!();
        };
        assert_eq!(stop.thread_id, Some(7));
        let body =
            json!({"reason": "changed", "breakpoint": {"id": 2, "verified": true, "line": 9}});
        let Some(Event::Placed(placed)) = event("breakpoint", body) else {
            panic!();
        };
        assert_eq!((placed.id, placed.line), (Some(2), Some(9)));
        assert_eq!(event("module", json!({})), None);
        assert_eq!(
            event("output", json!({"category": "telemetry", "output": "x"})),
            None
        );
        let wanted = json!({"args": ["/lldb-dap", "--launch-target", "/été"], "env": {"A": "1"}});
        let Event::Terminal {
            arguments,
            environment,
            ..
        } = terminal(4, &wanted)
        else {
            panic!();
        };
        assert_eq!(arguments[2], "/été");
        assert_eq!(environment["A"], "1");
    }
}
