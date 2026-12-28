//! Compiles a library into one archive, once for each compiler.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use ar_archive_writer::{ArchiveKind, DEFAULT_OBJECT_READER, NewArchiveMember};
use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::Ready;
use clover_toolchain::process;
use sha2::{Digest, Sha256};

use crate::fetch::matching;
use crate::recipe::{Recipe, System};
use crate::{Problem, Watch, joined};

/// A change of how archives are made changes this, so that old ones aren't used.
const MAKER: &str = "1";

/// What the system lacks, and how to get it.
#[derive(Debug)]
pub struct Missing {
    pub library: String,
    pub header: String,
    /// What to type in a terminal, if the app knows this system.
    pub command: Option<String>,
}

impl fmt::Display for Missing {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self {
            library,
            header,
            command,
        } = self;
        write!(
            formatter,
            "{library} needs {header}, which belongs to the system and isn't installed. "
        )?;
        match command {
            Some(command) => write!(
                formatter,
                "Type this in a terminal, then try again:\n\n{command}"
            ),
            None => formatter.write_str("Install its development files, then try again."),
        }
    }
}

fn system<'a>(recipe: &'a Recipe, compiler: &Compiler) -> &'a System {
    if compiler.boxed {
        &recipe.build.boxed
    } else if compiler.for_windows {
        &recipe.build.windows
    } else if compiler.target.contains("apple") || compiler.target.contains("darwin") {
        &recipe.build.macos
    } else {
        &recipe.build.linux
    }
}

/// Whether the library can work with this compiler, before anything is downloaded.
pub fn check(recipe: &Recipe, compiler: &Compiler) -> Result<(), Problem> {
    if compiler.boxed {
        return match recipe.needs_system {
            true => Err(Problem::Boxed),
            false => Ok(()),
        };
    }
    let system = system(recipe, compiler);
    if system.headers.is_empty() {
        return Ok(());
    }
    let folder = tempfile::tempdir()?;
    for header in &system.headers {
        let file = folder.path().join("look.c");
        fs::write(&file, format!("#include <{header}>\n"))?;
        let mut command = compiler.command(Language::C);
        command.args(["-E", "-w", "-o"]);
        command.arg(folder.path().join("look.i")).arg(&file);
        let answer = process::run(command, &false.into())?;
        if answer.is_some_and(|answer| !answer.status.success()) {
            return Err(Problem::System(Missing {
                library: recipe.name.clone(),
                header: header.clone(),
                command: install_command(system),
            }));
        }
    }
    Ok(())
}

fn install_command(system: &System) -> Option<String> {
    let known = [
        ("apt", "sudo apt install"),
        ("dnf", "sudo dnf install"),
        ("pacman", "sudo pacman -S"),
        ("zypper", "sudo zypper install"),
    ];
    known.iter().find_map(|(name, command)| {
        let packages = system.packages.get(*name)?;
        let exists = Path::new("/usr/bin").join(name).is_file();
        exists.then(|| format!("{command} {packages}"))
    })
}

fn defines<'a>(recipe: &'a Recipe, compiler: &Compiler) -> impl Iterator<Item = &'a String> {
    let all = recipe.build.defines.iter();
    all.chain(&system(recipe, compiler).defines)
}

fn describe(recipe: &Recipe, compiler: &Compiler, place: &Path, folder: &Path) -> Ready {
    let build = &recipe.build;
    let files = place.join("files");
    let is_only_headers = build.sources.is_empty() && build.written.is_empty();
    let mut include = Vec::new();
    if !build.c_linkage.is_empty() {
        include.push(folder.join("include"));
    }
    include.extend(build.include.iter().map(|inner| joined(&files, inner)));
    Ready {
        include,
        defines: defines(recipe, compiler).cloned().collect(),
        archive: (!is_only_headers).then(|| folder.join(format!("lib{}.a", recipe.id))),
        links: system(recipe, compiler).links.clone(),
        has_main: build.has_main,
    }
}

