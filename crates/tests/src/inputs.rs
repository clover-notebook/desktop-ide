//! Tries a program with several inputs. They are files in a folder beside its source:
//! for `main.c`, `main.inputs/small.in` is what the program reads, `small.out` what it
//! has to print and `small.args` its arguments. Each of the three can be missing.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use clover_run::ending::Ending;
use clover_words::t;

use crate::find::Found;
use crate::read::Event;
use crate::run::{LAST_OUTPUT, Launch, Running, Told, prepared, signal};
use crate::{Failure, Framework, Kind, Report, State, Test};

const FOLDER: &str = "inputs";
const INPUT: &str = "in";
const OUTPUT: &str = "out";
const ARGUMENTS: &str = "args";

/// A program that waits for more than its input, or never ends.
const LONGEST: Duration = Duration::from_secs(10);

/// Nobody writes down more than this to compare it with.
const MOST_OUTPUT: usize = 4 * 1024 * 1024;

/// The start is enough to see what a program does.
const MOST_SHOWN: usize = 64 * 1024;

/// The endings of source files that can have such a folder.
const SOURCES: &[&str] = &["c", "cpp", "cc", "cxx", "c++", "C"];

/// Where the inputs of a program belong, by the source file with its `main`.
pub fn folder_of(source: &Path) -> PathBuf {
    source.with_extension(FOLDER)
}

/// The opposite.
pub fn source_of(folder: &Path) -> Option<PathBuf> {
    folder.extension().filter(|it| *it == FOLDER)?;
    let sources = SOURCES.iter().map(|ending| folder.with_extension(ending));
    sources.into_iter().find(|path| path.is_file())
}

/// The file with what a program has to print.
pub fn output_of(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.{OUTPUT}"))
}

pub fn input_of(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.{INPUT}"))
}

/// The file to show for an input: the first of the three that is there.
pub fn text_of(folder: &Path, name: &str) -> PathBuf {
    let files = [
        input_of(folder, name),
        output_of(folder, name),
        arguments_of(folder, name),
    ];
    let [input, ..] = files.clone();
    files.into_iter().find(|it| it.is_file()).unwrap_or(input)
}

pub fn arguments_of(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.{ARGUMENTS}"))
}

/// The inputs of these programs, each folder as if it was one file with tests.
pub fn find<'a>(sources: impl IntoIterator<Item = &'a PathBuf>) -> Vec<(PathBuf, Found)> {
    let mut found: Vec<(PathBuf, Found)> = Vec::new();
    for source in sources {
        let folder = folder_of(source);
        // `main.c` and `main.cpp` would share it, which nobody can want.
        if found.iter().any(|(path, _)| *path == folder) || source_of(&folder).is_none() {
            continue;
        }
        let Ok(files) = fs::read_dir(&folder) else {
            continue;
        };
        let paths = files.flatten().map(|file| file.path());
        let own = paths.filter(|path| {
            let ending = path.extension().and_then(|it| it.to_str());
            ending.is_some_and(|it| [INPUT, OUTPUT, ARGUMENTS].contains(&it))
        });
        let names = own.filter_map(|path| Some(path.file_stem()?.to_string_lossy().into_owned()));
        let mut names: Vec<_> = names.collect();
        names.sort_by(|one, other| in_order(one, other));
        names.dedup();
        if names.is_empty() {
            continue;
        }
        let tests = names.into_iter().map(|name| Test {
            suite: None,
            name,
            kind: Kind::Single,
            line: 1,
        });
        let framework = Framework::Inputs;
        let tests = tests.collect();
        found.push((folder, Found { framework, tests }));
    }
    found
}

/// "2" before "10", because people count their inputs.
fn in_order(one: &str, other: &str) -> std::cmp::Ordering {
    let number = |name: &str| name.parse::<u64>().ok();
    match (number(one), number(other)) {
        (Some(one), Some(other)) => one.cmp(&other),
        _ => one.cmp(other),
    }
}

/// One start of the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    pub folder: PathBuf,
    pub name: String,
    pub arguments: Vec<OsString>,
}

impl Case {
    /// `split` turns what someone wrote into arguments.
    pub fn read(
        folder: &Path,
        name: &str,
        split: impl Fn(&str) -> Result<Vec<String>, String>,
    ) -> Result<Self, String> {
        let written = fs::read_to_string(arguments_of(folder, name)).unwrap_or_default();
        Ok(Self {
            folder: folder.to_owned(),
            name: name.to_owned(),
            arguments: split(&written)?.into_iter().map(Into::into).collect(),
        })
    }
}

