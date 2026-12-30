//! Runs the program of a notebook, and tells what it writes and in which cell.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;

use crate::media::{Picture, Sound};
use crate::recorder::{Drawn, Media, Recorder};

/// More text than this isn't shown.
pub const MOST_TEXT: usize = 1024 * 1024;
/// A program can leave others behind that keep its output open.
const LAST_OUTPUT: Duration = Duration::from_millis(500);

pub struct Launch {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    pub folder: PathBuf,
    pub environment: Vec<(String, String)>,
    /// Added in front of `PATH`.
    pub search: Vec<PathBuf>,
    /// So many cells are silent.
    pub replayed: usize,
    pub steps: usize,
    pub quiet_end: bool,
    /// What they read.
    pub input: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// This step starts now. Its number counts all steps, also the silent ones.
    Step(usize),
    Text(String),
    /// More was written than is shown.
    TooMuch,
    /// All charts of the step that ran until now.
    Drawn(Drawn),
    Picture(Picture),
    Sound(Sound),
    Ended(Ending),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ending {
    /// Every cell came to its end, so the session can go on from here.
    pub is_complete: bool,
    pub stopped: bool,
    /// Why it had to end, if it drew something that makes no sense.
    pub refused: Option<String>,
    pub code: Option<i32>,
    /// On Linux and macOS, what ended it, such as a wrong pointer.
    pub signal: Option<i32>,
    /// What was typed and what the clocks said, with everything from before.
    pub input: Vec<u8>,
    pub times: Vec<i64>,
}

/// A running program.
pub struct Running {
    input: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    typed: Arc<Mutex<Vec<u8>>>,
    stop: Arc<AtomicBool>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Running {
    /// `on_event` is called from other threads. `past` is what the clocks said to
    /// the silent cells.
    pub fn start(
        launch: Launch,
        past: Vec<i64>,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let (reader, writer) = io::pipe()?;
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.arguments)
            .current_dir(&launch.folder)
            .envs(launch.environment)
            .stdin(Stdio::piped())
            // In one pipe, so that the order stays.
            .stdout(writer.try_clone()?)
            .stderr(writer);
        if !launch.search.is_empty() {
            let usual = std::env::var_os("PATH").unwrap_or_default();
            let folders = launch.search.into_iter();
            if let Ok(path) = std::env::join_paths(folders.chain(std::env::split_paths(&usual))) {
                command.env("PATH", path);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(NO_WINDOW);
        }
        let mut child = command.spawn()?;
        // It holds the other end of the pipe.
        drop(command);
        let (input, lines) = mpsc::channel::<Vec<u8>>();
        if let Some(mut pipe) = child.stdin.take() {
            // A program that never reads must not hold up the window.
            thread::spawn(move || {
                for line in lines {
                    if pipe.write_all(&line).and_then(|()| pipe.flush()).is_err() {
                        return;
                    }
                }
            });
        }
        if !launch.input.is_empty() {
            let _ = input.send(launch.input.clone());
        }
        let running = Self {
            input: Mutex::new(Some(input)),
            typed: Arc::new(Mutex::new(launch.input)),
            stop: Arc::default(),
        };
        let (sender, parts) = mpsc::channel();
        read_in_background(reader, sender);
        let (stop, typed) = (running.stop.clone(), running.typed.clone());
        let (replayed, steps) = (launch.replayed, launch.steps);
        let quiet_from = if launch.quiet_end { steps } else { usize::MAX };
        thread::spawn(move || {
            let mut listener = Listener {
                words: Words::default(),
                replayed,
                quiet_from,
                step: None,
                shown: 0,
                recorder: Recorder::default(),
                refused: None,
                times: past,
                on_event: Box::new(on_event),
            };
            let status = loop {
                match parts.recv_timeout(Duration::from_millis(20)) {
                    Ok(part) => listener.read(&part),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        // It closed its output, but can go on.
                        thread::sleep(Duration::from_millis(5));
                    }
                }
                if stop.load(Ordering::Acquire) || listener.refused.is_some() {
                    let _ = child.kill();
                    break child.wait();
                }
                match child.try_wait() {
                    Ok(None) => {}
                    Ok(Some(status)) => break Ok(status),
                    // On a Mac, a debugger takes the program over as if it had started it.
                    Err(_) if exists(child.id()) => {}
                    Err(error) => break Err(error),
                }
            };
            while let Ok(part) = parts.recv_timeout(LAST_OUTPUT) {
                listener.read(&part);
            }
            listener.finish();
            listener.show_charts();
            let status = status.ok();
            let ending = Ending {
                is_complete: listener.step == Some(steps)
                    // A debugger can keep it for itself. After the last cell nothing
                    // is left that can fail.
                    && status.is_none_or(|status| status.success())
                    && listener.refused.is_none(),
                refused: listener.refused.take(),
                stopped: stop.load(Ordering::Acquire),
                code: status.and_then(|status| status.code()),
                signal: status.and_then(|status| signal(&launch.program, status)),
                input: lock(&typed).clone(),
                times: std::mem::take(&mut listener.times),
            };
            (listener.on_event)(Event::Ended(ending));
        });
        Ok(running)
    }

