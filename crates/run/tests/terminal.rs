//! Runs real programs in a real terminal.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use clover_run::ending::Ending;
use clover_run::keys::Modifiers;
use clover_run::terminal::{Command, Event, Size, Terminal};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::options::Options;
use clover_toolchain::wsl;

const PATIENCE: Duration = Duration::from_secs(30);

fn compilers() -> &'static [Compiler] {
    static COMPILERS: OnceLock<Vec<Compiler>> = OnceLock::new();
    COMPILERS.get_or_init(|| {
        let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
        let safe_box = std::env::var_os("CLOVER_SAFE_BOX").unwrap_or_default();
        match std::env::var_os("CLOVER_WSL").is_some() {
            // These tests are about the compilers in WSL then.
            true => wsl::find(&std::env::temp_dir().join("clover-wsl.json")),
            false => find_all(Path::new(&included), Path::new(&safe_box)),
        }
    })
}

fn compiler() -> &'static Compiler {
    compilers().first().expect("the tests need clang or gcc")
}

/// What starts this program with arguments and variables.
fn command(folder: &Path, source: &str, arguments: &[&str], variables: &[(&str, &str)]) -> Command {
    let built = program_of(compiler(), folder, source);
    let variables = variables.iter().copied();
    let environment = variables
        .clone()
        .map(|(name, value)| (name.into(), value.into()));
    let (program, mut all) = compiler().launch(&built, &environment.collect());
    all.extend(arguments.iter().map(Into::into));
    Command {
        program,
        arguments: all,
        folder: folder.to_owned(),
        environment: variables
            .map(|(name, value)| (name.into(), value.into()))
            .collect(),
        search: compiler().library_folders(),
        ..Command::default()
    }
}

fn program_of(compiler: &Compiler, folder: &Path, source: &str) -> PathBuf {
    let main = folder.join("main.c");
    fs::write(&main, source).unwrap();
    let request = Request {
        compiler,
        options: &Options::default(),
        main: &main,
        files: std::slice::from_ref(&main),
        folder,
        output: &folder.join("built"),
        stop: &AtomicBool::new(false),
    };
    match build(&request).unwrap() {
        Outcome::Built { program, .. } => program,
        other => panic!("not built: {other:#?}"),
    }
}

struct Running {
    terminal: Terminal,
    events: mpsc::Receiver<Event>,
}

impl Running {
    fn start(command: &Command) -> Self {
        let (sender, events) = mpsc::channel();
        let sender = Mutex::new(sender);
        let terminal = Terminal::start(command, Size::default(), 5000, move |event| {
            let _ = sender.lock().unwrap().send(event);
        })
        .unwrap();
        Self { terminal, events }
    }

    fn wait_for(&self, text: &str) {
        let start = Instant::now();
        while !self.terminal.all_text().contains(text) {
            let shown = self.terminal.all_text();
            assert!(start.elapsed() < PATIENCE, "{text:?} never came: {shown:?}");
            let _ = self.events.recv_timeout(Duration::from_millis(50));
        }
    }

    fn ending(&self) -> Ending {
        loop {
            if let Event::Ended(ending) = self.events.recv_timeout(PATIENCE).expect("an ending") {
                return ending;
            }
        }
    }
}

/// Starts a program in a folder with an accent and a space, as many real ones.
fn run(source: &str) -> (Running, tempfile::TempDir) {
    let folder = tempfile::Builder::new()
        .prefix("dossier é ")
        .tempdir()
        .unwrap();
    let command = command(folder.path(), source, &[], &[]);
    (Running::start(&command), folder)
}

#[test]
fn shows_all_output_however_quickly_a_program_ends() {
    let folder = tempfile::tempdir().unwrap();
    let source = r#"
        #include <stdio.h>
        #include <stdlib.h>
        int main(int count, char **arguments) {
            for (int i = 0; i < 1000; i++) printf("line %d\n", i);
            printf("%s|%s|%s\n", arguments[1], arguments[2], getenv("CLOVER_TEST"));
            return 7;
        }"#;
    let arguments = ["one two", "a\"b"];
    let command = command(folder.path(), source, &arguments, &[("CLOVER_TEST", "set")]);
    for _ in 0..10 {
        let running = Running::start(&command);
        assert_eq!(running.ending().code, 7);
        let text = running.terminal.all_text();
        let last = text.lines().last();
        assert_eq!(last, Some("one two|a\"b|set"), "the end is missing");
        assert!(text.contains("line 0\n") && text.contains("line 999\n"));
    }
}