impl Running {
    /// Starts the program once for each case, one after the other.
    pub fn start_cases(
        launch: Launch,
        cases: Vec<Case>,
        tell: impl Fn(Told) + Send + 'static,
    ) -> Self {
        let running = Self::new();
        let stop = running.stop.clone();
        thread::spawn(move || {
            for case in cases {
                tell(Told::Test(Event::Started(case.name.clone())));
                let started = Instant::now();
                let mut report = try_case(&launch, &case, &stop);
                if stop.load(Ordering::Acquire) {
                    return;
                }
                report.time = Some(started.elapsed());
                tell(Told::Test(Event::Ended(report)));
            }
            tell(Told::Ended(Ending::default(), String::new()));
        });
        running
    }
}

/// How a program ended, unless it was stopped.
enum End {
    Alone(ExitStatus),
    TooLate,
    TooMuch,
}

fn try_case(launch: &Launch, case: &Case, stop: &Arc<AtomicBool>) -> Report {
    let mut report = Report {
        name: case.name.clone(),
        state: State::Failed,
        time: None,
        failures: Vec::new(),
        output: String::new(),
        printed: None,
    };
    let fail = |report: &mut Report, message: String| {
        report.failures.push(Failure {
            message,
            ..Failure::default()
        });
    };
    let (end, printed, complaints) = match run(launch, case, stop) {
        Ok(done) => done,
        Err(error) => {
            let words = t!("The program with these tests can't start: {error}", error);
            fail(&mut report, words);
            return report;
        }
    };
    let printed = String::from_utf8_lossy(&printed).replace("\r\n", "\n");
    let complaints = String::from_utf8_lossy(&complaints).replace("\r\n", "\n");
    let wanted = fs::read(output_of(&case.folder, &case.name)).ok();
    let wanted = wanted.map(|text| String::from_utf8_lossy(&text).replace("\r\n", "\n"));
    match end {
        End::TooLate => {
            let seconds = LONGEST.as_secs();
            let words = t!("It didn't end within {seconds} seconds.", seconds);
            fail(&mut report, words);
        }
        End::TooMuch => fail(&mut report, t("It wrote without end.").to_owned()),
        End::Alone(status) => {
            let ending = Ending::of(status.code(), signal(&launch.program, status));
            // A program can end with another number on purpose, for a wrong input. Without
            // the right output, nobody said so.
            if ending.reason().is_some() || ending.signal.is_some() {
                let reason = ending.reason().unwrap_or_default();
                fail(&mut report, format!("{}. {reason}", ending.title()));
            } else if wanted.is_none() && !ending.is_success() {
                fail(&mut report, ending.title());
            }
        }
    }
    let is_whole = matches!(end, End::Alone(_)) && report.failures.is_empty();
    if let Some(wanted) = &wanted
        && let Some((line, message)) = difference(wanted, &printed)
    {
        let file = output_of(&case.folder, &case.name);
        report.failures.push(Failure {
            file: file.to_string_lossy().into_owned(),
            line,
            message,
        });
    }
    if report.failures.is_empty() {
        report.state = match wanted {
            Some(_) => State::Passed,
            None => State::Skipped,
        };
    }
    // Nobody wants what a crash left as the right output.
    let is_new = wanted.is_none() || report.state == State::Failed;
    report.printed = (is_whole && is_new).then(|| printed.clone());
    if report.state == State::Skipped {
        fail(&mut report, t("Is this output right?").to_owned());
    }
    report.output = printed;
    if !complaints.is_empty() {
        if !report.output.is_empty() && !report.output.ends_with('\n') {
            report.output.push('\n');
        }
        report.output.push_str(&complaints);
    }
    if let Some((end, _)) = report.output.char_indices().nth(MOST_SHOWN) {
        report.output.truncate(end);
        report.output.push('…');
    }
    report
}

