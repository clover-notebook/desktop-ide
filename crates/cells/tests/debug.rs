//! Debugs notebooks with the LLDB of this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;

use clover_cells::file::{Kind, Mode};
use clover_cells::plan::{Plan, Step, Which};
use clover_cells::run::{self, Ending, Running};
use clover_cells::session::{self, Session};
use clover_debug::breakpoints::Breakpoint;
use clover_debug::lldb;
use clover_debug::session::{Event, Go, Launch, Session as Debugger, Stop};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Family, find_all};
use clover_toolchain::options::{Options, Strictness};
use clover_toolchain::wsl;

const PATIENCE: Duration = Duration::from_secs(60);

const CELLS: [(Kind, &str); 4] = [
    (
        Kind::Declarations,
        "int twice(int number) {\n    int result = number * 2;\n    return result;\n}",
    ),
    (
        Kind::Code,
        "int apples = 3;\nprintf(\"%d\\n\", twice(apples));",
    ),
    (
        Kind::Code,
        "\n// More of them\napples = twice(apples);\nint pears = 0;\nscanf(\"%d\", &pears);\nprintf(\"%d\\n\", apples + pears);",
    ),
    (Kind::Code, "puts(\"end\");"),
];

struct Run {
    debugger: Debugger,
    events: mpsc::Receiver<Event>,
    program: Option<Running>,
    told: mpsc::Receiver<run::Event>,
    tell: mpsc::Sender<run::Event>,
    plan: Plan,
    notebook: PathBuf,
    folder: tempfile::TempDir,
    /// The one that stopped. Windows starts others, which can come first in the list.
    thread: i64,
}

