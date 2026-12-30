//! Gets ready for a run, and asks the tools of the compiler about it afterwards.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_toolchain::compiler::{Compiler, Family};
use clover_toolchain::process;
use clover_toolchain::wsl::{self, Wsl};
use clover_words::t;

use crate::{Coverage, Lines, gcov, lcov};

/// The first GCC whose tool can answer in a form for programs.
const FIRST_GCC: u32 = 9;
/// Windows allows no longer command than about this many files.
const AT_ONCE: usize = 60;

#[derive(Clone, Debug)]
enum Tools {
    Llvm { profdata: PathBuf, cov: PathBuf },
    Gcov(PathBuf),
}

/// Records one run of a program.
#[derive(Clone, Debug)]
pub struct Recorder {
    tools: Tools,
    /// Where the program was built.
    output: PathBuf,
}

impl Recorder {
    /// Says what is missing where it can't work. It can start programs.
    pub fn new(compiler: &Compiler, output: &Path) -> Result<Self, String> {
        if compiler.boxed {
            return Err(t("The safe box can't count which lines run. Choose another compiler in the menu beside Run or in Settings.").to_owned());
        }
        if compiler.visual_studio.is_some() {
            return Err(t("A program with the libraries of Visual Studio can't count which lines run. Choose another compiler in the menu beside Run or in Settings.").to_owned());
        }
        let tools = match compiler.family {
            Family::Clang => Tools::Llvm {
                profdata: llvm_tool(compiler, "llvm-profdata")?,
                cov: llvm_tool(compiler, "llvm-cov")?,
            },
            Family::Gcc if compiler.major < FIRST_GCC => {
                return Err(t!(
                    "Coverage needs GCC {first_gcc} or newer. This is {compiler}.",
                    first_gcc = FIRST_GCC,
                    compiler = compiler.name()
                ));
            }
            Family::Gcc => Tools::Gcov(gcov_tool(compiler)?),
        };
        Ok(Self {
            tools,
            output: output.to_owned(),
        })
    }

    /// Forgets the run before, and says which variables the program needs.
    pub fn start(&self) -> io::Result<Vec<(String, String)>> {
        match &self.tools {
            // GCC would add this run to the one before.
            Tools::Gcov(tool) => {
                for file in files_with(&self.output, "gcda") {
                    fs::remove_file(file)?;
                }
                // In WSL, programs read their letters as they are.
                match Wsl::of(tool) {
                    Some(_) => Ok(Vec::new()),
                    None => Ok(records_beside_objects(&self.output)),
                }
            }
            Tools::Llvm { .. } => {
                let folder = self.records();
                match fs::remove_dir_all(&folder) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    _ => fs::create_dir_all(&folder)?,
                }
                // A program can start itself again, so each has a file of its own.
                let place = folder.join("%p.profraw").to_string_lossy().into_owned();
                Ok(vec![("LLVM_PROFILE_FILE".to_owned(), place)])
            }
        }
    }

    /// Where the program was built.
    pub fn output(&self) -> &Path {
        &self.output
    }

    fn records(&self) -> PathBuf {
        self.output.join("coverage")
    }

    /// What ran, once the program has ended. `None` if it wrote nothing down, because it
    /// crashed or was stopped. Several programs can have run after one start.
    pub fn read(
        &self,
        programs: &[PathBuf],
        is_wanted: &dyn Fn(&Path) -> bool,
    ) -> Result<Option<Coverage>, String> {
        match &self.tools {
            Tools::Gcov(tool) => {
                let files = files_with(&self.output, "gcda");
                let mut all = Coverage::default();
                for some in files.chunks(AT_ONCE) {
                    let mut command = process::command(tool);
                    command.args(["--json-format", "--stdout", "--branch-probabilities"]);
                    command.args(some).current_dir(&self.output);
                    all.add(gcov::read(&answer(command)?, is_wanted));
                }
                for (path, lines) in &mut all.files {
                    if let Ok(text) = fs::read(path) {
                        self.keep_written_ways(lines, &String::from_utf8_lossy(&text));
                    }
                }
                Ok((!files.is_empty()).then_some(all))
            }
            Tools::Llvm { profdata, cov } => {
                let records = files_with(&self.records(), "profraw");
                // A program that was killed can leave an empty one.
                let records = records
                    .into_iter()
                    .filter(|path| fs::metadata(path).is_ok_and(|about| about.len() > 0));
                let records: Vec<_> = records.collect();
                if records.is_empty() {
                    return Ok(None);
                }
                let merged = self.records().join("all.profdata");
                for (at, some) in records.chunks(AT_ONCE).enumerate() {
                    let mut command = process::command(profdata);
                    command.args(["merge", "-sparse", "-o"]).arg(&merged);
                    if at > 0 {
                        command.arg(&merged);
                    }
                    command.args(some);
                    answer(command)?;
                }
                let mut profile = OsString::from("--instr-profile=");
                profile.push(&merged);
                let ask = |form: &[&str]| {
                    let mut command = process::command(cov);
                    command.arg("export").args(form).arg(&profile);
                    for (at, program) in programs.iter().enumerate() {
                        if at > 0 {
                            command.arg("-object");
                        }
                        command.arg(program);
                    }
                    answer(command)
                };
                let mut all = lcov::read(&ask(&["--format=lcov"])?, is_wanted);
                let form = ["--format=text", "--skip-functions", "--skip-expansions"];
                lcov::join_copies(&mut all, &ask(&form)?);
                Ok(Some(all))
            }
        }
    }
}

