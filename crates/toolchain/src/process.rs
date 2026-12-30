//! Runs a tool, keeps what it says and stops it when the user does.

use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crate::{words, wsl};

pub struct Finished {
    pub status: ExitStatus,
    pub output: String,
    pub errors: String,
}

/// No black window flashes up on Windows.
pub fn command(program: &std::path::Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    // Messages are read by us, so they have to be in English.
    // `LANGUAGE` would win over the other one.
    command.env("LC_ALL", "C.UTF-8").env("LANGUAGE", "en");
    command
}

/// `Ok(None)` means that it was stopped.
pub fn run(command: Command, stop: &AtomicBool) -> io::Result<Option<Finished>> {
    run_with(command, stop, b"")
}

/// The same with a short input.
pub fn run_with(command: Command, stop: &AtomicBool, input: &[u8]) -> io::Result<Option<Finished>> {
    let (mut command, wsl) = wsl::wrap(command);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Most get no input. The usual way for that, `NUL`, looks like a terminal to programs
    // on Windows, and some wait for keys there forever.
    if let Some(mut pipe) = child.stdin.take() {
        // One that ends before it reads everything says why by itself.
        let _ = pipe.write_all(input);
    }
    // Both are read at the same time: a full pipe would stop the tool forever.
    let output = child.stdout.take().map(read_all);
    let errors = child.stderr.take().map(read_all);
    let mut pause = Duration::from_millis(1);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    let text = |reader: Option<thread::JoinHandle<String>>| {
        let text = reader.and_then(|reader| reader.join().ok());
        let text = text.unwrap_or_default();
        match &wsl {
            Some(wsl) => wsl.outside(&text),
            None => text,
        }
    };
    Ok(Some(Finished {
        status,
        output: text(output),
        errors: text(errors),
    }))
}

fn read_all(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        words::read(&bytes)
    })
}