#[test]
fn a_program_in_the_safe_box_uses_the_terminal_and_its_folder() {
    let Some(safe_box) = compilers().iter().find(|compiler| compiler.boxed) else {
        return;
    };
    let folder = tempfile::Builder::new()
        .prefix("dossier é ")
        .tempdir()
        .unwrap();
    let source = r#"
        #include <stdio.h>
        #include <stdlib.h>
        int main(int count, char **arguments) {
            char name[20] = "";
            printf("%d %s %s. Name: ", count, arguments[1], getenv("CLOVER_TEST"));
            if (scanf("%19s", name) != 1) return 1;
            FILE *file = fopen("result.txt", "w");
            fprintf(file, "%s", name);
            fclose(file);
            printf("Hello %s\n", name);
            return 7;
        }"#;
    let environment = [("CLOVER_TEST".into(), "set".into())].into();
    let built = program_of(safe_box, folder.path(), source);
    let (program, mut arguments) = safe_box.launch(&built, &environment);
    arguments.push("one two".into());
    let running = Running::start(&Command {
        program,
        arguments,
        folder: folder.path().to_owned(),
        ..Command::default()
    });
    running.wait_for("2 one two set. Name:");
    running.terminal.write("Zoé\r".as_bytes().to_vec());
    running.wait_for("Hello Zoé");
    assert_eq!(running.ending().code, 7);
    let result = fs::read_to_string(folder.path().join("result.txt")).unwrap();
    assert_eq!(result, "Zoé");
}

