//! Debugs real programs with the LLDB of this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use clover_debug::breakpoints::Breakpoint;
use clover_debug::drawn::{self, Leads, Moment, Watcher, layout};
use clover_debug::session::{Ask, Event, Go, Launch, Session, Stop};
use clover_debug::values::{Frame, Variable};
use clover_debug::{followed, heap, lldb, machine, memory, running};
use clover_run::terminal::{Command, Size, Terminal};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, Family, find_all};
use clover_toolchain::options::Options;
use clover_toolchain::wsl;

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
    let compilers = match std::env::var_os("CLOVER_WSL").is_some() {
        // These tests are about the compilers in WSL then.
        true => wsl::find(&std::env::temp_dir().join("clover-wsl.json")),
        false => find_all(Path::new(&included), Path::new("")),
    };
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

/// A program that was built for the debugger.
struct Built {
    debugger: PathBuf,
    program: PathBuf,
    main: PathBuf,
    folder: tempfile::TempDir,
}

fn prepare(name: &str, code: &str) -> Option<Built> {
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
            heap: Some(heap::object(&compiler, &place.join("out")).unwrap()),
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
    Some(Built {
        debugger,
        program,
        main,
        folder,
    })
}

/// The debugger waits to hear where the program should stop.
fn open(name: &str, code: &str) -> Option<Run> {
    let built = prepare(name, code)?;
    let launch = Launch {
        program: built.program,
        folder: built.main.parent().unwrap().to_owned(),
        ..Launch::default()
    };
    let (send, events) = mpsc::channel();
    let session = Session::start(&built.debugger, &launch, move |event| {
        let _ = send.send(event);
    })
    .unwrap();
    let mut run = Run {
        session,
        events,
        terminal: None,
        main: built.main,
        _folder: built.folder,
    };
    run.wait(|event| matches!(event, Event::Ready));
    Some(run)
}

