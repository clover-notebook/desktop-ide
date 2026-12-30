//! Builds a program from one source file and whatever other files of the project
//! it needs, so that nobody has to list them. Files that didn't change since the
//! last build are not compiled again.

use clover_words::t;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::SystemTime;

use crate::compiler::{Compiler, Family};
use crate::diagnostics::{self, Diagnostic, Severity};
use crate::language::{self, Language};
use crate::missing;
use crate::objects::{self, Symbols};
use crate::options::Options;
use crate::outline::outer_words;
use crate::process;
use crate::reports::gather_lines;

pub struct Request<'a> {
    pub compiler: &'a Compiler,
    pub options: &'a Options,
    /// The file to run.
    pub main: &'a Path,
    /// Every file of the project. Only the source files among them are used.
    pub files: &'a [PathBuf],
    /// The compiler runs here, so relative options start here.
    pub folder: &'a Path,
    /// For compiled files. It belongs to the app.
    pub output: &'a Path,
    pub stop: &'a AtomicBool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Built {
        program: PathBuf,
        /// The files the program consists of, the main one first.
        sources: Vec<PathBuf>,
        warnings: Vec<Diagnostic>,
    },
    Failed {
        problems: Vec<Diagnostic>,
        /// What the linker said, for people who want to read it.
        details: String,
    },
    /// The file has no `main`, but these files that do have one use it.
    NoMain {
        programs: Vec<PathBuf>,
    },
    Stopped,
}

struct Object {
    source: PathBuf,
    path: PathBuf,
    language: Language,
    symbols: Symbols,
    messages: Vec<Diagnostic>,
    /// Every file it was made from.
    inputs: Vec<PathBuf>,
}

enum Compiled {
    Object(Box<Object>),
    Failed(Vec<Diagnostic>),
}

/// Reads the files of the project once, so that a second round needs no disk.
struct Candidate<'a> {
    path: &'a PathBuf,
    text: String,
}

pub fn build(request: &Request) -> io::Result<Outcome> {
    let Some(_) = language::of_source(request.main) else {
        let message = t("This is not a C or C++ source file, so it can't be run.").to_owned();
        return Ok(failed(vec![Diagnostic::about_program(message)]));
    };
    fs::create_dir_all(request.output)?;
    let main = match compile(request, request.main)? {
        None => return Ok(Outcome::Stopped),
        Some(Compiled::Failed(problems)) => return Ok(failed(problems)),
        Some(Compiled::Object(object)) => *object,
    };
    if !main.symbols.has_main {
        let programs = programs_using(request, request.main);
        // Tests can leave it to their library. But a file that other programs use is
        // no test.
        let is_test = request.options.ready.iter().any(|library| library.has_main)
            && !programs.iter().any(|program| uses(program, &main));
        if !is_test {
            return Ok(Outcome::NoMain { programs });
        }
    }

    let mut objects = vec![main];
    let mut tried: HashSet<PathBuf> = HashSet::from([request.main.to_owned()]);
    let parts = request.options.parts.iter().map(PathBuf::as_path);
    let parts: Vec<_> = parts.filter(|part| *part != request.main).collect();
    tried.extend(parts.iter().map(|&path| path.to_owned()));
    let Some(compiled) = compile_all(request, &parts)? else {
        return Ok(Outcome::Stopped);
    };
    for result in compiled {
        match result {
            Compiled::Object(object) => objects.push(*object),
            Compiled::Failed(problems) => return Ok(failed(problems)),
        }
    }
    // Problems of files that might have had what is missing. They only matter
    // if the program can't be built without them.
    let mut broken: Vec<Diagnostic> = Vec::new();
    let mut candidates: Option<Vec<Candidate>> = None;
    loop {
        let missing = missing(&objects);
        if missing.is_empty() {
            break;
        }
        let candidates = candidates.get_or_insert_with(|| read_candidates(request));
        let names: HashSet<&str> = missing
            .iter()
            .flat_map(|symbol| objects::written_names(symbol))
            .collect();
        let promising: Vec<&Path> = candidates
            .iter()
            .filter(|candidate| !tried.contains(candidate.path))
            .filter(|candidate| {
                outer_words(&candidate.text)
                    .iter()
                    .any(|word| names.contains(word))
            })
            .map(|candidate| candidate.path.as_path())
            .collect();
        if promising.is_empty() {
            break;
        }
        tried.extend(promising.iter().map(|&path| path.to_owned()));
        let Some(compiled) = compile_all(request, &promising)? else {
            return Ok(Outcome::Stopped);
        };
        let mut offered = Vec::new();
        for result in compiled {
            match result {
                Compiled::Object(object) => offered.push(*object),
                Compiled::Failed(problems) => broken.extend(problems),
            }
        }
        add_needed(&mut objects, offered);
    }
    link(request, objects, broken)
}

