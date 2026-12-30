//! What the projects have in common, and how it becomes the description that the app
//! knows from CMake.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_cmake::model::{Configuration, Kind, Model, Target};
use clover_make::shell;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::language::{self, Language};
use clover_words::t;
use serde_json::{Value, json};

use crate::options::{base, is_for};

#[derive(Default)]
pub struct Found {
    pub parts: Vec<Part>,
    /// Every file that was read for it.
    pub files: Vec<PathBuf>,
    pub warnings: Vec<Diagnostic>,
}

/// A program or library of a project.
#[derive(Clone)]
pub struct Part {
    /// The project file.
    pub file: PathBuf,
    /// Of the project, and of what it builds if that is one of several things.
    pub project: String,
    pub name: String,
    pub kind: Kind,
    /// How others name it for the linker, without `lib` and an ending.
    pub output: String,
    pub sources: Vec<PathBuf>,
    /// For the compiler, as GCC and Clang write them.
    pub options: Vec<String>,
    pub links: Vec<String>,
    /// Project files whose libraries it uses.
    pub needs: Vec<PathBuf>,
}

impl Found {
    pub fn warn(&mut self, file: &Path, line: u32, words: String) {
        let mut warning = Diagnostic::about_program(words);
        warning.severity = Severity::Warning;
        (warning.file, warning.line) = (file.to_owned(), line.max(1));
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// Whether this project file still has to be read.
    pub fn is_new(&mut self, file: &Path) -> bool {
        let is_new = !self.files.iter().any(|known| known == file);
        if is_new {
            self.files.push(file.to_owned());
        }
        is_new
    }
}

/// The name of a library in `-lname`, or in the path of its file.
fn library(link: &str) -> Option<&str> {
    match link.strip_prefix("-l") {
        Some(name) => Some(name),
        None if link.starts_with('-') => None,
        None => Some(base(link)),
    }
}

/// Libraries that `part` needs, those of others too.
fn needed<'a>(part: &Part, all: &'a [Part], found: &mut Vec<&'a Part>) {
    for other in all.iter().filter(|other| other.kind == Kind::Library) {
        let is_named = part.links.iter().filter_map(|link| library(link));
        let is_named = is_named.into_iter().any(|name| name == other.output);
        let is_used = is_named || part.needs.contains(&other.file);
        let is_it = other.file == part.file && other.name == part.name;
        let is_known = found
            .iter()
            .any(|known| known.file == other.file && known.name == other.name);
        if is_used && !is_it && !is_known {
            found.push(other);
            needed(other, all, found);
        }
    }
}

/// Nobody else builds the libraries of the project, so their files become part of each
/// program that uses them.
pub fn assemble(mut found: Found, compiler: &Compiler) -> (Model, Vec<Diagnostic>) {
    let parts = std::mem::take(&mut found.parts);
    let mut commands = Vec::new();
    let mut known = BTreeSet::new();
    let mut targets: Vec<Target> = Vec::new();
    for part in &parts {
        for source in &part.sources {
            if !source.is_file() {
                let name = source.file_name().unwrap_or_default().to_string_lossy();
                let words = t!("The project names {name}, but this file isn't there", name);
                found.warn(&part.file, 1, words);
            } else if known.insert(source.clone()) {
                commands.push(command(part, source, compiler));
            }
        }
        let mut libraries = Vec::new();
        if part.kind == Kind::Program {
            needed(part, &parts, &mut libraries);
        }
        let mut sources = part.sources.clone();
        let mut links = part.links.clone();
        for library in &libraries {
            sources.extend(library.sources.iter().cloned());
            links.extend(library.links.iter().cloned());
        }
        links.retain(|link| {
            let name = self::library(link);
            !name.is_some_and(|name| libraries.iter().any(|it| it.output == name))
        });
        let sources = sources.into_iter().filter(|source| source.is_file());
        let mut target = Target {
            name: part.name.clone(),
            kind: part.kind,
            file: None,
            is_shared: false,
            sources: sources.collect(),
            is_own: true,
            goal: String::new(),
            links,
        };
        if targets.iter().any(|other| other.name == target.name) {
            target.name = format!("{} ({})", part.name, part.project);
        }
        targets.push(target);
    }
    let model = Model {
        configurations: vec![Configuration {
            targets,
            ..Configuration::default()
        }],
        files: found.files,
        commands: Arc::new(commands),
    };
    (model, found.warnings)
}

fn command(part: &Part, source: &Path, compiler: &Compiler) -> Value {
    let language = language::of_source(source).unwrap_or(Language::C);
    let program = match language {
        Language::C => &compiler.c,
        Language::Cpp => &compiler.cpp,
    };
    let mut words = vec![program.to_string_lossy().into_owned()];
    words.extend(compiler.base_flags());
    let options = part.options.iter();
    words.extend(options.filter(|option| is_for(option, language)).cloned());
    words.extend(["-c".to_owned(), source.to_string_lossy().into_owned()]);
    let folder = part.file.parent().unwrap_or(&part.file);
    json!({ "directory": folder, "file": source, "command": shell::join(&words) })
}