fn start(name: &str, code: &str, breakpoints: &[(u32, &str)]) -> Option<Run> {
    let run = open(name, code)?;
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

/// A Mac lost typed words in some of the runs only, so this needs several.
#[test]
fn passes_on_what_is_typed() {
    for _ in 0..12 {
        let Some(mut run) = start("main.cpp", PROGRAM, &[(22, "")]) else {
            return;
        };
        let stop = run.stopped();
        let terminal = run.terminal.take().unwrap();
        assert!(terminal.is_running());
        let thread = stop.thread_id.unwrap();
        run.session.go(Go::On, thread).wait().unwrap();
        terminal.write("hé\r".into());
        run.wait(|event| matches!(event, Event::Ended));
        let until = Instant::now() + PATIENCE;
        while !terminal.all_text().contains("sum 20 hé") {
            assert!(Instant::now() < until, "{:?}", terminal.all_text());
            std::thread::sleep(Duration::from_millis(20));
        }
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

/// The system tells a program about each new size of its terminal with a signal.
#[test]
fn goes_on_when_the_terminal_gets_another_size() {
    let code = "#include <unistd.h>\nint main(void) {\n    for (int i = 0; i < 20; i++) usleep(50000);\n    return 0;\n}\n";
    let Some(mut run) = start("main.c", code, &[(4, "")]) else {
        return;
    };
    for lines in [10, 20, 30, 40, 50] {
        std::thread::sleep(Duration::from_millis(150));
        let size = Size {
            lines,
            ..Size::default()
        };
        run.terminal.as_ref().unwrap().resize(size);
    }
    let stop = run.stopped();
    assert_eq!(stop.words(), "Paused at a breakpoint");
    run.session.stop();
    run.wait(|event| matches!(event, Event::Ended));
}

const COUNTS: &str = r#"#include <stdio.h>

int found_before;

int count(const int *list, int size) {
    int found = 0;
    for (int i = 0; i < size; i++) {
        if (list[i] > 2)
            found++;
    }
    return found;
}

int main(void) {
    int list[4] = {1, 2, 3, 4};
    int all = count(list, 4);
    puts("between");
    all += count(list, 3);
    found_before = all;
    return 0;
}
"#;

#[test]
fn stops_in_functions_and_when_a_value_changes() {
    let Some(mut run) = open("main.c", COUNTS) else {
        return;
    };
    let names = ["count", "nobody"].into_iter();
    let placed = run.session.stop_in_functions(names, "").wait().unwrap();
    let is_there: Vec<_> = placed.breakpoints.iter().map(|it| it.verified).collect();
    assert_eq!(is_there, [true, false]);
    run.session.begin();
    let stop = run.stopped();
    assert_eq!(run.line(&stop), 6);
    assert_eq!(stop.changed(), None);
    drop(run.session.stop_in_functions([].into_iter(), "").wait());

    let frame = run.frames(&stop)[0].id;
    let follow = |run: &Run, name: &str| {
        let answer = run.session.follow(name, frame).wait().unwrap();
        followed::created(&answer.shown())
    };
    let found = follow(&run, "found").unwrap();
    let later = follow(&run, "found_before").unwrap();
    assert!(follow(&run, "nothing").unwrap_err().contains("nothing"));

    // It starts with whatever was in the memory, so the first change can be missing.
    let mut changes = Vec::new();
    let mut thread = stop.thread_id.unwrap();
    loop {
        run.session.go(Go::On, thread);
        let stop = run.stopped();
        assert_eq!(stop.words(), "Paused after a value changed", "{stop:?}");
        thread = stop.thread_id.unwrap();
        let all = followed::read(&run.session.followed().wait().unwrap().shown());
        let number = stop.changed().unwrap();
        let one = all.into_iter().find(|it| it.number == number).unwrap();
        if number == later {
            // The other one is gone with its function, which was called once more.
            assert_eq!(run.line(&stop), 20);
            assert_eq!(
                (one.name.as_str(), one.now.as_deref()),
                ("found_before", Some("3"))
            );
            break;
        }
        assert_eq!((number, one.name.as_str()), (found, "found"));
        changes.push(one.now.unwrap());
    }
    changes.retain(|now| now != "0");
    assert_eq!(changes, ["1", "2"]);
    let all = followed::read(&run.session.followed().wait().unwrap().shown());
    assert_eq!(all.len(), 1, "{all:?}");
    run.session.follow_no_more(later).wait().unwrap();
    run.session.go(Go::On, thread);
    run.wait(|event| matches!(event, Event::Ended));
}

#[test]
fn shows_memory_and_machine_code() {
    let Some(mut run) = open("main.c", COUNTS) else {
        return;
    };
    let names = ["count"].into_iter();
    run.session.stop_in_functions(names, "").wait().unwrap();
    run.session.begin();
    let stop = run.stopped();
    let frame = run.frames(&stop)[0].id;

    let words = run.session.machine(frame).wait().unwrap();
    let lines = machine::read(&words.shown()).unwrap();
    let code = lines.iter().find_map(|line| match line {
        machine::Line::Code { number, words } if *number == run.line(&stop) => Some(words),
        _ => None,
    });
    assert!(code.is_some(), "{lines:?}");
    let next = |lines: &[machine::Line]| {
        let mut next = lines.iter().filter_map(|line| match line {
            machine::Line::Instruction(one) if one.is_next => Some(one.address),
            _ => None,
        });
        let first = next.next().unwrap();
        assert_eq!(next.next(), None, "{lines:?}");
        first
    };
    let first = next(&lines);

    run.session.go_one(true, frame).wait().unwrap();
    let stop = run.stopped();
    let frame = run.frames(&stop)[0].id;
    let words = run.session.machine(frame).wait().unwrap();
    assert!(next(&machine::read(&words.shown()).unwrap()) > first);

    // The instructions are in the memory too.
    let place = format!("{first:#x}");
    let read = |place: &str, count| {
        let answer = run.session.memory(place, count, Some(frame));
        memory::read(&answer.wait().unwrap().shown())
    };
    let bytes = read(&place, 40).unwrap();
    assert_eq!((bytes.start, bytes.bytes.len()), (first, 40));
    assert!(bytes.bytes.iter().any(|byte| *byte != 0));
    assert!(read("0x10", 16).is_err());
    assert!(
        read("nobody", 16)
            .unwrap_err()
            .contains("nothing with this name")
    );
    run.session.stop();
}

/// It ends by itself, also if the test doesn't.
const WAITS: &str = r#"#include <stdio.h>
#ifdef _WIN32
#include <windows.h>
#define wait() Sleep(20)
#else
#include <unistd.h>
#define wait() usleep(20000)
#endif
#ifdef __linux__
// Many systems let nobody but its parent look into a program.
#include <sys/prctl.h>
#define let_in() prctl(PR_SET_PTRACER, PR_SET_PTRACER_ANY)
#else
#define let_in() (void)0
#endif

volatile int goes_on = 1;

int main(void) {
    int rounds = 0;
    let_in();
    while (goes_on && rounds < 2000) {
        rounds++;
        wait();
    }
    return rounds < 2000 ? 7 : 1;
}
"#;

#[test]
fn joins_a_program_that_runs_and_lets_it_go() {
    if std::env::var_os("CLOVER_WSL").is_some() {
        // The list of programs is only about Windows.
        return;
    }
    let Some(built) = prepare("main.c", WAITS) else {
        return;
    };
    let mut program = std::process::Command::new(&built.program).spawn().unwrap();
    let place = built.program.parent().unwrap().to_owned();
    let first = running::list(&[place]).unwrap().into_iter().next().unwrap();
    assert_eq!(first.number, program.id(), "{first:?}");

    let (send, events) = mpsc::channel();
    let session = Session::join(&built.debugger, first.number, move |event| {
        let _ = send.send(event);
    });
    let mut run = Run {
        session: session.unwrap(),
        events,
        terminal: None,
        main: built.main,
        _folder: built.folder,
    };
    run.wait(|event| matches!(event, Event::Ready));
    let place = Breakpoint::new(&run.main, 23);
    let places = std::iter::once(&place);
    run.session.stop_in_file(&run.main, places).wait().unwrap();
    run.session.begin();
    let stop = run.stopped();
    assert_eq!(run.line(&stop), 23);
    let frame = run.frames(&stop)[0].id;
    let (_, locals) = run.locals(frame);
    assert!(locals.iter().any(|it| it.name == "rounds"));

    // It goes on alone, and does what was changed.
    let change = run.session.evaluate("goes_on = 0", Some(frame), Ask::Watch);
    change.wait().unwrap();
    run.session.stop();
    run.wait(|event| matches!(event, Event::Ended));
    assert_eq!(program.wait().unwrap().code(), Some(7));
}

const LIST: &str = r#"#include <stdlib.h>
#include <string.h>

typedef struct Node { int value; struct Node *next; } Node;

static int count;

static Node *push(Node *next, int value) {
    Node *node = malloc(sizeof *node);
    node->value = value;
    node->next = next;
    count++;
    return node;
}

int main(void) {
    int *many = calloc(5, sizeof *many);
    int *third = many + 2;
    Node *list = NULL;
    for (int i = 0; i < 3; i++) {
        list = push(list, i);
        many[i] = i * 10;
    }
    char *word = strdup("clover");
    free(many);
    list = list->next;
    count = 0;
    word = NULL;
    return 0;
}
"#;

/// Goes through a whole program and looks at each step.
fn record(name: &str, code: &str) -> Option<Vec<Moment>> {
    let mut run = open(name, code)?;
    let placed = run.session.stop_in_functions(["main"].into_iter(), "");
    assert!(placed.wait().unwrap().breakpoints[0].verified);
    run.session.begin();
    let mut stop = run.stopped();
    wait_for(drawn::prepare(&run.session));
    let mut watcher = Watcher::default();
    let mut moments = Vec::new();
    let lines: Vec<_> = code.lines().map(str::to_owned).collect();
    let main = run.main.canonicalize().unwrap();
    let is_own = |file: &Path| file.canonicalize().is_ok_and(|file| file == main);
    let started = Instant::now();
    for _ in 0..2000 {
        let frames = run.frames(&stop);
        let own: Vec<_> = frames
            .iter()
            .filter(|frame| frame.place().is_some_and(|(file, _)| is_own(file)))
            .cloned()
            .collect();
        if own.is_empty() {
            break;
        }
        let is_here = own[0].id == frames[0].id;
        if is_here {
            let project = drawn::Project {
                code: &|_, line| lines.get(line as usize - 1).cloned(),
                order: &[],
                hidden: "",
            };
            moments.push(wait_for(watcher.look(&run.session, &own, &project)));
        }
        let how = if is_here { Go::Into } else { Go::Out };
        run.session.go(how, stop.thread_id.unwrap()).wait().unwrap();
        let next = run.wait(|event| matches!(event, Event::Stopped(_) | Event::Ended));
        let Event::Stopped(next) = next else { break };
        stop = next;
    }
    println!("{} moments in {:?}", moments.len(), started.elapsed());
    Some(moments)
}

fn wait_for<T>(work: impl Future<Output = T>) -> T {
    struct Waker(std::thread::Thread);
    impl std::task::Wake for Waker {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let mut work = std::pin::pin!(work);
    let waker = std::sync::Arc::new(Waker(std::thread::current())).into();
    let mut context = std::task::Context::from_waker(&waker);
    loop {
        match work.as_mut().poll(&mut context) {
            std::task::Poll::Ready(done) => return done,
            std::task::Poll::Pending => std::thread::park(),
        }
    }
}

fn at_line(moments: &[Moment], line: u32) -> &Moment {
    let mut all = moments.iter().rev();
    all.find(|moment| moment.here().unwrap().line == line)
        .unwrap()
}

#[test]
fn draws_the_memory_at_each_step() {
    let Some(moments) = record("list.c", LIST) else {
        return;
    };
    // In the function, the one that called it waits.
    let inside = at_line(&moments, 13);
    let names: Vec<_> = inside.areas.iter().map(|area| area.name.as_str()).collect();
    assert_eq!(names, ["Global variables", "main", "push"]);
    let names = |area: usize| -> Vec<_> {
        let things = inside.areas[area].things.iter();
        things.map(|thing| thing.name.as_str()).collect()
    };
    assert_eq!(
        (names(1), names(2)),
        (
            vec!["many", "third", "list", "i"],
            vec!["next", "value", "node"]
        )
    );
    assert_eq!(inside.areas[0].things[0].value, "3");

    let full = at_line(&moments, 25);
    let main = full.here().unwrap();
    let of = |name: &str| main.things.iter().find(|thing| thing.name == name).unwrap();
    let block = |address: u64| full.blocks.iter().find(|it| it.address == address).unwrap();
    let Some(Leads::To(many)) = of("many").leads else {
        panic!("{main:?}");
    };
    let values: Vec<_> = block(many)
        .things
        .iter()
        .map(|it| it.value.as_str())
        .collect();
    assert_eq!(values, ["0", "10", "20", "0", "0"]);
    // Into the middle of the same array, which isn't shown twice.
    assert_eq!(of("third").leads, Some(Leads::To(many + 8)));
    let Some(Leads::To(first)) = of("list").leads else {
        panic!("{main:?}");
    };
    let node = &block(first).things[0];
    assert_eq!(node.parts[0].value, "2");
    assert!(matches!(node.parts[1].leads, Some(Leads::To(_))));
    let nodes = full.blocks.iter().filter(|it| it.kind == "Node").count();
    assert_eq!(nodes, 3);
    let Some(Leads::To(word)) = of("word").leads else {
        panic!("{main:?}");
    };
    assert_eq!(block(word).things[0].value, "\"clover\"");

    // What was freed, and what nobody can free any more.
    let end = at_line(&moments, 27);
    let main = end.here().unwrap();
    let many = main.things.iter().find(|thing| thing.name == "many");
    assert!(matches!(many.unwrap().leads, Some(Leads::Freed(_))));
    let lost: Vec<_> = end.blocks.iter().filter(|block| block.is_lost).collect();
    assert_eq!(lost.len(), 1, "{end:?}");
    assert_eq!(lost[0].things[0].parts[0].value, "2");
    let last = moments.last().unwrap();
    let lost = last.blocks.iter().filter(|block| block.is_lost);
    assert_eq!(lost.count(), 2, "{last:?}");
    // The result of a function is never taken for lost.
    let last_push = moments.iter().rposition(|it| it.areas.len() == 3).unwrap();
    let mut before = moments[..last_push + 2].iter().flat_map(|it| &it.blocks);
    assert!(before.all(|block| !block.is_lost));
    let drawing = layout::arrange(end, None);
    assert!(drawing.width > 0. && !drawing.arrows.is_empty());
}

const TREE: &str = r#"#include <memory>
#include <string>
#include <vector>

struct Tree {
    int key;
    std::unique_ptr<Tree> left, right;
};

static void add(std::unique_ptr<Tree> &at, int key) {
    if (!at) {
        at = std::make_unique<Tree>();
        at->key = key;
    } else {
        add(key < at->key ? at->left : at->right, key);
    }
}

int main() {
    std::vector<int> keys{5, 2, 8};
    std::string name = "clover";
    std::unique_ptr<Tree> root;
    for (int key : keys) {
        add(root, key);
    }
    int *plain = new int[3]{7, 8, 9};
    delete[] plain;
    return 0;
}
"#;

#[test]
fn draws_smart_pointers_and_containers() {
    let Some(moments) = record("tree.cpp", TREE) else {
        return;
    };
    let full = at_line(&moments, 27);
    let main = full.here().unwrap();
    // The library has global variables too, which nobody wants to see.
    assert_eq!(full.areas.len(), 1, "{:?}", full.areas[0]);
    let of = |name: &str| main.things.iter().find(|thing| thing.name == name).unwrap();
    let keys: Vec<_> = of("keys")
        .parts
        .iter()
        .map(|it| it.value.as_str())
        .collect();
    assert_eq!(keys, ["5", "2", "8"]);
    assert_eq!(of("name").value, "\"clover\"");
    let trees: Vec<_> = full
        .blocks
        .iter()
        .filter(|it| it.kind.ends_with("Tree"))
        .collect();
    assert_eq!(trees.len(), 3, "{full:?}");
    assert!(matches!(of("root").leads, Some(Leads::To(_))));
    let Some(Leads::To(plain)) = of("plain").leads else {
        panic!("{main:?}");
    };
    let block = full.blocks.iter().find(|it| it.address == plain).unwrap();
    assert_eq!(block.things.len(), 3);
    let end = at_line(&moments, 28);
    let main = end.here().unwrap();
    let plain = main.things.iter().find(|it| it.name == "plain").unwrap();
    assert!(matches!(plain.leads, Some(Leads::Freed(_))));
}