#[test]
fn a_program_can_ask_and_wait() {
    let (running, _folder) = run(r#"
        #include <stdio.h>
        int main(void) {
            int number;
            printf("Number? ");
            scanf("%d", &number);
            printf("twice %d\n", 2 * number);
            return 0;
        }"#);
    // It writes without a new line, which only shows at once in a terminal.
    running.wait_for("Number?");
    running.terminal.write(b"21".to_vec());
    assert!(running.terminal.press("enter", None, Modifiers::default()));
    running.wait_for("twice 42");
    assert!(running.ending().is_success());
    assert!(!running.terminal.is_running());
    // Nobody reads it anymore, so it can be a shortcut of the window.
    assert!(!running.terminal.press("enter", None, Modifiers::default()));
}

#[test]
fn a_file_can_take_the_place_of_the_keyboard() {
    let folder = tempfile::Builder::new()
        .prefix("dossier é & ")
        .tempdir()
        .unwrap();
    let source = r#"
        #include <stdio.h>
        int main(int count, char **arguments) {
            int number, sum = 0;
            while (scanf("%d", &number) == 1) sum += number;
            printf("sum %d\n", sum);
            for (int i = 1; i < count; i++) printf("[%s]", arguments[i]);
            printf(" done\n");
            return sum;
        }"#;
    let input = folder.path().join("les nombres.txt");
    fs::write(&input, "20\n10\n12").unwrap();
    let arguments = ["a b", "", "say \"hi\" & > x | %PATH% ^ 100% !a!", "c:\\"];
    let command = Command {
        input: Some(input),
        ..command(folder.path(), source, &arguments, &[])
    };
    let running = Running::start(&command);
    let ending = running.ending();
    let text = running.terminal.all_text();
    assert_eq!(ending.code, 42, "{text}");
    assert!(text.contains("sum 42"), "{text}");
    let expected = "[a b][][say \"hi\" & > x | %PATH% ^ 100% !a!][c:\\] done";
    assert!(text.replace('\n', "").contains(expected), "{text}");
}

#[test]
fn stops_a_program_that_never_ends() {
    let (running, _folder) = run(r#"
        #include <stdio.h>
        int main(void) {
            puts("started");
            fflush(stdout);
            for (volatile unsigned i = 0;; i++);
        }"#);
    running.wait_for("started");
    let start = Instant::now();
    running.terminal.stop();
    assert!(running.ending().stopped);
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn survives_endless_output() {
    let (running, _folder) = run(r#"
        #include <stdio.h>
        int main(void) { for (unsigned i = 0;; i++) printf("%u spam spam spam\n", i); }"#);
    running.wait_for("spam");
    std::thread::sleep(Duration::from_millis(300));
    assert!(running.terminal.screen().history <= 5000);
    running.terminal.stop();
    assert!(running.ending().stopped);
}

#[test]
fn explains_a_crash() {
    let (running, _folder) = run("int main(void) { int *volatile p = 0; *p = 1; return 0; }");
    let ending = running.ending();
    assert_eq!(ending.title(), "Crashed", "{ending:?}");
    assert!(ending.reason().unwrap().contains("memory"));
}

#[test]
fn keeps_colors_and_selects_text() {
    let (running, _folder) = run(r#"
        #include <stdio.h>
        int main(void) {
            printf("\033[1;31mred\033[0m plain\nsecond line\n");
            getchar();
            return 0;
        }"#);
    running.wait_for("second line");
    let screen = running.terminal.screen();
    assert_eq!(screen.lines[0][0].text, "red");
    assert!(screen.lines[0][0].style.bold);
    assert_ne!(screen.lines[0][0].style.text, screen.lines[0][1].style.text);
    let selected = || running.terminal.selected_text();
    running.terminal.start_selection(0, 5, false, 2);
    assert_eq!(selected().as_deref(), Some("plain"));
    running.terminal.start_selection(0, 0, false, 1);
    running.terminal.extend_selection(1, 5, true);
    assert_eq!(selected().as_deref(), Some("red plain\nsecond"));
    running.terminal.resize(Size {
        columns: 0,
        lines: 0,
    });
    running.terminal.resize(Size {
        columns: 200,
        lines: 50,
    });
    running.terminal.paste("\n");
    assert!(running.ending().is_success());
}

#[test]
fn a_missing_program_is_an_error() {
    let command = Command {
        program: "/nowhere/program".into(),
        folder: std::env::temp_dir(),
        ..Command::default()
    };
    assert!(Terminal::start(&command, Size::default(), 100, |_| {}).is_err());
}

#[test]
fn opens_the_users_shell() {
    let running = Running::start(&Command::shell(std::env::temp_dir()));
    // A person also types once the shell is there. PowerShell now and then forgets what
    // came before.
    let start = Instant::now();
    while running.terminal.all_text().trim().is_empty() {
        assert!(start.elapsed() < PATIENCE, "the shell never said anything");
        let _ = running.events.recv_timeout(Duration::from_millis(50));
    }
    // The quotes are gone only in the answer, not in what we typed.
    running.terminal.write(b"echo clo''ver\r".to_vec());
    running.wait_for("clover");
}

#[test]
fn runs_a_line_as_a_shell_does() {
    let folder = tempfile::Builder::new()
        .prefix("dossier é & ")
        .tempdir()
        .unwrap();
    let line = "echo first > \"a b.txt\" && echo second >> \"a b.txt\" && exit 3";
    let running = Running::start(&Command::line(line, folder.path().to_owned()));
    assert_eq!(running.ending().code, 3);
    let written = fs::read_to_string(folder.path().join("a b.txt")).unwrap();
    let written: Vec<_> = written.lines().map(str::trim_end).collect();
    assert_eq!(written, ["first", "second"]);

    let line = if cfg!(windows) {
        "echo [%CLOVER_NOTEBOOK_NOTHING%] %OS%"
    } else {
        "echo \"[$CLOVER_NOTEBOOK_NOTHING]\" $((40 + 2))"
    };
    let running = Running::start(&Command::line(line, folder.path().to_owned()));
    assert!(running.ending().is_success());
    let text = running.terminal.all_text();
    let expected = if cfg!(windows) { "Windows_NT" } else { "[] 42" };
    assert!(text.contains(expected), "{text}");
}

#[test]
fn letters_outside_of_ascii_come_and_go() {
    let source = r#"
        #include <stdio.h>
        int main(void) {
            char name[20] = "";
            printf("Prénom : ");
            fflush(stdout);
            if (scanf("%19s", name) != 1) return 1;
            printf("Bonjour, %s…\n", name);
        }"#;
    let (running, _folder) = run(source);
    running.wait_for("Prénom :");
    running.terminal.write("Zoé\r".as_bytes().to_vec());
    running.wait_for("Bonjour, Zoé…");
    assert!(running.ending().is_success());
}

#[test]
fn finds_words_and_places_in_the_output() {
    let source = r#"
        #include <stdio.h>
        int main(void) {
            for (int i = 0; i < 100; i++) printf("Line %d\n", i);
            puts("a long way to a/folder/with/a/long/name/that/does/not/fit/in/one/line/of/it/main.c:12:5: tea");
            puts("日本 tea");
        }"#;
    let (running, _folder) = run(source);
    running.ending();
    running.wait_for("日本");
    let terminal = &running.terminal;
    assert_eq!(terminal.find("line 9", false).len(), 11);
    assert_eq!(terminal.find("line 9", true).len(), 0);
    assert_eq!(terminal.find("", true).len(), 0);
    let first = terminal.find("Line 0", true)[0];
    assert_eq!((first.from, first.to), ((0, 0), (0, 5)));
    let tea = terminal.find("tea", true);
    assert_eq!(tea.len(), 2);
    // Two letters that are twice as wide are before it.
    assert_eq!((tea[1].from.1, tea[1].to.1), (5, 7));

    let columns = terminal.screen().columns;
    let place = terminal.find("main.c:12", true)[0];
    assert!(place.from.0 >= 100 && tea[0].from.0 > 100, "{place:?}");
    terminal.show_line(place.from.0);
    let screen = terminal.screen();
    let line = place.from.0 + screen.scrolled - screen.history;
    let row = terminal.line_at(line, place.from.1);
    let at = row.offset(place.from.0, place.from.1).unwrap();
    assert!(row.text.len() > columns && row.text[at..].starts_with("main.c:12:5"));
    let whole = row.place(at..at + 6).unwrap();
    assert_eq!(whole.from, place.from);
    assert_eq!(row.offset(place.from.0, columns + 5), None);

    terminal.show_line(0);
    let screen = terminal.screen();
    assert_eq!(screen.scrolled, screen.history);
    assert_eq!(terminal.line_at(0, 3).text, "Line 0");
}