/// The folder for this compiler. Everything that changes the result is in its name.
fn folder(recipe: &Recipe, compiler: &Compiler, place: &Path) -> PathBuf {
    let build = serde_json::to_string(&recipe.build).unwrap_or_default();
    let mut all = Sha256::new();
    for part in [
        MAKER,
        &build,
        &compiler.target,
        &compiler.version,
        &compiler.c.to_string_lossy(),
    ] {
        all.update(part.as_bytes());
        all.update([0]);
    }
    let mark: String = all.finalize()[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    place.join(format!("built-{mark}"))
}

/// A library that was made before.
pub fn made(recipe: &Recipe, compiler: &Compiler, place: &Path) -> Option<Ready> {
    if !place.join("files").is_dir() {
        return None;
    }
    let ready = describe(recipe, compiler, place, &folder(recipe, compiler, place));
    let is_there = ready.archive.as_ref().is_none_or(|path| path.is_file());
    is_there.then_some(ready)
}

pub fn make(
    recipe: &Recipe,
    compiler: &Compiler,
    place: &Path,
    needed: &[Ready],
    watch: &Watch,
) -> Result<Ready, Problem> {
    if let Some(ready) = made(recipe, compiler, place) {
        return Ok(ready);
    }
    let folder = folder(recipe, compiler, place);
    let ready = describe(recipe, compiler, place, &folder);
    let Some(archive) = &ready.archive else {
        return Ok(ready);
    };
    let work = tempfile::tempdir_in(place)?;
    let sources = sources(recipe, compiler, &place.join("files"), work.path())?;
    let flags = flags(recipe, compiler, &place.join("files"), &ready, needed);
    let objects = compile(&sources, &flags, compiler, work.path(), watch)?;
    // It gets its name only once it is complete.
    let unfinished = work.path().join("library.a");
    write_archive(&unfinished, &objects, compiler)?;
    fs::create_dir_all(&folder)?;
    write_c_linkage(&recipe.build.c_linkage, &folder.join("include"))?;
    match fs::rename(&unfinished, archive) {
        Err(_) if archive.is_file() => {}
        result => result?,
    }
    Ok(ready)
}

/// Headers that include the ones of the library, and say that they are in C. What they
/// include themselves comes first, because it can't be inside.
fn write_c_linkage(headers: &[String], folder: &Path) -> io::Result<()> {
    for header in headers {
        fs::create_dir_all(folder)?;
        let text = format!(
            "#pragma once\n\
             #include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n\
             #ifdef __cplusplus\nextern \"C\" {{\n#endif\n\
             #include_next <{header}>\n\
             #ifdef __cplusplus\n}}\n#endif\n"
        );
        fs::write(folder.join(header), text)?;
    }
    Ok(())
}

fn sources(
    recipe: &Recipe,
    compiler: &Compiler,
    files: &Path,
    work: &Path,
) -> Result<Vec<PathBuf>, Problem> {
    let build = &recipe.build;
    let mut patterns = build.sources.clone();
    let mut written = build.written.clone();
    let system = system(recipe, compiler);
    patterns.extend(system.sources.iter().cloned());
    written.extend(system.written.clone());
    let mut found: Vec<PathBuf> = matching(files, &patterns)?
        .into_iter()
        .map(|inner| files.join(inner))
        .collect();
    for (name, text) in &written {
        let path = work.join(name);
        fs::write(&path, text)?;
        found.push(path);
    }
    Ok(found)
}

fn flags(
    recipe: &Recipe,
    compiler: &Compiler,
    files: &Path,
    ready: &Ready,
    needed: &[Ready],
) -> Vec<OsString> {
    let build = &recipe.build;
    // Its warnings are nothing that people here can do something about.
    let mut flags: Vec<OsString> = vec!["-O2".into(), "-w".into()];
    flags.extend(defines(recipe, compiler).map(|name| format!("-D{name}").into()));
    flags.extend(build.flags.iter().map(Into::into));
    flags.extend(system(recipe, compiler).flags.iter().map(Into::into));
    let inside = build.inside.iter().map(|inner| joined(files, inner));
    let include = std::iter::once(ready)
        .chain(needed)
        .flat_map(|library| library.include.clone());
    for folder in inside.chain(include) {
        flags.extend(["-I".into(), folder.into()]);
    }
    flags
}

fn compile(
    sources: &[PathBuf],
    flags: &[OsString],
    compiler: &Compiler,
    work: &Path,
    watch: &Watch,
) -> Result<Vec<PathBuf>, Problem> {
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let problem: Mutex<Option<Problem>> = Mutex::new(None);
    let objects: Vec<PathBuf> = (0..sources.len())
        .map(|index| {
            let stem = sources[index].file_stem().unwrap_or_default();
            work.join(format!("{}-{index}.o", stem.to_string_lossy()))
        })
        .collect();
    let compile_some = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(source) = sources.get(index) else {
                return;
            };
            if problem.lock().expect("no thread fails").is_some() {
                return;
            }
            if let Err(found) = compile_one(source, &objects[index], flags, compiler, watch) {
                problem
                    .lock()
                    .expect("no thread fails")
                    .get_or_insert(found);
                return;
            }
            let done = done.fetch_add(1, Ordering::Relaxed) + 1;
            watch.got(done as u64, sources.len() as u64);
        }
    };
    thread::scope(|scope| {
        let threads = thread::available_parallelism().map_or(2, usize::from);
        for _ in 0..threads.min(sources.len()) {
            scope.spawn(compile_some);
        }
    });
    match problem.into_inner().expect("no thread fails") {
        Some(problem) => Err(problem),
        None => Ok(objects),
    }
}

