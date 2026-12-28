//! Runs CMake and everything that it starts, and gives its words line by line.

use std::io::{self, BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

use clover_toolchain::words;

/// How often to look whether someone wants to stop.
const PAUSE: Duration = Duration::from_millis(50);
/// How long everything gets to end by itself.
#[cfg(unix)]
const PATIENCE: Duration = Duration::from_secs(2);

pub struct Finished {
    pub is_good: bool,
    pub output: String,
}

/// `Ok(None)` means that it was stopped.
pub fn run(
    mut command: Command,
    stop: &AtomicBool,
    mut on_line: impl FnMut(&str),
) -> io::Result<Option<Finished>> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // CMake starts a build tool, and that starts compilers. All of them have to
        // end when someone stops the build.
        command.process_group(0);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (send, lines) = mpsc::channel();
    if let Some(pipe) = child.stdout.take() {
        read_lines(pipe, send.clone());
    }
    if let Some(pipe) = child.stderr.take() {
        read_lines(pipe, send);
    }
    let mut output = String::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            end(&mut child, &lines);
            return Ok(None);
        }
        match lines.recv_timeout(PAUSE) {
            Ok(line) => {
                on_line(&line);
                output.push_str(&line);
                output.push('\n');
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let is_good = child.wait()?.success();
    Ok(Some(Finished { is_good, output }))
}

fn read_lines(pipe: impl Read + Send + 'static, send: Sender<String>) {
    thread::spawn(move || {
        let mut pipe = BufReader::new(pipe);
        let mut bytes = Vec::new();
        while pipe
            .read_until(b'\n', &mut bytes)
            .is_ok_and(|count| count > 0)
        {
            let line = words::read(&bytes);
            if send.send(line.trim_end().to_owned()).is_err() {
                break;
            }
            bytes.clear();
        }
    });
}

#[cfg(unix)]
fn end(child: &mut Child, lines: &Receiver<String>) {
    use rustix::process::{Pid, Signal, kill_process_group};
    let group = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
    let Some(group) = group else { return };
    // Ninja gives each compiler a group of its own, so only Ninja can end them. It does
    // that when it is asked politely. The lines end with the last of them.
    let _ = kill_process_group(group, Signal::TERM);
    let end = Instant::now() + PATIENCE;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        if let Err(RecvTimeoutError::Disconnected) = lines.recv_timeout(left) {
            break;
        }
    }
    let _ = kill_process_group(group, Signal::KILL);
    let _ = child.wait();
}

#[cfg(windows)]
fn end(child: &mut Child, _: &Receiver<String>) {
    let mut command = clover_toolchain::process::command("taskkill".as_ref());
    let _ = command
        .args(["/F", "/T", "/PID", &child.id().to_string()])
        .output();
    let _ = child.kill();
    let _ = child.wait();
}
