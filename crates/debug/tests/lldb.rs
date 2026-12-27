//! Debugs real programs with the LLDB of this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use clover_debug::breakpoints::Breakpoint;
use clover_debug::lldb;
use clover_debug::session::{Ask, Event, Go, Launch, Session, Stop};
use clover_debug::values::{Frame, Variable};
use clover_run::terminal::{Command, Size, Terminal};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, Family, find_all};
use clover_toolchain::options::Options;

const PATIENCE: Duration = Duration::from_secs(60);

const PROGRAM: &str = r#"#include <iostream>
#include <map>
#include <string>
#include <vector>

struct Point { int x; float y; };

static int twice(int number) {
    int result = number * 2;
    return result;
}

int main(int count, char **) {
    std::vector<int> list{1, 2, 3};
    std::map<std::string, int> ages{{"Ada", 36}};
    std::string name = "Zoé";
    Point point{4, 5.5f};
    int sum = 0;
    for (int i = 0; i < 5; i++) {
        sum += twice(i);
    }
    std::string word;
    std::cin >> word;
    std::cout << "sum " << sum << " " << word << std::endl;
    return count + 6;
}
"#;

const CRASH: &str =
    "int main(void) {\n    int *nothing = 0;\n    *nothing = 5;\n    return 0;\n}\n";

struct Run {
    session: Session,
    events: mpsc::Receiver<Event>,
    terminal: Option<Terminal>,
    main: PathBuf,
    _folder: tempfile::TempDir,
}

/// The compiler and its debugger. Linux systems without LLDB are fine, but the
/// app promises it everywhere else.
fn tools() -> Option<(Compiler, PathBuf)> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let compilers = find_all(Path::new(&included), Path::new(""));
    let compiler = compilers
        .into_iter()
        .find(|compiler| compiler.family == Family::Clang);
    let found = compiler.and_then(|compiler| {
        let debugger = lldb::find(&compiler)?;
        Some((compiler, debugger))
    });
    if found.is_none() {
        let is_checked = std::env::var_os("CI").is_some();
        assert!(cfg!(target_os = "linux") && !is_checked, "LLDB is missing");
        eprintln!("no LLDB here, so nothing was tried");
    }
    found
}

