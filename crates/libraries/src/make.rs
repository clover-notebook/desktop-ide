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
use clover_words::t;
use sha2::{Digest, Sha256};

use crate::fetch::matching;
use crate::recipe::{Build, Recipe, System};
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
        formatter.write_str(&t!(
            "{library} needs {header}, which belongs to the system and isn't installed. ",
            library,
            header
        ))?;
        match command {
            Some(command) => formatter.write_str(&t!(
                "Type this in a terminal, then try again:\n\n{command}",
                command
            )),
            None => formatter.write_str(t("Install its development files, then try again.")),
        }
    }
}

/// One library to compile.
pub struct Job<'a> {
    /// For the name of the archive.
    pub id: &'a str,
    pub build: &'a Build,
    /// The folder with its files.
    pub files: &'a Path,
    /// For what is made of them.
    pub place: &'a Path,
    /// Someone added it. Its recipe comes from its files, so it names them without
    /// patterns, and not all of its headers have to work.
    pub is_own: bool,
}

fn system<'a>(build: &'a Build, compiler: &Compiler) -> &'a System {
    if compiler.boxed {
        &build.boxed
    } else if compiler.for_windows {
        &build.windows
    } else if compiler.target.contains("apple") || compiler.target.contains("darwin") {
        &build.macos
    } else {
        &build.linux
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
    let system = system(&recipe.build, compiler);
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

/// How the folder of each compiler starts.
const BUILT: &str = "built-";

fn defines<'a>(build: &'a Build, compiler: &Compiler) -> impl Iterator<Item = &'a String> {
    build.defines.iter().chain(&system(build, compiler).defines)
}

fn describe(job: &Job, compiler: &Compiler, folder: &Path) -> Ready {
    let build = job.build;
    let mut include = Vec::new();
    if build.has_made_headers() {
        include.push(folder.join("include"));
    }
    include.extend(build.include.iter().map(|inner| joined(job.files, inner)));
    Ready {
        include,
        defines: defines(build, compiler).cloned().collect(),
        archive: (!build.is_only_headers()).then(|| folder.join(archive_name(job))),
        links: system(build, compiler).links.clone(),
        has_main: build.has_main,
        version: String::new(),
    }
}

/// The folder for this compiler. Everything that changes the result is in its name.
fn folder(job: &Job, compiler: &Compiler) -> PathBuf {
    let build = serde_json::to_string(job.build).unwrap_or_default();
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
    job.place.join(format!("{BUILT}{mark}"))
}

fn archive_name(job: &Job) -> String {
    format!("lib{}.a", job.id)
}

/// Whether some compiler made it before.
pub fn was_made(job: &Job) -> bool {
    if job.build.is_only_headers() {
        return true;
    }
    let folders = fs::read_dir(job.place).into_iter().flatten().flatten();
    folders
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(BUILT))
        .any(|entry| entry.path().join(archive_name(job)).is_file())
}

/// A library that was made before.
pub fn made(job: &Job, compiler: &Compiler) -> Option<Ready> {
    if !job.files.is_dir() {
        return None;
    }
    let ready = describe(job, compiler, &folder(job, compiler));
    let is_there = ready.archive.as_ref().is_none_or(|path| path.is_file());
    is_there.then_some(ready)
}

pub fn make(
    job: &Job,
    compiler: &Compiler,
    needed: &[Ready],
    watch: &Watch,
) -> Result<Ready, Problem> {
    if let Some(ready) = made(job, compiler) {
        return Ok(ready);
    }
    let folder = folder(job, compiler);
    let ready = describe(job, compiler, &folder);
    let Some(archive) = &ready.archive else {
        return Ok(ready);
    };
    let work = tempfile::tempdir_in(job.place)?;
    if let Some(included) = included_archive(job, compiler) {
        let unfinished = work.path().join("library.a");
        fs::copy(included, &unfinished)?;
        fs::create_dir_all(&folder)?;
        return put(&unfinished, archive).map(|()| ready);
    }
    let sources = sources(job, compiler, work.path())?;
    let flags = flags(job, compiler, &ready, needed, work.path());
    let objects = compile(job, &sources, &flags, compiler, work.path(), watch)?;
    // It gets its name only once it is complete.
    let unfinished = work.path().join("library.a");
    write_archive(&unfinished, &objects, compiler)?;
    fs::create_dir_all(&folder)?;
    for (name, text) in made_headers(job.build) {
        let path = folder.join("include").join(name);
        fs::create_dir_all(path.parent().expect("it is in the folder"))?;
        fs::write(path, text)?;
    }
    put(&unfinished, archive).map(|()| ready)
}

fn put(unfinished: &Path, archive: &Path) -> Result<(), Problem> {
    match fs::rename(unfinished, archive) {
        Err(_) if archive.is_file() => Ok(()),
        result => Ok(result?),
    }
}

/// To compile what opens a window or plays sound on a Mac, a compiler needs files of
/// Xcode, which must not come with the app. So these few libraries come compiled.
/// `examples/for_mac.rs` makes them.
pub const COMPILED_FOR_MAC: [&str; 6] =
    ["freeglut", "glfw", "imgui", "miniaudio", "raylib", "sdl3"];

fn included_archive(job: &Job, compiler: &Compiler) -> Option<PathBuf> {
    if !compiler.included || job.is_own {
        return None;
    }
    let root = compiler.c.parent()?.parent()?;
    let mark = job.place.file_name()?.to_str()?;
    let path = root.join("libraries").join(format!("{}-{mark}.a", job.id));
    path.is_file().then_some(path)
}