fn failed(problems: Vec<Diagnostic>) -> Outcome {
    Outcome::Failed {
        problems,
        details: String::new(),
    }
}

fn missing(objects: &[Object]) -> HashSet<String> {
    let has = |name: &String| {
        objects.iter().any(|object| {
            object.symbols.defined.contains(name) || object.symbols.shared.contains(name)
        })
    };
    objects
        .iter()
        .flat_map(|object| &object.symbols.needed)
        .filter(|name| !has(name))
        .cloned()
        .collect()
}

fn read_candidates<'a>(request: &'a Request) -> Vec<Candidate<'a>> {
    request
        .files
        .iter()
        .filter(|path| language::of_source(path).is_some())
        .filter_map(|path| {
            let text = String::from_utf8_lossy(&fs::read(path).ok()?).into_owned();
            Some(Candidate { path, text })
        })
        .collect()
}

/// Takes the files that define something missing. When two could, the one that
/// belongs to an included header wins, then the nearest.
fn add_needed(objects: &mut Vec<Object>, mut offered: Vec<Object>) {
    offered.retain(|object| !object.symbols.has_main);
    loop {
        let missing = missing(objects);
        let useful = |object: &Object| {
            object
                .symbols
                .defined
                .iter()
                .any(|name| missing.contains(name))
                || object
                    .symbols
                    .shared
                    .iter()
                    .any(|name| missing.contains(name))
        };
        let collides = |object: &Object| {
            objects
                .iter()
                .any(|taken| !taken.symbols.defined.is_disjoint(&object.symbols.defined))
        };
        let best = offered
            .iter()
            .enumerate()
            .filter(|(_, object)| useful(object) && !collides(object))
            .min_by_key(|(_, object)| distance(objects, &object.source))
            .map(|(index, _)| index);
        match best {
            Some(index) => objects.push(offered.swap_remove(index)),
            None => return,
        }
    }
}

fn distance(objects: &[Object], source: &Path) -> (usize, usize, PathBuf) {
    // "src/list.c" belongs to "src/list.h", and "source/list.c" probably does to
    // "include/list.h".
    let from_header = objects
        .iter()
        .flat_map(|object| &object.inputs)
        .filter(|input| language::is_header(input) && input.file_stem() == source.file_stem())
        .map(|header| {
            if header.parent() == source.parent() {
                0
            } else {
                1
            }
        })
        .min()
        .unwrap_or(2);
    let main = &objects[0].source;
    let shared = main
        .components()
        .zip(source.components())
        .take_while(|(a, b)| a == b)
        .count();
    let steps = main.components().count() + source.components().count() - 2 * shared;
    (from_header, steps, source.to_owned())
}

/// Files with a `main` that use what this file defines, to offer them instead.
fn programs_using(request: &Request, file: &Path) -> Vec<PathBuf> {
    let all = read_candidates(request);
    let Some(this) = all.iter().find(|candidate| candidate.path == file) else {
        return Vec::new();
    };
    let own = outer_words(&this.text);
    let mut found: Vec<_> = all
        .iter()
        .filter(|candidate| candidate.path != file)
        .filter_map(|candidate| {
            let words = outer_words(&candidate.text);
            words.contains("main").then_some(())?;
            // Any use counts here, also inside functions.
            let is_part = |char: char| char.is_alphanumeric() || char == '_';
            let uses = candidate
                .text
                .split(|char: char| !is_part(char))
                .filter(|word| own.contains(word) && !words.contains(word))
                .collect::<HashSet<_>>()
                .len();
            Some((std::cmp::Reverse(uses), candidate.path.clone()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

/// Whether a program names something that only this file defines.
fn uses(program: &Path, object: &Object) -> bool {
    let Ok(text) = fs::read(program) else {
        return false;
    };
    let text = String::from_utf8_lossy(&text);
    let words: HashSet<&str> = text
        .split(|char: char| !char.is_alphanumeric() && char != '_')
        .collect();
    // All names of a symbol, because tests can be in the namespace of the program.
    object.symbols.defined.iter().any(|symbol| {
        let names = objects::written_names(symbol);
        !names.is_empty() && names.iter().all(|name| words.contains(name))
    })
}

/// Compiles several files at once. `None` means that the user stopped it.
fn compile_all(request: &Request, sources: &[&Path]) -> io::Result<Option<Vec<Compiled>>> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(BTreeMap::new());
    let threads = thread::available_parallelism()
        .map_or(2, usize::from)
        .min(sources.len());
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(source) = sources.get(index) else {
                        return;
                    };
                    let result = compile(request, source);
                    results
                        .lock()
                        .expect("no thread fails")
                        .insert(index, result);
                }
            });
        }
    });
    results
        .into_inner()
        .expect("no thread fails")
        .into_values()
        .map(Result::transpose)
        .collect::<Option<io::Result<Vec<_>>>>()
        .transpose()
}