    /// Gives the program a line.
    pub fn send(&self, text: &str) {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(b'\n');
        lock(&self.typed).extend_from_slice(&bytes);
        if let Some(input) = &*lock(&self.input) {
            let _ = input.send(bytes);
        }
    }

    /// Tells the program that nothing more comes.
    pub fn end_input(&self) {
        lock(&self.input).take();
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[cfg(unix)]
fn exists(process: u32) -> bool {
    use rustix::process::{Pid, test_kill_process};
    let pid = i32::try_from(process).ok().and_then(Pid::from_raw);
    pid.is_some_and(|pid| test_kill_process(pid).is_ok())
}

#[cfg(not(unix))]
fn exists(_: u32) -> bool {
    false
}

#[cfg(unix)]
fn signal(_: &Path, status: ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(&status)
}

/// WSL says with its own number which signal ended a program.
#[cfg(not(unix))]
fn signal(program: &Path, status: ExitStatus) -> Option<i32> {
    let is_linux = program.file_name()?.eq_ignore_ascii_case("wsl.exe");
    let code = status.code().filter(|code| (129..160).contains(code));
    code.filter(|_| is_linux).map(|code| code - 128)
}

fn read_in_background(mut pipe: impl Read + Send + 'static, sender: mpsc::Sender<Vec<u8>>) {
    thread::spawn(move || {
        let mut part = vec![0; 16 * 1024];
        while let Ok(count @ 1..) = pipe.read(&mut part) {
            if sender.send(part[..count].to_vec()).is_err() {
                return;
            }
        }
    });
}

struct Listener {
    words: Words,
    replayed: usize,
    quiet_from: usize,
    step: Option<usize>,
    shown: usize,
    recorder: Recorder,
    /// Nothing counts anymore after it.
    refused: Option<String>,
    times: Vec<i64>,
    on_event: Box<dyn Fn(Event) + Send>,
}

impl Listener {
    fn read(&mut self, bytes: &[u8]) {
        let found = self.words.read(bytes);
        self.tell(found);
    }

    fn finish(&mut self) {
        let found = self.words.finish();
        self.tell(found);
    }

    fn tell(&mut self, found: Vec<Word>) {
        for word in found {
            if self.refused.is_some() {
                return;
            }
            // What a program writes before the first cell, such as a report of the
            // checks, belongs to what runs now.
            let step = self.step.unwrap_or(0);
            let is_silent = step < self.replayed || step >= self.quiet_from;
            match word {
                Word::Step(step) => {
                    self.show_charts();
                    self.step = Some(step);
                    if step >= self.replayed {
                        (self.on_event)(Event::Step(step));
                    }
                }
                Word::Time(time) if !is_silent => self.times.push(time),
                Word::Text(text) if !is_silent && self.shown < MOST_TEXT => {
                    self.shown += text.len();
                    (self.on_event)(Event::Text(text));
                    if self.shown >= MOST_TEXT {
                        (self.on_event)(Event::TooMuch);
                    }
                }
                Word::Drawing(what, message) if !is_silent => {
                    match self.recorder.read(what, &message) {
                        Ok(None) => {}
                        Ok(Some(Media::Picture(one))) => (self.on_event)(Event::Picture(one)),
                        Ok(Some(Media::Sound(one))) => (self.on_event)(Event::Sound(one)),
                        Err(problem) => self.refused = Some(problem),
                    }
                }
                Word::Time(_) | Word::Text(_) | Word::Drawing(..) => {}
            }
        }
    }

    fn show_charts(&mut self) {
        let drawn = self.recorder.take();
        if drawn != Drawn::default() {
            (self.on_event)(Event::Drawn(drawn));
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Word {
    Step(usize),
    Time(i64),
    Text(String),
    /// Something for the recorder.
    Drawing(char, Vec<u8>),
}

const START: &[u8] = b"\x1b]clover;";

/// Separates what the program writes from what our part of it tells.
#[derive(Default)]
pub(crate) struct Words {
    rest: Vec<u8>,
    /// So much of it is known to have no end of a mark. A picture has millions of
    /// letters and comes in small parts.
    searched: usize,
}

impl Words {
    pub(crate) fn read(&mut self, bytes: &[u8]) -> Vec<Word> {
        self.rest.extend_from_slice(bytes);
        let mut found = Vec::new();
        loop {
            let at = self
                .rest
                .windows(START.len())
                .position(|part| part == START);
            let Some(at) = at else { break };
            let from = self.searched.max(at);
            let length = self.rest[from..].iter().position(|&byte| byte == b'\x07');
            let Some(length) = length.map(|length| from - at + length) else {
                // The rest of it comes with the next part.
                let text: Vec<_> = self.rest.drain(..at).collect();
                add_text(&mut found, &text);
                self.searched = self.rest.len();
                return found;
            };
            self.searched = 0;
            let part: Vec<_> = self.rest.drain(..=at + length).collect();
            add_text(&mut found, &part[..at]);
            found.extend(read_word(&part[at + START.len()..part.len() - 1]));
        }
        // Something at the end may only be the beginning of a mark or a letter.
        let keep = (1..START.len().min(self.rest.len() + 1))
            .rev()
            .find(|&length| self.rest.ends_with(&START[..length]))
            .unwrap_or_else(|| unfinished_letter(&self.rest));
        let whole = self.rest.len() - keep;
        let text: Vec<_> = self.rest.drain(..whole).collect();
        add_text(&mut found, &text);
        found
    }

    fn finish(&mut self) -> Vec<Word> {
        let mut found = Vec::new();
        add_text(&mut found, &std::mem::take(&mut self.rest));
        found
    }
}

/// A letter says what it is about, and capital ones are drawings.
fn read_word(told: &[u8]) -> Option<Word> {
    let (what, told) = told.split_at_checked(2)?;
    let number = || str::from_utf8(told).ok();
    match what {
        b"c;" => number()?.parse().ok().map(Word::Step),
        b"t;" => number()?.parse().ok().map(Word::Time),
        [kind @ b'A'..=b'Z', b';'] => {
            let message = BASE64_STANDARD.decode(told).ok()?;
            Some(Word::Drawing(char::from(*kind), message))
        }
        _ => None,
    }
}

fn add_text(found: &mut Vec<Word>, bytes: &[u8]) {
    if !bytes.is_empty() {
        found.push(Word::Text(String::from_utf8_lossy(bytes).into_owned()));
    }
}

/// How many bytes at the end belong to a letter whose rest is missing.
fn unfinished_letter(bytes: &[u8]) -> usize {
    let tail = &bytes[bytes.len().saturating_sub(3)..];
    for (back, &byte) in tail.iter().rev().enumerate() {
        let length = match byte {
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf7 => 4,
            0x80..=0xbf => continue,
            _ => return 0,
        };
        return if back + 1 < length { back + 1 } else { 0 };
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_marks_from_text() {
        let whole =
            "a\x1b]clover;c;0\x07é\x1b[1mb\x1b]clover;t;-5\x07\x1b]clover;P;AQI=\x07".as_bytes();
        // Wherever the pipe cuts it, the result is the same.
        for size in 1..whole.len() {
            let mut words = Words::default();
            let mut found = Vec::new();
            for part in whole.chunks(size) {
                found.extend(words.read(part));
            }
            found.extend(words.finish());
            let mut joined: Vec<Word> = Vec::new();
            for word in found {
                match (joined.last_mut(), word) {
                    (Some(Word::Text(text)), Word::Text(more)) => text.push_str(&more),
                    (_, word) => joined.push(word),
                }
            }
            let text = |words: &str| Word::Text(words.into());
            let wanted = [
                text("a"),
                Word::Step(0),
                text("é\x1b[1mb"),
                Word::Time(-5),
                Word::Drawing('P', vec![1, 2]),
            ];
            assert_eq!(joined, wanted, "in parts of {size}");
        }
    }

    #[test]
    fn does_not_wait_for_bytes_that_never_come() {
        let mut words = Words::default();
        assert_eq!(words.read(b"a\xc3"), [Word::Text("a".into())]);
        assert_eq!(words.read(b"b"), [Word::Text("\u{fffd}b".into())]);
        assert!(words.read(b"\x1b").is_empty());
        assert_eq!(words.finish(), [Word::Text("\x1b".into())]);
    }
}
