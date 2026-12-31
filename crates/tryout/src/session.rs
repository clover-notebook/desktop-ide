//! Keeps the program with the function running and asks it for results.

use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

/// Marks where an answer begins and where it ends.
const SIGN: u8 = 30;
/// More that a function prints than this isn't kept.
const MOST_PRINTED: usize = 16 * 1024;
/// More than any answer has: what isn't one ends here.
const MOST_ANSWER: usize = 1024 * 1024;

/// What a person gives for one parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum Given {
    /// As it is written, such as `-3` or `1.5e3`.
    Number(String),
    Text(String),
    List(Vec<String>),
}

impl Given {
    fn write(&self, line: &mut String) {
        match self {
            Self::Number(number) => *line += number,
            Self::Text(text) => {
                line.push('x');
                line.extend(text.bytes().map(|byte| format!("{byte:02x}")));
            }
            Self::List(numbers) => {
                *line += &numbers.len().to_string();
                for number in numbers {
                    line.push(' ');
                    *line += number;
                }
            }
        }
        line.push(' ');
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Result {
    /// It returns nothing.
    Nothing,
    Real(f64),
    Whole(i128),
    Truth(bool),
    Letter(u8),
    Text(String),
    NullPointer,
    List(Vec<f64>),
    /// Something that can't be shown, such as a structure.
    Other,
    /// It threw an exception, with these words if it has some.
    Threw(String),
}

impl Result {
    /// For a curve.
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Real(value) => Some(*value),
            Self::Whole(value) => Some(*value as f64),
            Self::Truth(value) => Some(f64::from(u8::from(*value))),
            Self::Letter(value) => Some(f64::from(*value)),
            _ => None,
        }
    }

    fn read(words: &str) -> Option<Self> {
        let rest = words.get(1..)?;
        Some(match words.as_bytes()[0] {
            b'v' => Self::Nothing,
            b'r' => Self::Real(rest.replace("-nan", "nan").parse().ok()?),
            b'i' => Self::Whole(rest.parse().ok()?),
            b'b' => Self::Truth(rest != "0"),
            b'c' => Self::Letter(rest.parse::<i32>().ok()? as u8),
            b't' => Self::Text(text(rest)),
            b'0' => Self::NullPointer,
            b'l' => Self::List(numbers(rest)?),
            b'x' => Self::Threw(text(rest)),
            _ => Self::Other,
        })
    }
}

fn text(words: &str) -> String {
    let (pairs, _) = words.as_bytes().as_chunks::<2>();
    let bytes = pairs.iter().map_while(|pair| {
        let pair = std::str::from_utf8(pair).ok()?;
        u8::from_str_radix(pair, 16).ok()
    });
    String::from_utf8_lossy(&bytes.collect::<Vec<_>>()).into_owned()
}

fn numbers(words: &str) -> Option<Vec<f64>> {
    let each = words.split_whitespace();
    each.map(|word| Result::read(word)?.number()).collect()
}

/// What is behind a pointer after the call, in the order of these parameters.
#[derive(Clone, Debug, PartialEq)]
pub enum Changed {
    Text(String),
    List(Vec<f64>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub result: Result,
    pub changed: Vec<Changed>,
    /// What the function printed itself.
    pub printed: String,
}

impl Answer {
    fn read(printed: &[u8], words: &[u8]) -> Self {
        let words = String::from_utf8_lossy(words);
        let mut parts = words.split('\t');
        let result = parts.next().and_then(Result::read).unwrap_or(Result::Other);
        let changed = parts.filter_map(|part| match part.split_at_checked(1)? {
            ("T", rest) => Some(Changed::Text(text(rest))),
            ("L", rest) => Some(Changed::List(numbers(rest).unwrap_or_default())),
            _ => None,
        });
        Self {
            changed: changed.collect(),
            result,
            printed: String::from_utf8_lossy(printed).into_owned(),
        }
    }
}

/// How a question ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    /// The function ended the program, with this code if it wasn't a crash of the system.
    Stopped(Option<i32>),
    /// It took too long.
    Late,
}

pub struct Session {
    child: Child,
    input: Option<ChildStdin>,
    answers: Receiver<Answer>,
}

impl Session {
    /// `command` starts the program. It runs in `folder`, so that what a function writes
    /// isn't written into the project.
    pub fn start(mut command: Command, folder: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let mut child = command
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let output = child.stdout.take().expect("it was asked for");
        let (send, answers) = sync_channel(256);
        std::thread::spawn(move || read(output, &send));
        Ok(Self {
            input: child.stdin.take(),
            child,
            answers,
        })
    }

    /// Calls the function once for each of these. After anything but `Done`, the session is
    /// over, and the answers before that are there.
    pub fn ask(&mut self, calls: &[Vec<Given>], time: Duration) -> (Vec<Answer>, End) {
        let mut answers = Vec::with_capacity(calls.len());
        let start = Instant::now();
        for call in calls {
            let mut line = String::new();
            call.iter().for_each(|given| given.write(&mut line));
            line.push('\n');
            let written = self.input.as_mut().map(|input| {
                input.write_all(line.as_bytes())?;
                input.flush()
            });
            if !matches!(written, Some(Ok(()))) {
                return (answers, self.stopped());
            }
            match self
                .answers
                .recv_timeout(time.saturating_sub(start.elapsed()))
            {
                Ok(answer) => answers.push(answer),
                Err(RecvTimeoutError::Timeout) => {
                    let _ = self.child.kill();
                    return (answers, End::Late);
                }
                Err(RecvTimeoutError::Disconnected) => return (answers, self.stopped()),
            }
        }
        (answers, End::Done)
    }

    fn stopped(&mut self) -> End {
        // Its output has ended, and so has the program, or it is about to.
        self.input = None;
        for _ in 0..100 {
            if let Ok(Some(status)) = self.child.try_wait() {
                return End::Stopped(status.code());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        End::Stopped(None)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read(output: impl Read, send: &SyncSender<Answer>) {
    let mut bytes = BufReader::new(output).bytes().map_while(io::Result::ok);
    loop {
        let mut printed = Vec::new();
        loop {
            match bytes.next() {
                Some(SIGN) => break,
                Some(byte) if printed.len() < MOST_PRINTED => printed.push(byte),
                Some(_) => {}
                None => return,
            }
        }
        let words = bytes.by_ref().take_while(|byte| *byte != SIGN);
        let words: Vec<u8> = words.take(MOST_ANSWER).collect();
        // The end of the line, which on Windows has two letters.
        for byte in bytes.by_ref() {
            if byte == b'\n' {
                break;
            }
        }
        if send.send(Answer::read(&printed, &words)).is_err() {
            return;
        }
    }
}