fn run(
    launch: &Launch,
    case: &Case,
    stop: &Arc<AtomicBool>,
) -> io::Result<(End, Vec<u8>, Vec<u8>)> {
    let mut command = prepared(launch);
    command
        .args(&case.arguments)
        .stdin(match File::open(input_of(&case.folder, &case.name)) {
            Ok(file) => Stdio::from(file),
            Err(_) => Stdio::null(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let is_full = Arc::new(AtomicBool::new(false));
    let output = collect(child.stdout.take(), &is_full);
    let complaints = collect(child.stderr.take(), &is_full);
    let started = Instant::now();
    let end = loop {
        let status = child.try_wait()?;
        // Nobody reads anymore then, which can end the program too.
        if is_full.load(Ordering::Acquire) {
            end(&mut child);
            break End::TooMuch;
        }
        if let Some(status) = status {
            break End::Alone(status);
        }
        if started.elapsed() > LONGEST || stop.load(Ordering::Acquire) {
            end(&mut child);
            break End::TooLate;
        }
        // Most programs need a few milliseconds.
        let pause = started.elapsed().as_millis().clamp(1, 20) as u64;
        thread::sleep(Duration::from_millis(pause));
    };
    // Other programs that it started can keep its output open.
    let wait = |parts: mpsc::Receiver<Vec<u8>>| {
        let mut all = Vec::new();
        while let Ok(part) = parts.recv_timeout(LAST_OUTPUT) {
            all.extend(part);
        }
        all
    };
    Ok((end, wait(output), wait(complaints)))
}

fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Reads in the background, so that a program never waits for us.
fn collect(
    pipe: Option<impl Read + Send + 'static>,
    is_full: &Arc<AtomicBool>,
) -> mpsc::Receiver<Vec<u8>> {
    let (sender, parts) = mpsc::channel();
    let is_full = is_full.clone();
    thread::spawn(move || {
        let Some(mut pipe) = pipe else { return };
        let mut part = [0; 16 * 1024];
        let mut length = 0;
        while let Ok(more @ 1..) = pipe.read(&mut part) {
            length += more;
            if length > MOST_OUTPUT {
                is_full.store(true, Ordering::Release);
                return;
            }
            if sender.send(part[..more].to_vec()).is_err() {
                return;
            }
        }
    });
    parts
}

/// The first line that is different, and what to say about it. Spaces at the end of a
/// line and empty lines at the end of the text don't count, because nobody sees them.
pub fn difference(wanted: &str, printed: &str) -> Option<(u32, String)> {
    let mut wanted = wanted.trim_end().lines().map(str::trim_end);
    let mut printed = printed.trim_end().lines().map(str::trim_end);
    let mut line = 0;
    loop {
        line += 1;
        let words = match (wanted.next(), printed.next()) {
            (None, None) => return None,
            (Some(one), Some(other)) if one == other => continue,
            (Some(one), Some(other)) => t!(
                "Expected: {wanted}\nPrinted: {printed}",
                wanted = one,
                printed = other
            ),
            (Some(one), None) => t!("Expected: {wanted}\nIt printed nothing more.", wanted = one),
            (None, Some(other)) => t!(
                "Expected nothing more.\nPrinted: {printed}",
                printed = other
            ),
        };
        return Some((line, words));
    }
}

/// Why these words can't be the name of an input.
pub fn problem_with(name: &str, folder: &Path) -> Option<String> {
    let is_free = |name: &str| {
        let files = [
            input_of(folder, name),
            output_of(folder, name),
            arguments_of(folder, name),
        ];
        files.iter().all(|path| !path.exists())
    };
    if name.is_empty() {
        return Some(t("Give it a name first.").to_owned());
    }
    let is_bad = |letter: char| letter.is_control() || r#"/\:*?"<>|"#.contains(letter);
    if name.contains(is_bad) || name.starts_with('.') || name.ends_with('.') {
        return Some(t("A file can't have this name.").to_owned());
    }
    (!is_free(name)).then(|| t!("There is already an input “{name}”.", name))
}

/// A name that is still free: the next number.
pub fn next_name(folder: &Path) -> String {
    let mut numbers = (1..).map(|number: u32| number.to_string());
    let free = numbers.find(|name| problem_with(name, folder).is_none());
    free.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_what_people_see() {
        assert_eq!(difference("a\nb\n", "a  \nb\n\n"), None);
        assert_eq!(difference("", "\n"), None);
        let (line, words) = difference("a\nb", "a\nc\nd").unwrap();
        assert_eq!((line, words.as_str()), (2, "Expected: b\nPrinted: c"));
        assert_eq!(difference("a\nb", "a").unwrap().0, 2);
        assert_eq!(difference("a", "a\n\nb").unwrap().0, 2);
        // Spaces at the start are seen.
        assert!(difference(" a", "a").is_some());
    }

    #[test]
    fn finds_inputs_beside_their_program() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::write(root.join("söt it.cpp"), "").unwrap();
        let folder = root.join("söt it.inputs");
        fs::create_dir(&folder).unwrap();
        for name in ["10.in", "2.in", "2.out", "2.args", "notes.txt"] {
            fs::write(folder.join(name), "").unwrap();
        }
        let found = find(&[root.join("söt it.cpp"), root.join("other.c")]);
        assert_eq!(found.len(), 1);
        let (path, found) = &found[0];
        assert_eq!(*path, folder_of(&root.join("söt it.cpp")));
        assert_eq!(source_of(path), Some(root.join("söt it.cpp")));
        let names: Vec<_> = found.tests.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["2", "10"]);
    }

    #[test]
    fn proposes_names_that_are_free() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("1.in"), "").unwrap();
        fs::write(folder.path().join("2.out"), "").unwrap();
        assert_eq!(next_name(folder.path()), "3");
        assert!(problem_with("2", folder.path()).is_some());
        assert!(problem_with("a/b", folder.path()).is_some());
        assert!(problem_with(" empty list", folder.path()).is_none());
        assert_eq!(next_name(&folder.path().join("missing")), "1");
    }
}
