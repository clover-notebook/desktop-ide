//! What a program with checks says about a mistake, in plain words and at the lines
//! where it happened.
//!
//! The checks of Clang and GCC write a report for each mistake. It goes into a file,
//! because lines in a terminal are mixed with what the program writes itself. Only GCC
//! still writes mistakes with arithmetic to the terminal, so these are read there.

use clover_words::{plural, t};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::compiler::Compiler;
use crate::diagnostics::{Diagnostic, Severity, unique};
use crate::process;
use crate::wsl::Wsl;

/// A program can make the same mistake in many places. Nobody reads more.
const MOST: usize = 100;
/// How many callers of a line are named.
const CALLERS: usize = 2;
/// Reports of a program that goes on after a mistake can fill the disk.
const LONGEST: u64 = 8 << 20;

/// Collects the reports of one run of a program.
#[derive(Clone, Debug)]
pub struct Reporter {
    folder: PathBuf,
    /// Where the program runs, if that isn't Windows itself.
    wsl: Option<Wsl>,
}

/// What a program did wrong.
#[derive(Clone, Debug, Default)]
pub struct Reports {
    pub problems: Vec<Diagnostic>,
    /// As the checks wrote it, for people who know them.
    pub text: String,
}

/// On a Mac, a program only names the files that know its lines, and the tool that the
/// checks ask for them doesn't find its way through what our linker writes. So this puts
/// the lines beside the program. Without them a report still says what is wrong, so
/// nothing is lost if it fails.
pub fn gather_lines(compiler: &Compiler, program: &Path, stop: &AtomicBool) {
    let gatherer = compiler.c.with_file_name("dsymutil");
    if cfg!(target_os = "macos") && gatherer.is_file() {
        let mut command = process::command(&gatherer);
        command.arg(program);
        let _ = process::run(command, stop);
    }
}

impl Reporter {
    /// `output` is where the program was built.
    pub fn new(compiler: &Compiler, output: &Path) -> Self {
        Self {
            wsl: compiler.linux(),
            folder: output.join("reports"),
        }
    }

    /// Forgets the run before. Adds what the program needs to the options that someone
    /// may have given the checks already.
    pub fn start(
        &self,
        known: impl Fn(&str) -> Option<String>,
    ) -> io::Result<Vec<(String, String)>> {
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => fs::create_dir_all(&self.folder)?,
        }
        let place = self.folder.join("report");
        // A colon separates options, but not between quotes.
        let place = place.to_string_lossy();
        let quote = if place.contains('"') { '\'' } else { '"' };
        let ours = format!("log_path={quote}{place}{quote}:print_stacktrace=1");
        let names = [
            "ASAN_OPTIONS",
            "UBSAN_OPTIONS",
            "LSAN_OPTIONS",
            "TSAN_OPTIONS",
        ];
        let options = names.map(|name| {
            let before = known(name).filter(|options| !options.is_empty());
            let value = match before {
                // What someone chose comes last, because the last one counts.
                Some(before) => format!("{ours}:{before}"),
                None => ours.clone(),
            };
            (name.to_owned(), value)
        });
        Ok(options.into())
    }

    /// `said` is everything that the program wrote. `own` finds a file that a report
    /// names among those of the project.
    pub fn read(&self, said: &str, own: &dyn Fn(&Path) -> Option<PathBuf>) -> io::Result<Reports> {
        let mut files = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            files.push((entry.metadata()?.modified()?, entry.path()));
        }
        files.sort();
        let mut reports = Reports::default();
        for (_, path) in files {
            use io::Read;
            let mut bytes = Vec::new();
            fs::File::open(path)?
                .take(LONGEST)
                .read_to_end(&mut bytes)?;
            let mut text = String::from_utf8_lossy(&bytes);
            if let Some(wsl) = &self.wsl {
                text = wsl.outside(&text).into();
            }
            reports.problems.extend(read(&text, own));
            reports.text.push_str(&readable(&text));
        }
        if reports.text.is_empty() {
            reports.problems = read(said, own);
            let mut lines = said.lines();
            if let Some(start) = lines.position(is_head) {
                let lines: Vec<_> = said.lines().skip(start).collect();
                reports.text = readable(&lines.join("\n"));
            }
        }
        reports.problems = unique(reports.problems);
        reports.problems.truncate(MOST);
        Ok(reports)
    }
}

