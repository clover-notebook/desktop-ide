//! The machine code that the compiler makes of a file, before anything runs. The compiler
//! writes it as a text, and what is only meant for the assembler is left out of it here.

mod explain;
mod read;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::Language;
use clover_toolchain::options::Optimization;
use clover_toolchain::process;
use clover_words::t;

pub use explain::explain;
pub use read::{Function, Line, read};

/// Why there is no code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    /// The line in the text of the question, counted from 1.
    pub line: Option<u32>,
    pub words: String,
}

impl From<String> for Mistake {
    fn from(words: String) -> Self {
        Self { line: None, words }
    }
}

pub struct Question {
    pub compiler: Compiler,
    pub language: Language,
    /// The options of the file, without its name.
    pub flags: Vec<String>,
    /// Where the compiler starts.
    pub folder: PathBuf,
    /// The file, which can have changes that nobody saved.
    pub path: PathBuf,
    pub text: String,
    /// Another one than in the options.
    pub speed: Option<Optimization>,
    /// An empty folder, or one that was used for this before.
    pub place: PathBuf,
}

/// Options that would make something else than the machine code of this file.
fn is_unwanted(flag: &str) -> bool {
    let of_debugger = flag.starts_with("-g") && !flag.starts_with("-gcc-");
    of_debugger || flag.starts_with("-flto") || matches!(flag, "-MJ" | "-save-temps")
}

/// Those of the file first, in the order of its text. `None` if it was stopped.
pub fn ask(question: &Question, stop: &AtomicBool) -> Result<Option<Vec<Function>>, Mistake> {
    let ending = match question.language {
        Language::C => "c",
        Language::Cpp => "cpp",
    };
    let file = question.place.join(format!("code.{ending}"));
    let written = fs::create_dir_all(&question.place).and_then(|()| {
        // The compiler finds the headers beside the real file, but not the file itself.
        fs::write(&file, &question.text)
    });
    written.map_err(|error| {
        let file = file.display();
        t!("{file} can't be written: {error}", file, error)
    })?;
    let compiler = &question.compiler;
    let mut command = compiler.command(question.language);
    command.current_dir(&question.folder);
    command.args(question.flags.iter().filter(|flag| !is_unwanted(flag)));
    if let Some(speed) = question.speed {
        command.arg(format!("-O{}", speed.id()));
    }
    if let Some(folder) = question.path.parent() {
        command.arg("-iquote").arg(folder);
    }
    if compiler.visual_studio.is_some() {
        // The lines in the form that all others use.
        command.arg("-gdwarf");
    }
    command.args(["-S", "-g1", "-w", "-fno-lto", "-fdiagnostics-color=never"]);
    command.arg("-fno-asynchronous-unwind-tables");
    if is_intel(&compiler.target) && !compiler.boxed {
        // The form that Intel's and AMD's own documents have.
        command.arg("-masm=intel");
    }
    let output = question.place.join("code.s");
    command.arg("-o").arg(&output).arg(&file);
    let finished = process::run(command, stop).map_err(|error| {
        let compiler = compiler.name();
        t!("{compiler} can't be started: {error}", compiler, error)
    })?;
    let Some(finished) = finished else {
        return Ok(None);
    };
    if !finished.status.success() {
        return Err(first_mistake(&finished.errors, &file));
    }
    let text = fs::read(&output).map_err(|error| {
        let file = output.display();
        t!("{file} can't be read: {error}", file, error)
    })?;
    Ok(Some(read(&String::from_utf8_lossy(&text), &file)))
}

fn is_intel(target: &str) -> bool {
    let kind = target.split('-').next().unwrap_or_default();
    matches!(kind, "x86_64" | "amd64" | "i386" | "i486" | "i586" | "i686")
}

/// Only a mistake in `file` itself has a line. Those of headers say where they are.
fn first_mistake(errors: &str, file: &Path) -> Mistake {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let found = errors.lines().find_map(|line| {
        let (place, words) = line.split_once("error: ")?;
        // `code.c:12:5: `, also behind a drive such as `C:`.
        let place = place.trim_end().trim_end_matches(':');
        let mut numbers = place.rsplitn(3, ':').skip(1);
        let line = numbers.next().and_then(|line| line.parse::<u32>().ok());
        let path = numbers.next().unwrap_or_default();
        let is_here = path.rsplit(['/', '\\']).next() == Some(&name);
        Some(match line {
            Some(_) if !is_here => Mistake::from(format!("{place}: {words}")),
            line => Mistake {
                line,
                words: words.to_owned(),
            },
        })
    });
    found.unwrap_or_else(|| Mistake::from(errors.trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_first_mistake() {
        let file = Path::new("/cache/code.c");
        let errors = "In file included from x\nC:\\a\\code.c:12:5: error: unknown type name 'in'\n";
        let expected = Mistake {
            line: Some(12),
            words: "unknown type name 'in'".to_owned(),
        };
        assert_eq!(first_mistake(errors, file), expected);
        let in_header = first_mistake("/p/a.h:3:1: error: expected ';'\n", file);
        assert_eq!(
            in_header,
            Mistake::from("/p/a.h:3:1: expected ';'".to_owned())
        );
        let whole = first_mistake("cc: error: unrecognized option\n", file);
        assert_eq!(whole, Mistake::from("unrecognized option".to_owned()));
    }

    #[test]
    fn leaves_out_what_would_change_the_answer() {
        assert!(is_unwanted("-g") && is_unwanted("-gcodeview") && is_unwanted("-flto=thin"));
        assert!(!is_unwanted("-gcc-toolchain") && !is_unwanted("-O2"));
    }
}