impl Recorder {
    /// Leaves out conditions that only the compiler knows. `read` does it for files, but
    /// can't for code that is in none.
    pub fn keep_written_ways(&self, lines: &mut Lines, text: &str) {
        if let Tools::Gcov(_) = self.tools {
            gcov::leave_out_hidden_ways(lines, text);
        }
    }
}

/// GCC writes into the program where its records go. On Windows, newer versions do it in
/// letters that the program then reads in another way, so folders with an accent are not
/// found. A variable can name the folder instead.
fn records_beside_objects(output: &Path) -> Vec<(String, String)> {
    let place = output.to_string_lossy();
    if !cfg!(windows) || place.is_ascii() {
        return Vec::new();
    }
    let count = output
        .components()
        .filter(|part| !matches!(part, Component::RootDir));
    vec![
        ("GCOV_PREFIX".to_owned(), place.into_owned()),
        ("GCOV_PREFIX_STRIP".to_owned(), count.count().to_string()),
    ]
}

fn answer(command: Command) -> Result<String, String> {
    let name = Path::new(command.get_program()).file_name();
    let name = name.unwrap_or_default().to_string_lossy().into_owned();
    let failed = |why: &str| t!("{name} can't tell which lines ran: {why}", name, why);
    match process::run(command, &AtomicBool::new(false)) {
        Ok(Some(answer)) if answer.status.success() => Ok(answer.output),
        Ok(answer) => {
            let errors = answer.map_or(String::new(), |answer| answer.errors);
            let first = errors.lines().find(|line| !line.trim().is_empty());
            Err(failed(first.unwrap_or(t("it failed"))))
        }
        Err(error) => Err(failed(&error.to_string())),
    }
}

/// All files with this ending below a folder.
fn files_with(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(_) if path.extension().is_some_and(|it| it == ending) => found.push(path),
                _ => {}
            }
        }
    }
    found.sort();
    found
}

/// Both have to be of the same version as the compiler, so the ones beside it come first.
fn llvm_tool(compiler: &Compiler, name: &str) -> Result<PathBuf, String> {
    let real = compiler.c.canonicalize().unwrap_or(compiler.c.clone());
    let version = compiler.major;
    let beside = [&real, &compiler.c].into_iter().flat_map(|path| {
        let ending = match compiler.wsl.is_some() {
            true => "",
            false => std::env::consts::EXE_SUFFIX,
        };
        [name.to_owned(), format!("{name}-{version}")]
            .map(|name| path.with_file_name(format!("{name}{ending}")))
    });
    let mut places: Vec<_> = beside.collect();
    if cfg!(target_os = "macos") && compiler.c.starts_with("/usr/bin") {
        // Apple keeps its tools elsewhere.
        let mut command = process::command(Path::new("/usr/bin/xcrun"));
        command.args(["--find", name]);
        places.extend(answer(command).map(|path| PathBuf::from(path.trim())));
    }
    places.into_iter().find(|path| wsl::is_there(path)).ok_or_else(|| {
        let words = t!("Coverage needs {name}, which belongs to {compiler} but isn't beside it.", name, compiler = compiler.name());
        match cfg!(target_os = "linux") || compiler.wsl.is_some() {
            true => t!("{words} On Ubuntu and Debian it is in the package llvm-{version}. GCC needs no other package.", words, version),
            false => words,
        }
    })
}

/// `gcov-13` for `gcc-13`.
fn gcov_tool(compiler: &Compiler) -> Result<PathBuf, String> {
    let real = compiler.c.canonicalize().unwrap_or(compiler.c.clone());
    // `cc` is often another name for it.
    let places = [&compiler.c, &real].into_iter().filter_map(|path| {
        let name = path.file_name()?.to_str()?;
        let is_gcc = name.contains("gcc");
        is_gcc.then(|| path.with_file_name(name.replacen("gcc", "gcov", 1)))
    });
    let found = places.into_iter().find(|path| wsl::is_there(path));
    found.ok_or_else(|| {
        t!(
            "Coverage needs gcov, which belongs to {compiler} but isn't beside it.",
            compiler = compiler.name()
        )
    })
}