fn start(name: &str, code: &str, breakpoints: &[(u32, &str)]) -> Option<Run> {
    let (compiler, debugger) = tools()?;
    let folder = tempfile::Builder::new()
        .prefix("projet été ")
        .tempdir()
        .unwrap();
    let main = folder.path().canonicalize().unwrap().join(name);
    // Windows writes such paths with a start that debuggers don't understand.
    let main = PathBuf::from(main.to_str().unwrap().trim_start_matches(r"\\?\"));
    fs::write(&main, code).unwrap();
    let place = main.parent().unwrap().to_owned();
    let built = build(&Request {
        compiler: &compiler,
        options: &Options {
            debugged: true,
            ..Options::default()
        },
        main: &main,
        files: std::slice::from_ref(&main),
        folder: &place,
        output: &place.join("out"),
        stop: &AtomicBool::new(false),
    });
    let Ok(Outcome::Built { program, .. }) = built else {
        panic!("{built:?}");
    };
    let launch = Launch {
        program,
        folder: place,
        ..Launch::default()
    };
    let (send, events) = mpsc::channel();
    let session = Session::start(&debugger, &launch, move |event| {
        let _ = send.send(event);
    })
    .unwrap();
    let mut run = Run {
        session,
        events,
        terminal: None,
        main,
        _folder: folder,
    };
    run.wait(|event| matches!(event, Event::Ready));
    let mut all = Vec::new();
    for (line, condition) in breakpoints {
        let mut breakpoint = Breakpoint::new(&run.main, *line);
        breakpoint.condition = (*condition).to_owned();
        all.push(breakpoint);
    }
    let placed = run
        .session
        .stop_in_file(&run.main, all.iter())
        .wait()
        .unwrap();
    assert_eq!(placed.breakpoints.len(), all.len());
    run.session.begin();
    Some(run)
}

impl Run {
    fn wait(&mut self, wanted: impl Fn(&Event) -> bool) -> Event {
        let until = Instant::now() + PATIENCE;
        let mut before = Vec::new();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let Ok(event) = self.events.recv_timeout(left) else {
                panic!("nothing more came after {before:?}");
            };
            if let Event::Terminal {
                number,
                arguments,
                environment,
            } = &event
            {
                self.open_terminal(*number, arguments, environment);
            }
            if wanted(&event) {
                return event;
            }
            before.push(event);
        }
    }

    fn open_terminal(
        &mut self,
        number: i64,
        arguments: &[String],
        environment: &std::collections::BTreeMap<String, String>,
    ) {
        let command = Command {
            program: arguments[0].clone().into(),
            arguments: arguments[1..].iter().map(Into::into).collect(),
            folder: self.main.parent().unwrap().to_owned(),
            environment: environment
                .iter()
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
            ..Command::default()
        };
        let terminal = Terminal::start(&command, Size::default(), 1000, |_| {}).unwrap();
        self.session.in_terminal(number, Ok(None));
        self.terminal = Some(terminal);
    }

    fn stopped(&mut self) -> Stop {
        let event = self.wait(|event| matches!(event, Event::Stopped(_)));
        let Event::Stopped(stop) = event else {
            unreachable!();
        };
        stop
    }

    fn frames(&self, stop: &Stop) -> Vec<Frame> {
        let answer = self.session.frames(stop.thread_id.unwrap(), 20).wait();
        answer.unwrap().stack_frames
    }

    fn line(&self, stop: &Stop) -> u32 {
        let frames = self.frames(stop);
        let (file, line) = frames[0].place().unwrap();
        assert_eq!(
            file.canonicalize().unwrap(),
            self.main.canonicalize().unwrap()
        );
        line
    }

    fn locals(&self, frame: i64) -> (i64, Vec<Variable>) {
        let scopes = self.session.scopes(frame).wait().unwrap().scopes;
        let scope = scopes.iter().find(|scope| scope.is_local()).unwrap();
        let reference = scope.variables_reference;
        let found = self.session.variables(reference, 100).wait().unwrap();
        (reference, found.variables)
    }
}

#[test]
fn stops_steps_and_shows_values() {
    let Some(mut run) = start("main été.cpp", PROGRAM, &[(20, "i == 3"), (22, "")]) else {
        return;
    };
    let stop = run.stopped();
    assert_eq!(stop.words(), "Paused at a breakpoint");
    assert_eq!(run.line(&stop), 20);
    let frame = run.frames(&stop)[0].id;
    let (locals, variables) = run.locals(frame);
    let of = |name: &str| {
        let found = variables.iter().find(|variable| variable.name == name);
        found.unwrap_or_else(|| panic!("no {name} in {variables:?}"))
    };
    assert_eq!(of("sum").shown(), "6");
    assert_eq!(of("i").shown(), "3");
    assert_eq!(of("name").shown(), "\"Zoé\"");
    assert_eq!(of("list").shown(), "size=3");
    let point = of("point");
    assert!(point.has_parts());
    let parts = run.session.variables(point.variables_reference, 100).wait();
    let parts = parts.unwrap().variables;
    assert_eq!(
        (parts[0].name.as_str(), parts[0].shown()),
        ("x", "4".into())
    );
    let items = run
        .session
        .variables(of("list").variables_reference, 2)
        .wait();
    assert_eq!(items.unwrap().variables[1].shown(), "2");

    // Questions and changes.
    let ask = |text: &str, how| run.session.evaluate(text, Some(frame), how).wait();
    assert_eq!(ask("sum * 2 + point.x", Ask::Watch).unwrap().shown(), "16");
    assert!(ask("nonsense", Ask::Watch).is_err());
    run.session.change(locals, "sum", "100").wait().unwrap();
    assert_eq!(ask("sum", Ask::Watch).unwrap().shown(), "100");

    // Into the function, over a line, and out again.
    let thread = stop.thread_id.unwrap();
    run.session.go(Go::Into, thread).wait().unwrap();
    let stop = run.stopped();
    assert_eq!(run.line(&stop), 9);
    let frames = run.frames(&stop);
    assert_eq!(frames[0].short_name(), "twice");
    assert_eq!(frames[1].short_name(), "main");
    run.session.go(Go::Over, thread).wait().unwrap();
    let stop = run.stopped();
    assert_eq!(run.line(&stop), 10);
    run.session.go(Go::Out, thread).wait().unwrap();
    let stop = run.stopped();
    assert_eq!(run.line(&stop), 20);

    // The rest, with a word from the keyboard.
    run.session.go(Go::On, thread).wait().unwrap();
    let stop = run.stopped();
    assert!((22..=23).contains(&run.line(&stop)));
    run.session.go(Go::On, thread).wait().unwrap();
    let terminal = run.terminal.take().unwrap();
    terminal.write("hé\r".into());
    run.wait(|event| matches!(event, Event::Ended));
    let until = Instant::now() + PATIENCE;
    // 100, and twice 3 and 4.
    while !terminal.all_text().contains("sum 114 hé") {
        assert!(Instant::now() < until, "{}", terminal.all_text());
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn stops_where_a_program_crashes() {
    let Some(mut run) = start("crash.c", CRASH, &[]) else {
        return;
    };
    let stop = run.stopped();
    assert_eq!(
        stop.words(),
        "It used memory that isn't its own",
        "{stop:?}"
    );
    assert!(stop.is_crash());
    assert_eq!(run.line(&stop), 3);
    run.session.stop();
    run.wait(|event| matches!(event, Event::Ended));
}

#[test]
fn pauses_and_ends_a_program_that_never_does() {
    let code = "int main(void) {\n    volatile int n = 0;\n    for (;;) n++;\n}\n";
    let Some(mut run) = start("forever.c", code, &[(3, "")]) else {
        return;
    };
    let stop = run.stopped();
    let thread = stop.thread_id.unwrap();
    let none: [Breakpoint; 0] = [];
    let main = run.main.clone();
    run.session.stop_in_file(&main, none.iter()).wait().unwrap();
    run.session.go(Go::On, thread).wait().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    run.session.pause(thread);
    let stop = run.stopped();
    assert_eq!(stop.words(), "Paused", "{stop:?}");
    assert_eq!(run.line(&stop), 3);
    run.session.stop();
    run.wait(|event| matches!(event, Event::Ended));
}

/// Temporary: finds out where typed words go on a Mac.
#[test]
fn looks_for_lost_words() {
    let code = PROGRAM
        .replace(
            "    std::string word;",
            "    void look(const char *); look(\"before\"); std::string word; errno = 0;",
        )
        .replace(
            "    std::cout << \"sum",
            "    look(word.c_str()); std::cout << \"sum",
        )
        + r#"
#include <cerrno>
#include <cstdio>
#include <fcntl.h>
#include <termios.h>
#include <unistd.h>
void look(const char *when) {
    int error = errno;
    FILE *file = std::fopen("look.txt", "a");
    termios now{};
    int got = tcgetattr(0, &now);
    std::fprintf(file, "[%s] errno %d eof %d fail %d tty %d in %lx out %lx local %lx group %d front %d pid %d\n",
        when, error, std::cin.eof(), std::cin.fail(), got, (long)now.c_iflag, (long)now.c_oflag,
        (long)now.c_lflag, (int)getpgrp(), (int)tcgetpgrp(0), (int)getpid());
    if (when[0] != 'b') {
        fcntl(0, F_SETFL, fcntl(0, F_GETFL) | O_NONBLOCK);
        char rest[100];
        long count = read(0, rest, sizeof rest);
        std::fprintf(file, "left %ld errno %d:", count, errno);
        for (long i = 0; i < count; i++) std::fprintf(file, " %02x", rest[i] & 255);
        std::fprintf(file, "\n");
    }
    std::fclose(file);
}
"#;
    let code = code.replacen("#include <iostream>", "#include <iostream> // errno", 1);
    let mut lost = 0;
    for turn in 0..25 {
        let Some(mut run) = start("main été.cpp", &code, &[(22, "")]) else {
            return;
        };
        let stop = run.stopped();
        run.session
            .go(Go::On, stop.thread_id.unwrap())
            .wait()
            .unwrap();
        let terminal = run.terminal.take().unwrap();
        terminal.write("hé\r".into());
        run.wait(|event| matches!(event, Event::Ended));
        std::thread::sleep(Duration::from_millis(500));
        let text = terminal.all_text();
        let look = fs::read_to_string(run.main.parent().unwrap().join("look.txt"));
        let fine = text.contains("sum 20 hé");
        lost += i32::from(!fine);
        println!("{turn} {fine} {text:?}\n{}", look.unwrap_or_default());
    }
    assert_eq!(lost, 0);
    panic!("nothing was lost");
}