fn compile(request: &Request, source: &Path) -> io::Result<Option<Compiled>> {
    let language = language::of_source(source).unwrap_or(Language::C);
    let compiler = request.compiler.for_language(language);
    let mut arguments: Vec<OsString> = request
        .options
        .compile_flags(request.compiler, language)
        .into_iter()
        .map(OsString::from)
        .collect();
    let place = request.output.join(object_name(source));
    let path = place.with_added_extension("o");
    let record = place.with_added_extension("made");

    // The headers of libraries aren't among the inputs.
    let libraries = request.options.ready.iter();
    let libraries: String = libraries.map(|it| it.version.as_str()).collect();
    let identity = format!(
        "{} {} {libraries}{}{arguments:?}",
        compiler.display(),
        request.compiler.version,
        request.compiler.base_flags().join(" ")
    );
    if let Some((messages, inputs)) = Record::still_valid(&record, &identity)
        && let Some(symbols) = objects::read(&path)
    {
        let messages = diagnostics::read(&messages, request.folder);
        return Ok(Some(Compiled::Object(Box::new(Object {
            source: source.to_owned(),
            path,
            language,
            symbols,
            messages,
            inputs,
        }))));
    }

    let dependencies = place.with_added_extension("d");
    match request.compiler.family {
        Family::Clang => arguments.extend([
            "-fdiagnostics-print-source-range-info".into(),
            "-fno-caret-diagnostics".into(),
        ]),
        Family::Gcc => arguments.push("-fno-diagnostics-show-caret".into()),
    }
    if request.compiler.for_windows
        && request.compiler.family == Family::Gcc
        && language == Language::Cpp
    {
        // Without it, a compiled file for Windows can't have more than about 32,000 sections,
        // which long headers with templates need.
        arguments.push("-Wa,-mbig-obj".into());
    }
    arguments.push("-fdiagnostics-color=never".into());
    arguments.extend(["-MMD".into(), "-MF".into(), dependencies.clone().into()]);
    arguments.extend(["-c".into(), source.into(), "-o".into(), path.clone().into()]);
    let _ = fs::remove_file(&record);
    let started = SystemTime::now();
    let mut command = request.compiler.command(language);
    command.current_dir(request.folder).args(arguments);
    let Some(finished) = process::run(command, request.stop)? else {
        return Ok(None);
    };
    let messages = diagnostics::read(&finished.errors, request.folder);
    if !finished.status.success() {
        let mut problems = messages;
        if !problems
            .iter()
            .any(|problem| problem.severity == Severity::Error)
        {
            // A wrong option, or the compiler itself failed.
            problems.push(Diagnostic::about_program(first_line(&finished.errors)));
        }
        return Ok(Some(Compiled::Failed(problems)));
    }
    let mut list = fs::read_to_string(&dependencies).unwrap_or_default();
    if let Some(wsl) = request.compiler.linux() {
        list = wsl.outside(&list);
    }
    let inputs: Vec<_> = read_dependencies(&list)
        .into_iter()
        .map(|input| request.folder.join(input))
        .collect();
    let symbols = objects::read(&path)
        .ok_or_else(|| io::Error::other(t!("{file} can't be read", file = path.display())))?;
    Record::write(&record, &identity, started, &inputs, &finished.errors)?;
    Ok(Some(Compiled::Object(Box::new(Object {
        source: source.to_owned(),
        path,
        language,
        symbols,
        messages,
        inputs,
    }))))
}

fn first_line(errors: &str) -> String {
    errors
        .lines()
        .find(|line| line.contains("error"))
        .or_else(|| errors.lines().next())
        .unwrap_or(t("The compiler stopped without a message."))
        .to_owned()
}

/// Two files of a project can have the same name in different folders.
fn object_name(source: &Path) -> String {
    let hash = source
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let readable: String = stem
        .chars()
        .filter(|char| char.is_ascii_alphanumeric() || matches!(char, '_' | '-'))
        .take(40)
        .collect();
    format!("{readable}-{hash:016x}")
}

/// Notes from which files, and with which options, an object was made.
struct Record;