/// Starts the debugger with breakpoints in cells, counted from 1. Linux systems
/// without LLDB are fine.
fn start(which: Which, past: &[Step], places: &[(usize, u32)]) -> Option<Run> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let compilers = match std::env::var_os("CLOVER_WSL").is_some() {
        // These tests are about the compilers in WSL then.
        true => wsl::find(&std::env::temp_dir().join("clover-wsl.json")),
        false => find_all(Path::new(&included), Path::new("")),
    };
    let compiler = compilers
        .into_iter()
        .find(|one| one.family == Family::Clang);
    let found = compiler.and_then(|compiler| Some((lldb::find(&compiler)?, compiler)));
    let Some((lldb, compiler)) = found else {
        let is_checked = std::env::var_os("CI").is_some();
        assert!(cfg!(target_os = "linux") && !is_checked, "LLDB is missing");
        return None;
    };
    let holder = tempfile::Builder::new()
        .prefix("projet été ")
        .tempdir()
        .unwrap();
    let folder = holder.path().canonicalize().unwrap();
    // Windows writes such paths with a start that debuggers don't understand.
    let folder = PathBuf::from(folder.to_str().unwrap().trim_start_matches(r"\\?\"));
    let notebook = folder.join("notes.ccnb");
    let mut plan = Plan::new(&steps(), which, Mode::Free, past, false).unwrap();
    let linux = compiler.linux();
    plan.for_debugger(&notebook, |path| match &linux {
        Some(linux) => linux.inside(path),
        None => path.to_owned(),
    });
    let gate = plan.gate();
    let (main, support) = (folder.join("notebook.c"), folder.join("clover-support.c"));
    fs::write(&main, &plan.source).unwrap();
    fs::write(&support, Session::default().support(plan.replayed)).unwrap();
    let outcome = build(&Request {
        compiler: &compiler,
        options: &Options {
            debugged: true,
            strictness: Strictness::Expert,
            extra: vec![session::QUIET_LINE_0.into()],
            defines: session::definitions(false),
            ..Options::default()
        },
        main: &main,
        files: &[main.clone(), support],
        folder: &folder,
        output: &folder.join("out"),
        stop: &AtomicBool::new(false),
    });
    let Ok(Outcome::Built {
        program, warnings, ..
    }) = outcome
    else {
        panic!("{outcome:?}\n{}", plan.source);
    };
    assert!(warnings.is_empty(), "{warnings:?}");
    let launch = Launch {
        program,
        folder,
        ..Launch::default()
    };
    let (send, events) = mpsc::channel();
    let debugger = Debugger::start(&lldb, &launch, move |event| {
        let _ = send.send(event);
    });
    let (tell, told) = mpsc::channel();
    let mut run = Run {
        debugger: debugger.unwrap(),
        events,
        program: None,
        told,
        tell,
        plan,
        notebook,
        folder: holder,
        thread: 0,
    };
    run.wait(|event| matches!(event, Event::Ready));
    for (cell, line) in places {
        let file = run.cell(*cell);
        let mut breakpoint = Breakpoint::new(&file, *line);
        breakpoint.condition = gate.clone().unwrap_or_default();
        let placed = run
            .debugger
            .stop_in_file(&file, std::iter::once(&breakpoint));
        placed.wait().unwrap();
    }
    run.debugger.begin();
    Some(run)
}

fn steps() -> Vec<Step> {
    let cells = CELLS.iter().zip(1..);
    let cells = cells.map(|((kind, source), cell)| Step {
        cell,
        kind: *kind,
        source: (*source).to_owned(),
    });
    cells.collect()
}

impl Run {
    fn cell(&self, number: usize) -> PathBuf {
        self.notebook.join(format!("cell-{number}.c"))
    }

    #[track_caller]
    fn wait(&mut self, wanted: impl Fn(&Event) -> bool) -> Event {
        let mut before = Vec::new();
        loop {
            let Ok(event) = self.events.recv_timeout(PATIENCE) else {
                let told: Vec<_> = self.told.try_iter().collect();
                panic!("nothing more came after {before:?}, and the program told {told:?}");
            };
            if let Event::Terminal {
                number,
                arguments,
                environment,
            } = &event
            {
                let launch = run::Launch {
                    program: arguments[0].clone().into(),
                    arguments: arguments[1..].iter().map(Into::into).collect(),
                    folder: self.folder.path().to_owned(),
                    environment: environment.clone().into_iter().collect(),
                    search: Vec::new(),
                    replayed: self.plan.replayed,
                    steps: self.plan.steps.len(),
                    quiet_end: self.plan.quiet_end,
                    input: Vec::new(),
                };
                let tell = self.tell.clone();
                let program = Running::start(launch, Vec::new(), move |event| {
                    let _ = tell.send(event);
                });
                self.program = Some(program.unwrap());
                self.debugger.in_terminal(*number, Ok(None));
            }
            if wanted(&event) {
                return event;
            }
            before.push(event);
        }
    }

    /// The next stop: its number, and the cell and line.
    #[track_caller]
    fn stopped(&mut self) -> (Stop, PathBuf, u32) {
        let event = self.wait(|event| matches!(event, Event::Stopped(_) | Event::Ended));
        let Event::Stopped(stop) = event else {
            panic!("it ended");
        };
        self.thread = stop.thread_id.unwrap();
        let frames = self.debugger.frames(self.thread, 20).wait();
        let frames = frames.unwrap().stack_frames;
        let (file, line) = frames[0].place().unwrap();
        (stop, file.to_owned(), line)
    }

    fn go(&self, how: Go) {
        self.debugger.go(how, self.thread).wait().unwrap();
    }

    /// Everything that the program wrote until its end, by steps.
    fn rest(&mut self) -> (Vec<(usize, String)>, Ending) {
        let mut texts: Vec<(usize, String)> = Vec::new();
        loop {
            match self.told.recv_timeout(PATIENCE).unwrap() {
                run::Event::Step(step) => texts.push((step, String::new())),
                run::Event::Text(text) => match texts.last_mut() {
                    Some(last) => last.1.push_str(&text.replace('\r', "")),
                    None => panic!("{text} before any cell"),
                },
                run::Event::Ended(ending) => return (texts, ending),
                _ => {}
            }
        }
    }
}

#[test]
fn stops_in_cells_and_goes_on_to_the_next() {
    let Some(mut run) = start(Which::All, &[], &[(3, 3)]) else {
        return;
    };
    let (_, file, line) = run.stopped();
    assert_eq!((file, line), (run.cell(3), 3));

    // Into the function of another cell, and back.
    run.go(Go::Into);
    let (stop, file, line) = run.stopped();
    assert_eq!((file, line), (run.cell(1), 2));
    let frames = run
        .debugger
        .frames(stop.thread_id.unwrap(), 20)
        .wait()
        .unwrap();
    assert_eq!(
        frames.stack_frames[1].place(),
        Some((run.cell(3).as_path(), 3))
    );
    run.go(Go::Out);
    run.stopped();
    run.go(Go::Over);
    let (_, file, line) = run.stopped();
    assert_eq!((file, line), (run.cell(3), 4));

    // What is around the cells is never seen.
    run.go(Go::Over);
    assert_eq!(run.stopped().2, 5);
    run.program.as_ref().unwrap().send("4");
    run.go(Go::Over);
    assert_eq!(run.stopped().2, 6);
    run.go(Go::Over);
    let (_, file, line) = run.stopped();
    assert_eq!((file, line), (run.cell(4), 1));

    run.go(Go::On);
    let (texts, ending) = run.rest();
    assert!(ending.is_complete, "{ending:?}");
    let texts: Vec<_> = texts.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(texts, ["", "6\n", "10\n", "end\n", ""]);
}

#[test]
fn does_not_stop_in_cells_that_only_run_again() {
    let past = steps()[..2].to_vec();
    // The function is called in the cell before too.
    let Some(mut run) = start(Which::One(2), &past, &[(1, 2), (2, 2)]) else {
        return;
    };
    let (stop, file, line) = run.stopped();
    assert_eq!((file, line), (run.cell(1), 2));
    let frames = run
        .debugger
        .frames(stop.thread_id.unwrap(), 20)
        .wait()
        .unwrap();
    let caller = frames.stack_frames[1].place();
    assert_eq!(caller, Some((run.cell(3).as_path(), 3)));
    run.program.as_ref().unwrap().send("1");
    run.go(Go::On);
    let (texts, ending) = run.rest();
    assert!(ending.is_complete, "{ending:?}");
    assert_eq!(texts[0], (2, "7\n".to_owned()));
}