/// Headers that include the ones of the library, and say that they are in C. What they
/// include themselves comes first, because it can't be inside.
/// The headers for programs that stand before those of the library.
fn made_headers(build: &Build) -> impl Iterator<Item = (&String, String)> {
    let linkage = build.c_linkage.iter();
    let linkage = linkage.map(|header| (header, c_linkage(header)));
    let others = build.forwards.iter();
    let others =
        others.flat_map(|(header, names)| names.iter().map(move |name| (name, forward(header))));
    linkage.chain(others)
}

pub fn forward(header: &str) -> String {
    format!("#pragma once\n#include <{header}>\n")
}

pub fn c_linkage(header: &str) -> String {
    format!(
        "#pragma once\n\
         #include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n\
         #ifdef __cplusplus\nextern \"C\" {{\n#endif\n\
         #include_next <{header}>\n\
         #ifdef __cplusplus\n}}\n#endif\n"
    )
}

fn sources(job: &Job, compiler: &Compiler, work: &Path) -> Result<Vec<PathBuf>, Problem> {
    let build = job.build;
    let mut patterns = build.sources.clone();
    let mut written = build.written.clone();
    let system = system(build, compiler);
    patterns.extend(system.sources.iter().cloned());
    written.extend(system.written.clone());
    let mut found: Vec<PathBuf> = match job.is_own {
        true => patterns
            .iter()
            .map(|inner| joined(job.files, inner))
            .collect(),
        false => matching(job.files, &patterns)?
            .into_iter()
            .map(|inner| job.files.join(inner))
            .collect(),
    };
    for (name, text) in &written {
        let path = work.join(name);
        fs::write(&path, text)?;
        if !is_header(name) {
            found.push(path);
        }
    }
    Ok(found)
}

/// Some libraries need a header that says what this system has. It isn't compiled.
pub fn is_header(name: &str) -> bool {
    name.ends_with(".h")
}

fn flags(
    job: &Job,
    compiler: &Compiler,
    ready: &Ready,
    needed: &[Ready],
    work: &Path,
) -> Vec<OsString> {
    let build = job.build;
    let system = system(build, compiler);
    // Its warnings are nothing that people here can do something about.
    let mut flags: Vec<OsString> = vec!["-O2".into(), "-w".into()];
    flags.extend(defines(build, compiler).map(|name| format!("-D{name}").into()));
    flags.extend(build.flags.iter().map(Into::into));
    flags.extend(system.flags.iter().map(Into::into));
    // Before the folders of the library, which can have another one of the same name.
    let mut written = build.written.keys().chain(system.written.keys());
    if written.any(|name| is_header(name)) {
        flags.extend(["-I".into(), work.into()]);
    }
    let inside = build.inside.iter().map(|inner| joined(job.files, inner));
    let include = std::iter::once(ready)
        .chain(needed)
        .flat_map(|library| library.include.clone());
    for folder in inside.chain(include) {
        flags.extend(["-I".into(), folder.into()]);
    }
    flags
}

fn compile(
    job: &Job,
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
    // Not every header with code in it works everywhere. The others still do.
    let written = job.build.written.len();
    let can_be_missing =
        |index: usize| job.is_own && sources.len() > 1 && index >= sources.len() - written;
    let compile_some = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(source) = sources.get(index) else {
                return;
            };
            if problem.lock().expect("no thread fails").is_some() {
                return;
            }
            let result = compile_one(job, source, &objects[index], flags, compiler, watch);
            if let Err(found) = result
                && !(can_be_missing(index) && matches!(found, Problem::Compiler(_)))
            {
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
        None => Ok(objects.into_iter().filter(|path| path.is_file()).collect()),
    }
}

fn compile_one(
    job: &Job,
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
        let (c, cpp) = (&job.build.c_standard, &job.build.cpp_standard);
        let (c, cpp) = (c.as_deref(), cpp.as_deref());
        command.arg(match language {
            Language::C => format!("-std={}", c.unwrap_or("gnu17")),
            Language::Cpp => format!("-std={}", cpp.unwrap_or("gnu++17")),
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
    Err(Problem::Compiler(answer.errors))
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

#[cfg(test)]
mod tests {
    use super::*;
    use clover_toolchain::compiler::Family;

    #[test]
    fn takes_a_library_that_came_compiled() {
        let folder = tempfile::tempdir().unwrap();
        let place = |inner: &str| folder.path().join(inner);
        for inner in ["bin", "libraries", "shelf/raylib/6.2-abc/files"] {
            fs::create_dir_all(place(inner)).unwrap();
        }
        fs::write(place("libraries/raylib-6.2-abc.a"), "compiled").unwrap();
        let mut compiler = Compiler {
            family: Family::Clang,
            included: true,
            // There is none, so nothing can be compiled here.
            c: place("bin/clang"),
            cpp: place("bin/clang++"),
            version: "23.1.7".into(),
            major: 23,
            target: "arm64-apple-macosx12.0".into(),
            for_windows: false,
            boxed: false,
            headers: None,
            visual_studio: None,
            wsl: None,
        };
        let recipe = crate::recipe::find("raylib").unwrap();
        let (files, shelf) = (
            place("shelf/raylib/6.2-abc/files"),
            place("shelf/raylib/6.2-abc"),
        );
        let job = crate::job(recipe, &files, &shelf);
        let ready = make(&job, &compiler, &[], &Watch::default()).unwrap();
        let archive = ready.archive.unwrap();
        assert_eq!(fs::read_to_string(archive).unwrap(), "compiled");
        assert!(ready.links.contains(&"Cocoa".to_owned()));
        // Another compiler of the computer builds it itself.
        compiler.included = false;
        assert_eq!(included_archive(&job, &compiler), None);
    }
}