/// Without the pictures of the memory, which take most of a report.
fn readable(text: &str) -> String {
    let mut kept = String::new();
    let mut is_picture = false;
    for line in text.lines() {
        if line.starts_with("Shadow byte") {
            is_picture = true;
        } else if !line.starts_with([' ', '=']) || line.starts_with("==") {
            is_picture = false;
        }
        let is_line = !line.is_empty() && line.trim_matches('=').is_empty();
        if !is_picture && !is_line {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Frame {
    function: String,
    file: PathBuf,
    line: u32,
    column: u32,
}

/// The functions that were active, with the line above them that says when.
#[derive(Debug)]
struct Stack {
    title: String,
    frames: Vec<Frame>,
}

/// What a report says about one mistake.
#[derive(Debug)]
struct Block {
    head: String,
    lines: Vec<String>,
    stacks: Vec<Stack>,
}

pub fn read(text: &str, own: &dyn Fn(&Path) -> Option<PathBuf>) -> Vec<Diagnostic> {
    let blocks = blocks(text);
    blocks.iter().flat_map(|block| block.explain(own)).collect()
}

/// How a report begins.
fn is_head(line: &str) -> bool {
    const HEADS: [&str; 4] = [
        "ERROR: AddressSanitizer: ",
        "ERROR: LeakSanitizer: ",
        "WARNING: ThreadSanitizer: ",
        ": runtime error: ",
    ];
    HEADS.iter().any(|head| line.contains(head))
}

fn blocks(text: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    for line in text.lines() {
        if is_head(line) {
            blocks.push(Block {
                head: line.to_owned(),
                lines: Vec::new(),
                stacks: Vec::new(),
            });
            continue;
        }
        let Some(block) = blocks.last_mut() else {
            continue;
        };
        let line = line.trim();
        if line.is_empty() || line.starts_with("SUMMARY: ") {
            continue;
        }
        let Some(frame) = line.strip_prefix('#') else {
            block.lines.push(line.to_owned());
            continue;
        };
        let (number, rest) = frame.split_once(' ').unwrap_or((frame, ""));
        if number == "0" {
            block.stacks.push(Stack {
                title: block.lines.last().unwrap_or(&block.head).clone(),
                frames: Vec::new(),
            });
        }
        if let (Some(stack), Some(frame)) = (block.stacks.last_mut(), read_frame(rest)) {
            stack.frames.push(frame);
        }
    }
    blocks
}

/// Such as `0x55ae in main /a b/main.c:13:24`, or without the address and with the
/// name of the program behind it.
fn read_frame(words: &str) -> Option<Frame> {
    let mut words = words.trim();
    if words.starts_with("0x") {
        words = words.split_once(" in ")?.1;
    }
    while let Some((rest, _)) = words.rsplit_once(" (").filter(|(_, end)| {
        end.ends_with(')') && (end.contains("+0x") || end.starts_with("BuildId"))
    }) {
        words = rest;
    }
    let (rest, last) = split_number(words)?;
    let (place, line, column) = match split_number(rest) {
        Some((rest, line)) => (rest, line, last),
        None => (rest, last, 1),
    };
    // A name in C++ can have spaces, and so can a path. A path starts at the first
    // root, or is only the name of a file, as Apple's tools give it.
    let mut starts = place.match_indices(' ').map(|(at, _)| at);
    let is_root = |at: &usize| {
        let path = &place.as_bytes()[at + 1..];
        path.starts_with(b"/")
            || (path.len() > 2
                && path[0].is_ascii_alphabetic()
                && path[1] == b':'
                && matches!(path[2], b'/' | b'\\'))
    };
    let at = starts.clone().find(is_root).or(starts.next_back())?;
    Some(Frame {
        function: place[..at].to_owned(),
        file: PathBuf::from(&place[at + 1..]),
        line,
        column,
    })
}

fn split_number(words: &str) -> Option<(&str, u32)> {
    let (rest, number) = words.rsplit_once(':')?;
    Some((rest, number.parse().ok()?))
}

/// The number before a word: `16` in "of 16-byte region".
fn number_before(line: &str, word: &str) -> Option<u64> {
    let before = &line[..line.find(word)?];
    let start = before.rfind(|letter: char| !letter.is_ascii_digit());
    before[start.map_or(0, |at| at + 1)..].parse().ok()
}

fn bytes(count: u64) -> String {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    plural(count, "{count} byte", "{count} bytes", &[])
}

type Own<'a> = &'a dyn Fn(&Path) -> Option<PathBuf>;

impl Stack {
    /// The lines of the project, the innermost first.
    fn places(&self, own: Own) -> Vec<Frame> {
        let mut places: Vec<Frame> = Vec::new();
        for frame in &self.frames {
            if let Some(file) = own(&frame.file) {
                let place = Frame {
                    file,
                    ..frame.clone()
                };
                if places.last() != Some(&place) {
                    places.push(place);
                }
            }
        }
        places
    }

    fn note(&self, words: &str, own: Own) -> Option<Diagnostic> {
        let place = self.places(own).into_iter().next()?;
        Some(note(place, words.to_owned()))
    }
}

fn note(place: Frame, message: String) -> Diagnostic {
    Diagnostic {
        severity: Severity::Note,
        file: place.file,
        line: place.line,
        column: place.column,
        end: None,
        message,
        option: None,
        notes: Vec::new(),
    }
}

impl Block {
    fn explain(&self, own: Own) -> Vec<Diagnostic> {
        if self.head.contains(": runtime error: ") {
            return self.undefined(own).into_iter().collect();
        }
        if self.head.contains("ERROR: LeakSanitizer: ") {
            return self.leaks(own);
        }
        let (_, kind) = self.head.split_once("Sanitizer: ").unwrap_or_default();
        let mut problem = match self.head.contains("ThreadSanitizer") {
            true => self.about_threads(kind, own),
            false => self.about_memory(kind, own),
        };
        problem.notes.dedup();
        vec![problem]
    }

    /// A problem at the first line of the project, with those that called it.
    fn at(
        &self,
        stack: Option<&Stack>,
        severity: Severity,
        message: String,
        own: Own,
    ) -> Diagnostic {
        let mut places = stack
            .map(|stack| stack.places(own))
            .unwrap_or_default()
            .into_iter();
        let Some(first) = places.next() else {
            return Diagnostic {
                severity,
                ..Diagnostic::about_program(message)
            };
        };
        let mut problem = Diagnostic {
            severity,
            ..note(first, message)
        };
        let callers = places.take(CALLERS);
        let callers = callers.map(|place| note(place, t("It was called from here.").to_owned()));
        problem.notes.extend(callers);
        problem
    }

    /// The first line has these words.
    fn line_with(&self, words: &str) -> Option<&str> {
        let mut lines = self.lines.iter();
        lines.find(|line| line.contains(words)).map(String::as_str)
    }

    fn stack_with(&self, words: &str) -> Option<&Stack> {
        self.stacks.iter().find(|stack| stack.title.contains(words))
    }

    fn undefined(&self, own: Own) -> Option<Diagnostic> {
        let (place, words) = self.head.split_once(": runtime error: ")?;
        let mut letters = words.chars();
        let message = letters.next().map(|first| first.to_uppercase().to_string());
        let message = message.unwrap_or_default() + letters.as_str() + ".";
        let severity = Severity::Error;
        let mut problem = self.at(self.stacks.first(), severity, message.clone(), own);
        // The first line has the exact place, which can be in a header of the system.
        if let Some(frame) = read_frame(&format!("? {place}"))
            && let Some(file) = own(&frame.file)
        {
            problem = Diagnostic {
                severity,
                notes: match problem.line {
                    0 => Vec::new(),
                    _ => problem.notes,
                },
                ..note(Frame { file, ..frame }, message)
            };
        }
        Some(problem)
    }

    fn leaks(&self, own: Own) -> Vec<Diagnostic> {
        let is_direct = |stack: &&Stack| stack.title.starts_with("Direct leak");
        // The others are only reached through these.
        let direct: Vec<_> = self.stacks.iter().filter(is_direct).collect();
        let stacks = match direct.is_empty() {
            true => self.stacks.iter().collect(),
            false => direct,
        };
        let problems = stacks.into_iter().map(|stack| {
            let size = number_before(&stack.title, " byte(s)").unwrap_or_default();
            let count = number_before(&stack.title, " object(s)").unwrap_or(1);
            let size = bytes(size);
            let words = match count {
                1 => t!(
                    "Memory that is requested here is never freed: {size}.",
                    size
                ),
                count => t!(
                    "Memory that is requested here is never freed: {size} in {count} blocks.",
                    size,
                    count
                ),
            };
            self.at(Some(stack), Severity::Warning, words, own)
        });
        problems.collect()
    }

    fn about_memory(&self, kind: &str, own: Own) -> Diagnostic {
        let name = kind.split([' ', ':']).next().unwrap_or_default();
        let writes = self.line_with("WRITE of size").is_some();
        let access = |place: String| match writes {
            true => t!("This writes memory {place}.", place),
            false => t!("This reads memory {place}.", place),
        };
        let mut notes = Vec::new();
        let mut add = |found: Option<Diagnostic>| notes.extend(found);
        let message = match name {
            "heap-buffer-overflow" => {
                add(self.requested(own));
                access(self.where_in_block())
            }
            "stack-buffer-overflow"
            | "dynamic-stack-buffer-overflow"
            | "stack-buffer-underflow" => {
                add(self.local(own));
                let place = match self.line_with("underflows this variable").is_some()
                    || name.ends_with("underflow")
                {
                    true => t("before the start of a local variable"),
                    false => t("after the end of a local variable"),
                };
                access(place.to_owned())
            }
            "global-buffer-overflow" => {
                let (words, place) = self.global(own);
                add(place);
                access(words)
            }
            "container-overflow" => {
                add(self.requested(own));
                match writes {
                    true => t(
                        "This writes an element that the container doesn't have, such as one after the end of a vector.",
                    ),
                    false => t(
                        "This reads an element that the container doesn't have, such as one after the end of a vector.",
                    ),
                }
                .to_owned()
            }
            "heap-use-after-free" => {
                add(self.freed(own));
                add(self.requested(own));
                access(t("that was freed before").to_owned())
            }
            "stack-use-after-return" | "stack-use-after-scope" => {
                add(self.local(own));
                t("This uses a local variable that is gone, because its function or block has ended.")
                    .to_owned()
            }
            "attempting" if kind.contains("double-free") => {
                add(self.freed(own));
                add(self.requested(own));
                t("This frees memory that was freed before.").to_owned()
            }
            "attempting" => {
                add(self.requested(own).or_else(|| self.local(own)));
                t("This frees something that isn't the start of requested memory.").to_owned()
            }
            "alloc-dealloc-mismatch" => {
                add(self.requested(own));
                let pair = kind
                    .split_once('(')
                    .and_then(|(_, rest)| rest.split_once(')'));
                let pair = pair.and_then(|(pair, _)| pair.split_once(" vs "));
                let (from, with) = pair.unwrap_or((t("another function"), t("this one")));
                let plain = |name: &str| name.replace("operator ", "").replace(" []", "[]");
                t!(
                    "Memory from {from} is freed with {other}, which doesn't belong to it.",
                    from = plain(from),
                    other = plain(with)
                )
            }
            "stack-overflow" => {
                let words =
                    t("The stack is full, usually because a function calls itself without end.");
                let mut problem =
                    self.at(self.stacks.first(), Severity::Error, words.to_owned(), own);
                // They are all the same.
                problem.notes.clear();
                return problem;
            }
            "SEGV" if self.line_with("zero page").is_some() => {
                t("This uses a null pointer.").to_owned()
            }
            "SEGV" | "BUS" | "access-violation" => {
                t("This uses memory that doesn't belong to the program, through a wrong pointer.")
                    .to_owned()
            }
            "FPE" | "int-divide-by-zero" => t("This divides a whole number by zero.").to_owned(),
            "negative-size-param" => t("The size is negative here.").to_owned(),
            "allocation-size-too-big" | "calloc-overflow" | "requested" => {
                t("This requests more memory than there can be.").to_owned()
            }
            "out-of-memory" => t("There is not enough memory for this.").to_owned(),
            _ if name.ends_with("-param-overlap") => {
                let function = name.trim_end_matches("-param-overlap");
                t!("The two places given to {function} overlap.", function)
            }
            _ => t!("The checks found a mistake here: {kind}.", kind),
        };
        let mut problem = self.at(self.stacks.first(), Severity::Error, message, own);
        problem.notes.extend(notes);
        problem
    }

    /// Such as "0x5020 is located 4 bytes after 16-byte region [0x5010,0x5020)".
    fn where_in_block(&self) -> String {
        let line = self.line_with("-byte region").unwrap_or_default();
        let size = number_before(line, "-byte region");
        let block = match size {
            Some(size) => t!("a block of {bytes}", bytes = bytes(size)),
            None => t("a block").to_owned(),
        };
        let far = number_before(line, " bytes ").filter(|&far| far > 0);
        let far = far.map_or(String::new(), |far| format!("{} ", bytes(far)));
        // Older versions say "to the left of" and "to the right of".
        match (
            line.contains(" before ") || line.contains(" left of "),
            line.contains(" inside "),
        ) {
            (true, _) => t!("{far}before the start of {block}", far, block),
            (_, true) => t!("that reaches over the end of {block}", block),
            _ => t!("{far}after the end of {block}", far, block),
        }
    }

    fn requested(&self, own: Own) -> Option<Diagnostic> {
        let stack = self.stack_with("allocated by thread")?;
        stack.note(t("The memory was requested here."), own)
    }

    fn freed(&self, own: Own) -> Option<Diagnostic> {
        self.stack_with("freed by thread")?
            .note(t("It was freed here."), own)
    }

    /// Such as "[32, 44) 'a' (line 17) <== Memory access at offset 44 overflows this
    /// variable". Clang can add a number to the name, so it isn't shown.
    fn local(&self, own: Own) -> Option<Diagnostic> {
        let line = self.line_with("<== Memory access")?;
        let (_, rest) = line.split_once("(line ")?;
        let number = rest.split_once(')')?.0.parse().ok()?;
        let mut place = self
            .stack_with("in stack of thread")?
            .places(own)
            .into_iter()
            .next()?;
        (place.line, place.column) = (number, 1);
        Some(note(place, t("This is the variable.").to_owned()))
    }

    /// Such as "0x5b0 is located 4 bytes after global variable 'table' defined in
    /// '/a/main.c:8:5' (0x5a0) of size 16".
    fn global(&self, own: Own) -> (String, Option<Diagnostic>) {
        let line = self.line_with("global variable '").unwrap_or_default();
        let mut quoted = line.split('\'').skip(1).step_by(2);
        let name = quoted.next().unwrap_or(t("a global variable"));
        let place = quoted
            .next()
            .and_then(|place| read_frame(&format!("? {place}")));
        let place = place.and_then(|frame| {
            let file = own(&frame.file)?;
            Some(note(Frame { file, ..frame }, t!("This is {name}.", name)))
        });
        let words = match line.contains(" before ") || line.contains(" left of ") {
            true => t!("before the start of {name}", name),
            false => t!("after the end of {name}", name),
        };
        (words, place)
    }

    fn about_threads(&self, kind: &str, own: Own) -> Diagnostic {
        let kind = kind.split(" (pid=").next().unwrap_or(kind);
        let mut notes = Vec::new();
        let is_race = kind.starts_with("data race");
        let message = if is_race {
            let line = self.line_with("Location is global '").unwrap_or_default();
            let what = match line.split('\'').nth(1) {
                Some(name) => t!("Two threads use {name} at the same time", name),
                None => t("Two threads use the same memory at the same time").to_owned(),
            };
            t!(
                "{what}, and at least one of them writes to it. A lock or an atomic variable makes that safe.",
                what
            )
        } else {
            let words = match kind {
                kind if kind.starts_with("lock-order-inversion") => t(
                    "Threads take these locks in different orders, so they can wait for each other forever.",
                ),
                kind if kind.starts_with("thread leak") => {
                    t("Nothing waits for this thread to end. It needs a join or a detach.")
                }
                "double lock of a mutex" => t("This takes a lock that the thread already has."),
                "unlock of an unlocked mutex (or by a wrong thread)" => {
                    t("This gives back a lock that the thread doesn't have.")
                }
                "destroy of a locked mutex" => t("This removes a lock that is still taken."),
                "heap-use-after-free" => {
                    t("This uses memory that was freed before, maybe by another thread.")
                }
                _ => "",
            };
            match words {
                "" => t!(
                    "The checks found a mistake between threads here: {kind}.",
                    kind
                ),
                words => words.to_owned(),
            }
        };
        for stack in self.stacks.iter().skip(1) {
            let title = stack.title.as_str();
            let words = if title.starts_with("Previous ") && kind == "heap-use-after-free" {
                t("It was freed here.")
            } else if title.starts_with("Previous ") {
                let is_write = title.to_lowercase().contains("write");
                match is_write {
                    true => t("The other thread writes to it here."),
                    false => t("The other thread reads it here."),
                }
            } else if title.contains("acquired here") {
                t("Another thread takes them the other way around here.")
            } else if title.contains("heap block") {
                t("The memory was requested here.")
            } else if title.starts_with("Thread ") && title.contains(" created ") {
                t("A thread starts here.")
            } else {
                continue;
            };
            notes.extend(stack.note(words, own));
        }
        let mut problem = self.at(self.stacks.first(), Severity::Warning, message, own);
        // Who called it matters less than the other thread.
        problem.notes = notes;
        problem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::Family;

    fn own(path: &Path) -> Option<PathBuf> {
        let name = path.file_name()?.to_str()?;
        ["main.c", "my list.cpp"]
            .contains(&name)
            .then(|| Path::new("/p").join(name))
    }

    fn told(text: &str) -> Vec<String> {
        let line = |it: &Diagnostic| match it.line {
            0 => it.message.clone(),
            line => format!("{line}: {}", it.message),
        };
        let all = read(text, &own);
        all.iter()
            .flat_map(|problem| {
                std::iter::once(line(problem)).chain(problem.notes.iter().map(line))
            })
            .collect()
    }

    #[test]
    fn reads_frames_of_all_systems() {
        let read = |words: &str| {
            let frame = read_frame(words).unwrap();
            let file = frame.file.to_str().unwrap().to_owned();
            (frame.function, file, frame.line, frame.column)
        };
        let is = |function: &str, file: &str, line, column| {
            (function.to_owned(), file.to_owned(), line, column)
        };
        assert_eq!(
            read("0x55 in main /a b/main.c:13:24"),
            is("main", "/a b/main.c", 13, 24)
        );
        assert_eq!(
            read("work(int, char const*) /p/t.cpp:4:53 (t+0xe0b1c) (BuildId: b42a)"),
            is("work(int, char const*)", "/p/t.cpp", 4, 53)
        );
        assert_eq!(
            read("0x7ff in main C:\\Mes été\\main.c:7"),
            is("main", "C:\\Mes été\\main.c", 7, 1)
        );
        assert_eq!(
            read("0x10 in main main.c:4 (a.out:arm64+0x100000f3c)"),
            is("main", "main.c", 4, 1)
        );
        assert_eq!(
            read_frame("0x55 in malloc (/tmp/a+0xc7193) (BuildId: a966)"),
            None
        );
        assert_eq!(read_frame("<null> <null> (libstdc++.so.6+0xecdb3)"), None);
    }

    #[test]
    fn explains_memory_after_the_end() {
        let text = "\
==9==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x5020 at pc 0x58 bp 0x7f sp 0x7e
WRITE of size 4 at 0x5020 thread T0
    #0 0x56 in fill /p/main.c:13:24
    #1 0x56 in main /p/main.c:20:3
    #2 0x7f in __libc_start_call_main csu/../sysdeps/nptl/libc_start_call_main.h:58:16

0x5020 is located 0 bytes after 16-byte region [0x5010,0x5020)
allocated by thread T0 here:
    #0 0x56 in malloc (/tmp/san/a-clang+0xc7193) (BuildId: a966)
    #1 0x56 in make /p/main.c:6:14

SUMMARY: AddressSanitizer: heap-buffer-overflow /p/main.c:13:24 in fill
Shadow bytes around the buggy address:
  0x501ffffffd80: 00 00 00 00
=>0x502000000000: fa fa 00 00[fa]fa
Shadow byte legend (one shadow byte represents 8 application bytes):
  Addressable:           00
==9==ABORTING
";
        assert_eq!(
            told(text),
            [
                "13: This writes memory after the end of a block of 16 bytes.",
                "20: It was called from here.",
                "6: The memory was requested here.",
            ]
        );
        let text = readable(text);
        assert!(!text.contains("fa fa") && !text.contains("Addressable"));
        assert!(text.contains("SUMMARY") && text.contains("ABORTING"));
    }

    #[test]
    fn explains_variables() {
        let text = "\
==9==ERROR: AddressSanitizer: stack-buffer-overflow on address 0x7f80 at pc 0x55 bp 0x7f sp 0x7e
WRITE of size 10 at 0x7f80 thread T0
    #0 0x55 in strcpy (/tmp/san/a+0xaed73) (BuildId: a966)
    #1 0x55 in main /p/main.c:20:30

Address 0x7f80 is located in stack of thread T0 at offset 68 in frame
    #0 0x55 in main /p/main.c:10

  This frame has 2 object(s):
    [32, 44) 'a' (line 17)
    [64, 68) 's' (line 19) <== Memory access at offset 68 overflows this variable
";
        assert_eq!(
            told(text),
            [
                "20: This writes memory after the end of a local variable.",
                "19: This is the variable.",
            ]
        );
        let text = "\
==9==ERROR: AddressSanitizer: global-buffer-overflow on address 0x55 at pc 0x55 bp 0x7f sp 0x7e
READ of size 4 at 0x55 thread T0
    #0 0x55 in main /p/main.c:14:22

0x55 is located 4 bytes before global variable 'table' defined in '/p/main.c:7:5' (0x5a0) of size 16
";
        assert_eq!(
            told(text),
            [
                "14: This reads memory before the start of table.",
                "7: This is table.",
            ]
        );
    }

    #[test]
    fn explains_freed_memory() {
        let after = "
freed by thread T0 here:
    #0 0x55 in free (/tmp/a+0xc)
    #1 0x55 in drop /p/main.c:9:28

previously allocated by thread T0 here:
    #0 0x55 in malloc (/tmp/a+0xc)
    #1 0x55 in make /p/main.c:6:14
";
        let used = "==9==ERROR: AddressSanitizer: heap-use-after-free on address 0x50 at pc 0x56
READ of size 4 at 0x50 thread T0
    #0 0x56 in main /p/main.c:14:43
";
        let freed = "==9==ERROR: AddressSanitizer: attempting double-free on 0x50 in thread T0:
    #0 0x55 in free (/tmp/a+0xc)
    #1 0x56 in main /p/main.c:14:43
";
        let notes = ["9: It was freed here.", "6: The memory was requested here."];
        assert_eq!(
            told(&format!("{used}{after}"))[..],
            [
                "14: This reads memory that was freed before.",
                notes[0],
                notes[1]
            ]
        );
        assert_eq!(
            told(&format!("{freed}{after}"))[..],
            [
                "14: This frees memory that was freed before.",
                notes[0],
                notes[1]
            ]
        );
        let other =
            "==9==ERROR: AddressSanitizer: alloc-dealloc-mismatch (operator new [] vs free) on 0x50
    #0 0x55 in free (/p/b+0xca00a)
    #1 0x55 in main /p/my list.cpp:13:38
";
        assert_eq!(
            told(other),
            ["13: Memory from new[] is freed with free, which doesn't belong to it."]
        );
    }

    #[test]
    fn explains_wrong_arithmetic_and_leaks() {
        let text = "main.c:18:45: runtime error: signed integer overflow: 2147483647 + 2 cannot be represented in type 'int'
    #0 0x55 in add /p/main.c:18:45
    #1 0x55 in main /p/main.c:30:3
";
        assert_eq!(
            told(text),
            [
                "18: Signed integer overflow: 2147483647 + 2 cannot be represented in type 'int'.",
                "30: It was called from here.",
            ]
        );
        let text = "
==9==ERROR: LeakSanitizer: detected memory leaks

Direct leak of 64 byte(s) in 2 object(s) allocated from:
    #0 0x55 in operator new(unsigned long) (/p/b+0x1088c1)
    #1 0x55 in main /p/main.c:21:34

Indirect leak of 39 byte(s) in 1 object(s) allocated from:
    #0 0x55 in operator new(unsigned long) (/p/b+0x1088c1)
    #1 0x55 in main /p/main.c:22:38

SUMMARY: AddressSanitizer: 103 byte(s) leaked in 3 allocation(s).
";
        assert_eq!(
            told(text),
            ["21: Memory that is requested here is never freed: 64 bytes in 2 blocks."]
        );
    }

    #[test]
    fn explains_threads() {
        let text = "\
==================
WARNING: ThreadSanitizer: data race (pid=25614)
  Write of size 4 at 0x55 by thread T2:
    #0 work() /p/main.c:4:53 (t+0xe0b1c) (BuildId: b42a)
    #1 void std::invoke(int) /usr/include/invoke.h:61:14 (t+0xe1442) (BuildId: b42a)

  Previous read of size 4 at 0x55 by main thread:
    #0 main /p/main.c:9:3 (t+0xe0b1c) (BuildId: b42a)

  Location is global 'total' of size 4 at 0x55 (t+0x150eae8)

  Thread T2 (tid=25618, running) created by main thread at:
    #0 pthread_create <null> (t+0x6063f) (BuildId: b42a)
    #1 main /p/main.c:8:35 (t+0xe0b75) (BuildId: b42a)

SUMMARY: ThreadSanitizer: data race /p/main.c:4:53 in work()
==================
";
        assert_eq!(
            told(text),
            [
                "4: Two threads use total at the same time, and at least one of them writes to it. A lock or an atomic variable makes that safe.",
                "9: The other thread reads it here.",
                "8: A thread starts here.",
            ]
        );
    }

    #[test]
    fn keeps_what_it_does_not_know() {
        let text = "==9==ERROR: AddressSanitizer: odd-thing on address 0x50
    #0 0x55 in other /usr/lib/other.c:1:1
";
        assert_eq!(
            told(text),
            ["The checks found a mistake here: odd-thing on address 0x50."]
        );
        assert!(told("Hello\n").is_empty());
    }

    #[test]
    fn keeps_the_options_of_the_person() {
        let folder = tempfile::tempdir().unwrap();
        let reporter = Reporter::new(&Compiler::for_tests(Family::Gcc, 13), folder.path());
        let known = |name: &str| (name == "ASAN_OPTIONS").then(|| "detect_leaks=0".to_owned());
        let options = reporter.start(known).unwrap();
        assert!(options[0].1.ends_with(":detect_leaks=0"), "{options:?}");
        assert!(options[1].1.contains("log_path=\""), "{options:?}");
        assert!(reporter.read("", &own).unwrap().text.is_empty());
        // GCC writes some to the terminal, after what the program wrote.
        let said = "hello\n/a/main.c:3:8: runtime error: division by zero\n    #0 0x5 in main /a/main.c:3\n";
        let found = reporter.read(said, &own).unwrap();
        assert_eq!(found.problems.len(), 1);
        assert!(found.text.starts_with("/a/main.c:3:8: "), "{}", found.text);
    }
}