fn compile_one(
    source: &Path,
    object: &Path,
    flags: &[OsString],
    compiler: &Compiler,
    watch: &Watch,
) -> Result<(), Problem> {
    // Objective-C, which a Mac needs, counts as C.
    let language = language::of_source(source).unwrap_or(Language::C);
    let mut command = compiler.command(language);
    let chosen = flags
        .iter()
        .any(|flag| flag.to_string_lossy().starts_with("-std="));
    if !chosen {
        command.arg(match language {
            Language::C => "-std=gnu17",
            Language::Cpp => "-std=gnu++17",
        });
    }
    command.args(flags).arg("-c").arg(source);
    command.arg("-o").arg(object);
    let Some(answer) = process::run(command, watch.stopping())? else {
        return Err(Problem::Stopped);
    };
    if answer.status.success() {
        return Ok(());
    }
    let mut lines = answer.errors.lines();
    let first = lines
        .find(|line| line.contains("error"))
        .unwrap_or_else(|| answer.errors.lines().next().unwrap_or("no reason given"));
    Err(Problem::Compiler(first.to_owned()))
}

/// The tool for this has another name everywhere, and Windows and the safe box come
/// without one, so the app does it itself.
fn write_archive(path: &Path, objects: &[PathBuf], compiler: &Compiler) -> io::Result<()> {
    let mut members = Vec::new();
    for object in objects {
        members.push(NewArchiveMember {
            buf: Box::new(fs::read(object)?),
            object_reader: &DEFAULT_OBJECT_READER,
            member_name: object
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            mtime: 0,
            uid: 0,
            gid: 0,
            perms: 0o644,
        });
    }
    let kind = if compiler.target.contains("apple") || compiler.target.contains("darwin") {
        ArchiveKind::Darwin
    } else {
        ArchiveKind::Gnu
    };
    let mut file = io::BufWriter::new(fs::File::create(path)?);
    ar_archive_writer::write_archive_to_stream(&mut file, &members, kind, false, None)?;
    io::Write::flush(&mut file)
}
