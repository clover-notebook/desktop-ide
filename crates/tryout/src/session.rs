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
    /// How a type of C++ prints itself.
    Printed(String),
    /// A name of an enum and its number.
    Name(String, i64),
    NullPointer,
    /// A `std::optional` without a value.
    Missing,
    /// What a pointer leads to.
    Pointer(Box<Result>),
    List(Vec<Result>),
    /// The fields with their names.
    Structure(Vec<(String, Result)>),
    /// Something that can't be shown.
    Other,
    /// It threw an exception, with these words if it has some.
    Threw(String),
}

/// Structures in structures end here, or a broken answer could go on forever.
const DEPTH: usize = 40;

impl Result {
    /// For a curve.
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Real(value) => Some(*value),
            Self::Whole(value) => Some(*value as f64),
            Self::Truth(value) => Some(f64::from(u8::from(*value))),
            Self::Letter(value) => Some(f64::from(*value)),
            Self::Name(_, value) => Some(*value as f64),
            Self::Pointer(value) => value.number(),
            _ => None,
        }
    }

    /// The parts of a structure, also of those inside of it, such as `center.x`. Anything
    /// else is one part without a name.
    pub fn parts(&self) -> Vec<(String, &Self)> {
        match self {
            Self::Pointer(inside) => inside.parts(),
            Self::Structure(fields) => {
                let each = fields.iter().flat_map(|(name, value)| {
                    let parts = value.parts().into_iter();
                    parts.map(move |(part, value)| match part.is_empty() {
                        true => (name.clone(), value),
                        false => (format!("{name}.{part}"), value),
                    })
                });
                each.collect()
            }
            _ => vec![(String::new(), self)],
        }
    }

    fn read<'a>(words: &mut impl Iterator<Item = &'a str>, depth: usize) -> Option<Self> {
        let word = words.next().filter(|_| depth < DEPTH)?;
        let rest = word.get(1..)?;
        Some(match word.as_bytes()[0] {
            b'v' => Self::Nothing,
            b'r' => Self::Real(rest.replace("-nan", "nan").parse().ok()?),
            b'i' => Self::Whole(rest.parse().ok()?),
            b'b' => Self::Truth(rest != "0"),
            b'c' => Self::Letter(rest.parse::<i32>().ok()? as u8),
            b't' => Self::Text(text(rest)),
            b'w' => Self::Printed(text(rest)),
            b'e' => {
                let (number, name) = rest.split_once(':')?;
                Self::Name(text(name), number.parse().ok()?)
            }
            b'0' => Self::NullPointer,
            b'n' => Self::Missing,
            b'p' => Self::Pointer(Self::read(words, depth + 1)?.into()),
            b'l' => {
                let mut values = Vec::new();
                while let Some(value) = Self::read(words, depth + 1) {
                    values.push(value);
                }
                Self::List(values)
            }
            b's' => {
                let mut fields = Vec::new();
                while let Some(name) = words.next().filter(|it| *it != "]") {
                    fields.push((name.to_owned(), Self::read(words, depth + 1)?));
                }
                Self::Structure(fields)
            }
            b'x' => Self::Threw(text(rest)),
            // The end of a list.
            b']' => return None,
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

/// What the function could change, before and after the call.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    /// Which parameter it is.
    pub index: usize,
    pub before: Result,
    pub after: Result,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub result: Result,
    /// Only what is different now.
    pub changed: Vec<Changed>,
    /// What the function printed itself.
    pub printed: String,
}

impl Answer {
    fn read(before: &[u8], printed: &[u8], after: &[u8]) -> Self {
        let before = String::from_utf8_lossy(before);
        let after = String::from_utf8_lossy(after);
        let mut words = after.split_ascii_whitespace();
        let result = Result::read(&mut words, 0).unwrap_or(Result::Other);
        let after = given(&mut words);
        let before = given(&mut before.split_ascii_whitespace());
        let changed = before.into_iter().zip(after);
        let changed = changed.filter(|(before, after)| before != after);
        Self {
            changed: changed
                .map(|((index, before), (_, after))| Changed {
                    index,
                    before,
                    after,
                })
                .collect(),
            result,
            printed: String::from_utf8_lossy(printed).into_owned(),
        }
    }
}

/// The number of each parameter with its value.
fn given<'a>(words: &mut impl Iterator<Item = &'a str>) -> Vec<(usize, Result)> {
    let mut all = Vec::new();
    while let Some(index) = words.next().and_then(|it| it.parse().ok()) {
        let Some(value) = Result::read(words, 0) else {
            break;
        };
        all.push((index, value));
    }
    all
}

/// How a question ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    /// The function ended the program with `exit`.
    Exited(i32),
    Crashed,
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
                return ended(status.code());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        End::Crashed
    }
}

fn ended(code: Option<i32>) -> End {
    match code {
        // On Windows, crashes have codes such as 0xC0000005, and `abort` has 3.
        Some(code) if cfg!(windows) && !matches!(code, 0..=2 | 4..=0xFFFF) => End::Crashed,
        // The safe box and Linux inside of Windows add 128 to the number of the signal.
        Some(129..=159) => End::Crashed,
        Some(code) => End::Exited(code),
        None => End::Crashed,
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
    // Everything up to the next sign, but only so much of it is kept.
    let mut part = |most: usize| {
        let mut kept = Vec::new();
        loop {
            match bytes.next()? {
                SIGN => return Some(kept),
                byte if kept.len() < most => kept.push(byte),
                _ => {}
            }
        }
    };
    // What is before the first sign is the end of the line before.
    while let Some(_) = part(0)
        && let Some(before) = part(MOST_ANSWER)
        && let Some(printed) = part(MOST_PRINTED)
        && let Some(after) = part(MOST_ANSWER)
    {
        if send.send(Answer::read(&before, &printed, &after)).is_err() {
            return;
        }
    }
}