impl Record {
    fn write(
        path: &Path,
        identity: &str,
        started: SystemTime,
        inputs: &[PathBuf],
        messages: &str,
    ) -> io::Result<()> {
        let mut text = format!("{identity}\n");
        for input in inputs {
            let facts = fs::metadata(input)?;
            // Somebody saved the file while it was being compiled, so nobody
            // knows which version the object is from.
            if facts.modified()? >= started {
                return Ok(());
            }
            text.push_str(&format!("{}\t{}\n", stamp(&facts)?, input.display()));
        }
        text.push('\n');
        text.push_str(messages);
        fs::write(path, text)
    }

    fn still_valid(path: &Path, identity: &str) -> Option<(String, Vec<PathBuf>)> {
        let text = fs::read_to_string(path).ok()?;
        let (head, messages) = text.split_once("\n\n")?;
        let mut lines = head.lines();
        if lines.next()? != identity {
            return None;
        }
        let mut inputs = Vec::new();
        for line in lines {
            let (known, input) = line.split_once('\t')?;
            if stamp(&fs::metadata(input).ok()?).ok()? != known {
                return None;
            }
            inputs.push(PathBuf::from(input));
        }
        Some((messages.to_owned(), inputs))
    }
}

fn stamp(facts: &fs::Metadata) -> io::Result<String> {
    let modified = facts
        .modified()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    Ok(format!("{}-{}", modified.as_nanos(), facts.len()))
}

/// Reads the list that compilers write for Make: "main.o: main.c my\ list.h \".
pub(crate) fn read_dependencies(text: &str) -> Vec<String> {
    let text = text.replace("\\\r\n", " ").replace("\\\n", " ");
    // The object's own path can contain ": " only escaped, and "C:\" has no space.
    let Some((_, list)) = text.split_once(": ") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut current = String::new();
    let mut chars = list.chars().peekable();
    while let Some(char) = chars.next() {
        match char {
            '\\' if matches!(chars.peek(), Some(' ' | '#')) => current.extend(chars.next()),
            '$' if chars.peek() == Some(&'$') => current.extend(chars.next()),
            char if char.is_whitespace() => {
                if !current.is_empty() {
                    found.push(std::mem::take(&mut current));
                }
            }
            char => current.push(char),
        }
    }
    if !current.is_empty() {
        found.push(current);
    }
    found
}

fn link(request: &Request, objects: Vec<Object>, broken: Vec<Diagnostic>) -> io::Result<Outcome> {
    let is_cpp = objects
        .iter()
        .any(|object| object.language == Language::Cpp);
    let language = if is_cpp { Language::Cpp } else { Language::C };
    let suffix = if request.compiler.for_windows {
        ".exe"
    } else if request.compiler.boxed {
        ".wasm"
    } else {
        ""
    };
    let stem = request
        .main
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    // Each program in a folder of its own: it keeps the name of its source, and
    // two files called main.c don't share one.
    let folder = request.output.join(object_name(request.main));
    fs::create_dir_all(&folder)?;
    let program = folder.join(format!("{stem}{suffix}"));

    let arguments = || {
        let mut command = request.compiler.command(language);
        command
            .current_dir(request.folder)
            .args(objects.iter().map(|object| &object.path))
            .arg("-o")
            .arg(&program)
            .args(request.options.link_flags(request.compiler));
        let has_main = || objects.iter().any(|it| it.symbols.defined.contains("main"));
        if request.compiler.visual_studio.is_some() && request.options.windowed && has_main() {
            // Without a terminal, the linker would look for WinMain.
            command.arg("-Wl,-entry:mainCRTStartup");
        }
        if request.compiler.for_windows && request.compiler.family == Family::Gcc {
            command.args(weak_definitions(&objects));
        }
        command
    };
    let Some(mut finished) = process::run(arguments(), request.stop)? else {
        return Ok(Outcome::Stopped);
    };
    if !finished.status.success() && diagnostics::is_mistake_of_gcc(&finished.errors) {
        let mut again = arguments();
        again.arg("-Wl,--allow-multiple-definition");
        let Some(second) = process::run(again, request.stop)? else {
            return Ok(Outcome::Stopped);
        };
        finished = second;
    }
    let mut messages = diagnostics::unique(
        objects
            .iter()
            .flat_map(|object| object.messages.clone())
            .collect(),
    );
    if finished.status.success() {
        if request.options.has_reports(request.compiler) {
            gather_lines(request.compiler, &program, request.stop);
        }
        return Ok(Outcome::Built {
            program,
            sources: objects.into_iter().map(|object| object.source).collect(),
            warnings: messages,
        });
    }
    let mut problems = broken;
    // If the file that should have a name didn't compile, that says more.
    let is_error = |problem: &Diagnostic| problem.severity == Severity::Error;
    if !problems.iter().any(is_error) {
        let sources = objects.iter().map(|object| object.source.as_path());
        let sources: Vec<_> = sources.collect();
        problems.extend(missing::explain(&finished.errors, request.folder, &sources));
    }
    if problems.is_empty() {
        problems.push(Diagnostic::about_program(link_problem(&finished.errors)));
    }
    problems.append(&mut messages);
    Ok(Outcome::Failed {
        problems,
        details: finished.errors,
    })
}

