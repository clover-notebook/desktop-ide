//! A terminal with one program or shell in it.
//!
//! Three threads work for each: one reads what the program writes, one keeps the
//! screen up to date, and one waits for the program to end. The window only asks
//! for the screen when it draws.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use portable_pty::{Child, CommandBuilder, ExitStatus, MasterPty, PtySize, native_pty_system};

use clover_toolchain::process;

use crate::blocked::StartError;
use crate::ending::Ending;
use crate::input;
use crate::keys::{self, Modifiers};
#[cfg(windows)]
use crate::letters;
use crate::screen::{self, Match, Row, Screen};

/// How long the rest of the output may take to arrive after a program ended.
const LAST_OUTPUT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: u16,
    pub lines: u16,
}

impl Default for Size {
    fn default() -> Self {
        Self {
            columns: 80,
            lines: 24,
        }
    }
}

impl Size {
    /// Neither a program nor the screen can work with nothing.
    fn usable(self) -> Self {
        Self {
            columns: self.columns.max(2),
            lines: self.lines.max(1),
        }
    }

    fn for_program(self) -> PtySize {
        PtySize {
            rows: self.lines,
            cols: self.columns,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn screen_lines(&self) -> usize {
        self.lines.into()
    }
    fn columns(&self) -> usize {
        self.columns.into()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Command {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    pub folder: PathBuf,
    /// Added to the environment of the app.
    pub environment: Vec<(OsString, OsString)>,
    /// Added in front of `PATH`.
    pub search: Vec<PathBuf>,
    /// What the program reads in place of the keyboard.
    pub input: Option<PathBuf>,
}

impl Command {
    /// The user's own shell.
    pub fn shell(folder: PathBuf) -> Self {
        let program = if cfg!(windows) {
            // PowerShell 7 if it is installed. The other is part of Windows.
            find_in_path("pwsh.exe").unwrap_or_else(|| "powershell.exe".into())
        } else {
            std::env::var_os("SHELL")
                .map(PathBuf::from)
                .filter(|shell| shell.is_file())
                .unwrap_or_else(|| "/bin/sh".into())
        };
        let mut arguments = Vec::new();
        // Programs opened from the desktop don't have the settings that people
        // make in their login files.
        if cfg!(target_os = "macos") {
            arguments.push("-l".into());
        } else if cfg!(windows) {
            arguments.push("-NoLogo".into());
        }
        Self {
            program,
            arguments,
            folder,
            ..Self::default()
        }
    }

    /// What someone wrote as they would in a terminal, for the shell that every
    /// computer with this system has.
    pub fn line(line: &str, folder: PathBuf) -> Self {
        let mut command = Self {
            folder,
            ..Self::default()
        };
        if cfg!(windows) {
            let shell = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
            command.program = shell.into();
            let words = ["/d", "/v:off", "/c", "%CLOVER_NOTEBOOK_LINE%"];
            command.arguments = words.map(OsString::from).to_vec();
            // Only the variable is replaced on the way, not what is inside of it.
            let line = input::with_variables(line, |name| std::env::var(name).ok());
            let variable = ("CLOVER_NOTEBOOK_LINE".into(), line.into());
            command.environment.push(variable);
        } else {
            // Apps for macOS don't know where people installed their tools, but the
            // shell finds out when they sign in.
            let (shell, words): (_, &[&str]) = match cfg!(target_os = "macos") {
                true => ("/bin/zsh", &["-l", "-c"]),
                false => ("/bin/sh", &["-c"]),
            };
            command.program = shell.into();
            command.arguments = words.iter().map(OsString::from).collect();
            command.arguments.push(line.into());
        }
        command
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    process::folders()
        .into_iter()
        .map(|folder| folder.join(name))
        .find(|path| path.is_file())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The screen looks different now.
    Changed,
    Title(String),
    Bell,
    /// The program puts text into the clipboard.
    Copy(String),
    Ended(Ending),
}

type OnEvent = Arc<dyn Fn(Event) + Send + Sync>;
type Writer = Arc<Mutex<Option<mpsc::Sender<Vec<u8>>>>>;

#[derive(Clone)]
struct Listener {
    on_event: OnEvent,
    writer: Writer,
    size: Arc<Mutex<Size>>,
}

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        match event {
            TermEvent::Title(title) => (self.on_event)(Event::Title(title)),
            TermEvent::ResetTitle => (self.on_event)(Event::Title(String::new())),
            TermEvent::Bell => (self.on_event)(Event::Bell),
            TermEvent::ClipboardStore(_, text) => (self.on_event)(Event::Copy(text)),
            // Answers to questions of the program, such as where the cursor is.
            TermEvent::PtyWrite(text) => send(&self.writer, text.into_bytes()),
            TermEvent::TextAreaSizeRequest(answer) => {
                let Size { columns, lines } = *lock(&self.size);
                let size = WindowSize {
                    num_lines: lines,
                    num_cols: columns,
                    cell_width: 1,
                    cell_height: 1,
                };
                send(&self.writer, answer(size).into_bytes());
            }
            // A program must not read the clipboard without a question.
            _ => {}
        }
    }
}

pub struct Terminal {
    term: Arc<Mutex<Term<Listener>>>,
    writer: Writer,
    size: Arc<Mutex<Size>>,
    /// Closed once the program ended, so that Windows sends the last output.
    master: Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>,
    process: Option<u32>,
    stopped: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
}

/// A panic elsewhere must not take every terminal with it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

fn send(writer: &Writer, bytes: Vec<u8>) {
    if let Some(sender) = &*lock(writer) {
        let _ = sender.send(bytes);
    }
}

fn history(term: &Term<Listener>) -> i32 {
    -term.topmost_line().0
}

impl Terminal {
    /// `on_event` is called from other threads.
    pub fn start(
        command: &Command,
        size: Size,
        history: usize,
        on_event: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, StartError> {
        let size = size.usable();
        let failed =
            |error: &dyn std::fmt::Display| StartError::new(error.to_string(), &command.program);
        let pair = native_pty_system()
            .openpty(size.for_program())
            .map_err(|error| failed(&format!("{error:#}")))?;
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| failed(&error))?;
        let input = pair.master.take_writer().map_err(|error| failed(&error))?;

        let on_event: OnEvent = Arc::new(on_event);
        let size = Arc::new(Mutex::new(size));
        let writer = Arc::new(Mutex::new(Some(write_in_background(input))));
        let listener = Listener {
            on_event: on_event.clone(),
            writer: writer.clone(),
            size: size.clone(),
        };
        let config = Config {
            scrolling_history: history,
            ..Config::default()
        };
        let term = Arc::new(Mutex::new(Term::new(config, &*lock(&size), listener)));
        let mut terminal = Self {
            term: term.clone(),
            writer: writer.clone(),
            size,
            master: Arc::new(Mutex::new(Some(pair.master))),
            process: None,
            stopped: Arc::default(),
            ended: Arc::default(),
        };

        let (finished, all_output) = mpsc::channel();
        let changed = on_event.clone();
        thread::spawn(move || {
            show_output(&read_in_background(reader), &term, &*changed);
            let _ = finished.send(());
        });
        // Windows only lets a program start once somebody reads the output.
        #[cfg(windows)]
        letters::use_utf8(&*pair.slave);
        let mut child = pair
            .slave
            .spawn_command(prepare(command))
            .map_err(|error| failed(&format!("{error:#}")))?;
        // As long as we hold this end, reading would never come to an end.
        drop(pair.slave);
        let process = child.process_id();
        terminal.process = process;
        let (master, stopped, ended) = (
            terminal.master.clone(),
            terminal.stopped.clone(),
            terminal.ended.clone(),
        );
        let starter = command.program.clone();
        thread::spawn(move || {
            let status = wait_for_end(&mut *child, process);
            ended.store(true, Ordering::Release);
            lock(&writer).take();
            lock(&master).take();
            // A program can leave others behind that keep the terminal open.
            let _ = all_output.recv_timeout(LAST_OUTPUT);
            let ending = match status {
                Ok(status) => Ending {
                    code: status.exit_code(),
                    signal: status.signal().map(str::to_owned),
                    stopped: stopped.load(Ordering::Acquire),
                },
                Err(_) => Ending {
                    code: 1,
                    ..Ending::default()
                },
            };
            on_event(Event::Ended(ending.with_signal_of(&starter)));
        });
        Ok(terminal)
    }

    pub fn is_running(&self) -> bool {
        !self.ended.load(Ordering::Acquire)
    }

    pub fn screen(&self) -> Screen {
        screen::read(&*lock(&self.term))
    }

    pub fn write(&self, bytes: Vec<u8>) {
        lock(&self.term).scroll_display(Scroll::Bottom);
        send(&self.writer, bytes);
    }

    /// Returns whether the key meant something.
    pub fn press(&self, key: &str, typed: Option<&str>, modifiers: Modifiers) -> bool {
        // The keys go to the window again once nobody reads them here.
        if !self.is_running() {
            return false;
        }
        let application_cursor = lock(&self.term).mode().contains(TermMode::APP_CURSOR);
        let Some(bytes) = keys::encode(key, typed, modifiers, application_cursor) else {
            return false;
        };
        self.write(bytes);
        true
    }

    pub fn paste(&self, text: &str) {
        let marked = lock(&self.term).mode().contains(TermMode::BRACKETED_PASTE);
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        self.write(if marked {
            // Text that pretends the paste is over could run commands.
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
        } else {
            text.into_bytes()
        });
    }

    pub fn resize(&self, size: Size) {
        let size = size.usable();
        if std::mem::replace(&mut *lock(&self.size), size) == size {
            return;
        }
        lock(&self.term).resize(size);
        if let Some(master) = &*lock(&self.master) {
            let _ = master.resize(size.for_program());
        }
    }

    /// Positive goes back in time.
    pub fn scroll(&self, lines: i32) {
        let mut term = lock(&self.term);
        // Full-screen programs such as less have no history. They expect keys.
        if term
            .mode()
            .contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
        {
            let key = if lines > 0 { "up" } else { "down" };
            let application = term.mode().contains(TermMode::APP_CURSOR);
            drop(term);
            let bytes =
                keys::encode(key, None, Modifiers::default(), application).unwrap_or_default();
            send(&self.writer, bytes.repeat(lines.unsigned_abs() as usize));
        } else {
            term.scroll_display(Scroll::Delta(lines));
        }
    }

    pub fn scroll_to_end(&self) {
        lock(&self.term).scroll_display(Scroll::Bottom);
    }

    /// `line` counts from the top of what is shown. `after` is the right half of
    /// the character. One click selects freely, two a word and three a line.
    pub fn start_selection(&self, line: usize, column: usize, after: bool, clicks: usize) {
        let mut term = lock(&self.term);
        let kind = match clicks {
            0 | 1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        let point = point_at(&term, line, column);
        term.selection = Some(Selection::new(kind, point, side(after)));
    }

    pub fn extend_selection(&self, line: usize, column: usize, after: bool) {
        let mut term = lock(&self.term);
        let point = point_at(&term, line, column);
        if let Some(selection) = &mut term.selection {
            selection.update(point, side(after));
        }
    }

    pub fn select_all(&self) {
        let mut term = lock(&self.term);
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        term.selection = Some(selection);
    }

    pub fn clear_selection(&self) {
        lock(&self.term).selection = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        lock(&self.term)
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    /// Everything it showed, without colors.
    pub fn all_text(&self) -> String {
        let term = lock(&self.term);
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        term.bounds_to_string(start, end).trim_end().to_owned()
    }

    /// The whole line of output around a place on the screen, also where it was too long
    /// for the window, and where each of its characters is.
    pub fn line_at(&self, line: usize, column: usize) -> Row {
        let term = lock(&self.term);
        let point = point_at(&term, line, column);
        let above = history(&term);
        screen::rows(&term, Some(point.line))
            .into_iter()
            .find(|row| row.contains((point.line.0 + above) as usize))
            .unwrap_or_default()
    }

    /// Where these words are, from the first line that it still knows.
    pub fn find(&self, words: &str, match_case: bool) -> Vec<Match> {
        let rows = screen::rows(&lock(&self.term), None);
        rows.iter()
            .flat_map(|row| row.find(words, match_case))
            .collect()
    }

    /// Scrolls to a line, counted from the first one that it still knows.
    pub fn show_line(&self, line: usize) {
        let mut term = lock(&self.term);
        let lines = term.screen_lines() as i32;
        let (history, scrolled) = (history(&term), term.grid().display_offset() as i32);
        let shown = line as i32 - history + scrolled;
        if !(0..lines).contains(&shown) {
            // In the middle, so that what is around it shows too.
            term.scroll_display(Scroll::Delta(lines / 2 - shown));
        }
    }

    /// Ends the program and everything it started.
    pub fn stop(&self) {
        if !self.is_running() {
            return;
        }
        self.stopped.store(true, Ordering::Release);
        let Some(process) = self.process else { return };
        let ended = self.ended.clone();
        thread::spawn(move || end_process(process, &ended));
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop();
    }
}

fn prepare(command: &Command) -> CommandBuilder {
    let mut builder = match &command.input {
        Some(file) => input::from_file(&command.program, &command.arguments, file),
        None => {
            let mut builder = CommandBuilder::new(&command.program);
            builder.args(&command.arguments);
            builder
        }
    };
    builder.cwd(&command.folder);
    builder.env("TERM", "xterm-256color");
    builder.env("COLORTERM", "truecolor");
    builder.env("TERM_PROGRAM", "Clover-Notebook");
    if !command.search.is_empty() {
        let usual = builder
            .get_env("PATH")
            .map(OsString::from)
            .unwrap_or_default();
        let folders = command
            .search
            .iter()
            .cloned()
            .chain(std::env::split_paths(&usual));
        if let Ok(path) = std::env::join_paths(folders) {
            builder.env("PATH", path);
        }
    }
    for (name, value) in &command.environment {
        builder.env(name, value);
    }
    builder
}

fn point_at<T>(term: &Term<T>, line: usize, column: usize) -> Point {
    let line = line.min(term.screen_lines() - 1) as i32 - term.grid().display_offset() as i32;
    Point::new(Line(line), Column(column.min(term.columns() - 1)))
}

fn side(after: bool) -> Side {
    if after { Side::Right } else { Side::Left }
}

/// Writing waits while a program doesn't read, which must not stop the window.
fn write_in_background(mut input: Box<dyn Write + Send>) -> mpsc::Sender<Vec<u8>> {
    let (sender, receiver) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        for bytes in receiver {
            if input
                .write_all(&bytes)
                .and_then(|()| input.flush())
                .is_err()
            {
                return;
            }
        }
    });
    sender
}

fn read_in_background(mut output: Box<dyn Read + Send>) -> mpsc::Receiver<Vec<u8>> {
    // The limit makes a program wait that writes faster than we can show, so it
    // can't fill the memory.
    let (sender, receiver) = mpsc::sync_channel(16);
    thread::spawn(move || {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(length @ 1..) = output.read(&mut buffer) {
            if sender.send(buffer[..length].to_vec()).is_err() {
                return;
            }
        }
    });
    receiver
}

fn show_output(
    output: &mpsc::Receiver<Vec<u8>>,
    term: &Mutex<Term<Listener>>,
    on_event: &(dyn Fn(Event) + Send + Sync),
) {
    let mut parser: Processor = Processor::new();
    loop {
        // Programs can ask to show several changes in one step, but not forever.
        let bytes = match parser.sync_timeout().sync_timeout() {
            Some(end) => output.recv_timeout(end.saturating_duration_since(Instant::now())),
            None => output
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match bytes {
            Ok(bytes) => parser.advance(&mut *lock(term), &bytes),
            Err(mpsc::RecvTimeoutError::Timeout) => parser.stop_sync(&mut *lock(term)),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                parser.stop_sync(&mut *lock(term));
                on_event(Event::Changed);
                return;
            }
        }
        on_event(Event::Changed);
    }
}

/// On a Mac, a debugger takes the program over as if it had started it. Waiting for
/// it then fails until the debugger gives it back, although it still runs.
fn wait_for_end(
    child: &mut (dyn Child + Send + Sync),
    process: Option<u32>,
) -> std::io::Result<ExitStatus> {
    loop {
        let status = child.wait();
        if status.is_ok() || !process.is_some_and(exists) {
            return status;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
fn exists(process: u32) -> bool {
    use rustix::process::{Pid, test_kill_process};
    let pid = i32::try_from(process).ok().and_then(Pid::from_raw);
    pid.is_some_and(|pid| test_kill_process(pid).is_ok())
}

#[cfg(windows)]
fn exists(_: u32) -> bool {
    false
}

#[cfg(unix)]
fn end_process(process: u32, ended: &AtomicBool) {
    use rustix::process::{Pid, Signal, kill_process, kill_process_group};
    let Some(pid) = i32::try_from(process).ok().and_then(Pid::from_raw) else {
        return;
    };
    // The program leads a group of its own, with everything it started.
    let _ = kill_process_group(pid, Signal::TERM);
    let _ = kill_process_group(pid, Signal::HUP);
    for _ in 0..25 {
        thread::sleep(Duration::from_millis(20));
        if ended.load(Ordering::Acquire) {
            break;
        }
    }
    // What is left ignored the request. The number still belongs to this group
    // as long as one of its members lives, and to nobody else.
    let _ = kill_process_group(pid, Signal::KILL);
    if !ended.load(Ordering::Acquire) {
        let _ = kill_process(pid, Signal::KILL);
    }
}

#[cfg(windows)]
fn end_process(process: u32, _: &AtomicBool) {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/T", "/PID", &process.to_string()])
        .creation_flags(NO_WINDOW)
        .output();
}
