//! Runs the program of some tests in the background.

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use clover_run::ending::Ending;

use crate::Framework;
use crate::read::{Event, Reader};

/// A program can leave others behind that keep its output open.
pub(crate) const LAST_OUTPUT: Duration = Duration::from_millis(500);

pub struct Launch {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    pub folder: PathBuf,
    pub environment: Vec<(String, String)>,
    /// Added in front of `PATH`.
    pub search: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
pub enum Told {
    Test(Event),
    /// The last one, with what belongs to no test.
    Ended(Ending, String),
}

/// A running program. It stops when nobody has this anymore.
pub struct Running {
    pub(crate) stop: Arc<AtomicBool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Running {
    pub(crate) fn new() -> Self {
        Self {
            stop: Arc::default(),
        }
    }

    /// `tell` is called from another thread.
    pub fn start(
        framework: Framework,
        launch: Launch,
        tell: impl Fn(Told) + Send + 'static,
    ) -> io::Result<Self> {
        let (reader, writer) = io::pipe()?;
        let mut command = prepared(&launch);
        command
            .stdin(Stdio::null())
            // In one pipe, so that the order stays.
            .stdout(writer.try_clone()?)
            .stderr(writer);
        let mut child = command.spawn()?;
        // It holds the other end of the pipe.
        drop(command);
        let parts = read_in_background(reader);
        let running = Self::new();
        let stop = running.stop.clone();
        thread::spawn(move || {
            let mut lines = Lines {
                reader: Reader::new(framework),
                rest: Vec::new(),
                tell,
            };
            let status = loop {
                match parts.recv_timeout(Duration::from_millis(20)) {
                    Ok(part) => lines.read(&part),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        // It closed its output, but can go on.
                        thread::sleep(Duration::from_millis(5));
                    }
                }
                if stop.load(Ordering::Acquire) {
                    let _ = child.kill();
                    break child.wait();
                }
                match child.try_wait() {
                    Ok(None) => {}
                    Ok(Some(status)) => break Ok(status),
                    Err(error) => break Err(error),
                }
            };
            while let Ok(part) = parts.recv_timeout(LAST_OUTPUT) {
                lines.read(&part);
            }
            let status = status.ok();
            let mut ending = Ending::of(
                status.and_then(|status| status.code()),
                status.and_then(|status| signal(&launch.program, status)),
            );
            ending.stopped = stop.load(Ordering::Acquire);
            lines.finish(ending);
        });
        Ok(running)
    }
}

/// Without its input and output.
pub(crate) fn prepared(launch: &Launch) -> Command {
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.arguments)
        .current_dir(&launch.folder)
        .envs(launch.environment.iter().map(|(name, value)| (name, value)));
    if !launch.search.is_empty() {
        let usual = std::env::var_os("PATH").unwrap_or_default();
        let folders = launch.search.iter().cloned();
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
    command
}

struct Lines<F> {
    reader: Reader,
    /// A line whose end didn't come yet.
    rest: Vec<u8>,
    tell: F,
}

impl<F: Fn(Told)> Lines<F> {
    fn read(&mut self, part: &[u8]) {
        self.rest.extend_from_slice(part);
        let end = self.rest.iter().rposition(|byte| *byte == b'\n');
        let Some(end) = end else { return };
        let lines: Vec<u8> = self.rest.drain(..=end).collect();
        for line in lines.split_inclusive(|byte| *byte == b'\n') {
            self.read_line(line);
        }
    }

    fn read_line(&mut self, line: &[u8]) {
        let line = String::from_utf8_lossy(line).replace("\r\n", "\n");
        for event in self.reader.read(&line) {
            (self.tell)(Told::Test(event));
        }
    }

    fn finish(mut self, ending: Ending) {
        let rest = std::mem::take(&mut self.rest);
        self.read_line(&rest);
        let (events, outside) = self.reader.finish(&ending);
        for event in events {
            (self.tell)(Told::Test(event));
        }
        (self.tell)(Told::Ended(ending, outside));
    }
}

fn read_in_background(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    // A program that writes faster than we read has to wait.
    let (sender, parts) = mpsc::sync_channel(64);
    thread::spawn(move || {
        let mut part = [0; 16 * 1024];
        while let Ok(length @ 1..) = pipe.read(&mut part) {
            if sender.send(part[..length].to_vec()).is_err() {
                return;
            }
        }
    });
    parts
}

#[cfg(unix)]
pub(crate) fn signal(_: &Path, status: ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(&status)
}

#[cfg(not(unix))]
pub(crate) fn signal(program: &Path, status: ExitStatus) -> Option<i32> {
    clover_toolchain::wsl::signal(program, status.code())
}