/// The linker of GCC for Windows doesn't see that another file defines a function
/// as weak. It only finds the symbol that GCC makes of it, such as
/// `.weak.draw.first`, so the options say that this is the one.
fn weak_definitions(objects: &[Object]) -> Vec<String> {
    let defined: HashSet<&str> = objects
        .iter()
        .flat_map(|object| &object.symbols.defined)
        .map(String::as_str)
        .collect();
    let needed: BTreeSet<&str> = objects
        .iter()
        .flat_map(|object| &object.symbols.needed)
        .map(String::as_str)
        .filter(|name| !defined.contains(name))
        .collect();
    let mut options = Vec::new();
    for name in needed {
        let start = format!(".weak.{name}.");
        let real = objects
            .iter()
            .filter(|object| object.symbols.shared.contains(name))
            .flat_map(|object| &object.symbols.defined)
            .find(|symbol| symbol.starts_with(&start));
        if let Some(real) = real {
            options.push(format!("-Wl,--defsym,{name}={real}"));
        }
    }
    options
}

fn link_problem(errors: &str) -> String {
    diagnostics::link_problem(errors).unwrap_or_else(|| first_line(errors))
}

/// Builds that run at the same time would write the same files.
#[derive(Clone, Default)]
pub struct Turns {
    known: Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>,
    /// The folder of the files through which other processes wait too.
    locks: Option<PathBuf>,
}

impl Turns {
    /// For builds that other processes can start too. All of them name the same folder.
    pub fn shared(locks: PathBuf) -> Self {
        Self {
            known: Arc::default(),
            locks: Some(locks),
        }
    }

    /// Waits until no other build uses `output`, then does `work`.
    pub fn take<T>(&self, output: &Path, work: impl FnOnce() -> T) -> T {
        let turn = {
            let mut turns = self
                .known
                .lock()
                .unwrap_or_else(|broken| broken.into_inner());
            turns.entry(output.to_owned()).or_default().clone()
        };
        let _turn = turn.lock().unwrap_or_else(|broken| broken.into_inner());
        // It ends with this function, and also if the process does.
        let _lock = self.lock(output);
        work()
    }

    /// Some disks know no locks. A build without one is better than none.
    fn lock(&self, output: &Path) -> Option<fs::File> {
        let folder = self.locks.as_ref()?;
        let mut hasher = DefaultHasher::new();
        output.hash(&mut hasher);
        fs::create_dir_all(folder).ok()?;
        let file = fs::File::create(folder.join(format!("{:016x}", hasher.finish()))).ok()?;
        file.lock().ok()?;
        Some(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lists_for_make() {
        let text = "out/main.o: main.c \\\n  my\\ list.h C:\\\\x.h /usr/a$$b.h\n";
        assert_eq!(read_dependencies(text)[..2], ["main.c", "my list.h"]);
        assert_eq!(read_dependencies(text)[3], "/usr/a$b.h");
        assert_eq!(
            read_dependencies("C:\\out\\main.o: C:\\src\\a.c\r\n"),
            ["C:\\src\\a.c"]
        );
        assert!(read_dependencies("").is_empty());
    }

    #[test]
    fn builds_of_two_processes_wait_for_each_other() {
        let folder = tempfile::tempdir().unwrap();
        // They share nothing but the folder, like two processes.
        let turns = [(); 2].map(|()| Turns::shared(folder.path().join("locks")));
        let is_busy = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            for turns in &turns {
                scope.spawn(|| {
                    for _ in 0..5 {
                        turns.take(Path::new("out"), || {
                            assert!(!is_busy.swap(true, Ordering::SeqCst));
                            std::thread::sleep(std::time::Duration::from_millis(5));
                            is_busy.store(false, Ordering::SeqCst);
                        });
                    }
                });
            }
        });
        assert_eq!(
            fs::read_dir(folder.path().join("locks")).unwrap().count(),
            1
        );
    }

    #[test]
    fn names_objects_apart() {
        assert_ne!(
            object_name(Path::new("a/list.c")),
            object_name(Path::new("b/list.c"))
        );
        assert!(object_name(Path::new("été 1.c")).starts_with("t1-"));
    }
}
