//! Reads the projects of other IDEs as they are, without writing to them. They say which
//! files a program has and with which options, and the app builds it by itself. The answer
//! has the form of the one of CMake.

mod codeblocks;
mod model;
mod options;
mod visual_studio;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clover_cmake::model::Model;
use clover_cmake::project::Outcome;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic;
use clover_words::t;

use model::{Found, assemble};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ide {
    CodeBlocks,
    VisualStudio,
}

impl Ide {
    /// The one that made the project of this folder.
    pub fn of(folder: &Path) -> Option<Self> {
        let all = [Self::CodeBlocks, Self::VisualStudio];
        all.into_iter().find(|ide| !ide.files_in(folder).is_empty())
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::CodeBlocks => "Code::Blocks",
            Self::VisualStudio => "Visual Studio",
        }
    }

    /// Whether a change of this file can change what a project builds.
    pub fn is_part(self, file: &Path) -> bool {
        let endings: &[&str] = match self {
            Self::CodeBlocks => &["cbp", "workspace"],
            Self::VisualStudio => &["sln", "slnx", "vcxproj", "props"],
        };
        endings.iter().any(|ending| ends_with(file, ending))
    }

    /// The folder of a file that people double-click to open a project in its IDE.
    pub fn folder_of(file: &Path) -> Option<&Path> {
        let endings = ["cbp", "workspace", "sln", "slnx", "vcxproj"];
        let opens = endings.iter().any(|ending| ends_with(file, ending));
        file.parent().filter(|_| opens)
    }

    /// The files that open the projects of a folder. One for all of them comes first.
    fn files_in(self, folder: &Path) -> Vec<PathBuf> {
        let (all, single): (&[&str], &str) = match self {
            Self::CodeBlocks => (&["workspace"], "cbp"),
            Self::VisualStudio => (&["sln", "slnx"], "vcxproj"),
        };
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut files: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
        files.sort();
        let with = |endings: &[&str]| -> Vec<PathBuf> {
            let fits = |file: &&PathBuf| endings.iter().any(|ending| ends_with(file, ending));
            let found = files.iter().filter(fits).filter(|file| file.is_file());
            found.cloned().collect()
        };
        let mut found = with(all);
        found.extend(with(&[single]));
        found
    }

    /// `kind` is "Debug" or another of these names, for projects that have both.
    pub fn read(
        self,
        folder: &Path,
        compiler: &Compiler,
        kind: &str,
    ) -> io::Result<Outcome<Model>> {
        let mut found = Found::default();
        for file in self.files_in(folder) {
            let result = match self {
                Self::CodeBlocks => codeblocks::read(&file, compiler, kind, &mut found),
                Self::VisualStudio => visual_studio::read(&file, compiler, kind, &mut found),
            };
            if let Err(problem) = result {
                return Ok(Outcome::Failed {
                    problems: vec![*problem],
                    details: String::new(),
                });
            }
        }
        let (result, warnings) = assemble(found, compiler);
        Ok(Outcome::Done { result, warnings })
    }
}

fn ends_with(file: &Path, ending: &str) -> bool {
    file.extension()
        .is_some_and(|it| it.eq_ignore_ascii_case(ending))
}

/// The text of a project file.
fn load(file: &Path) -> Result<String, Box<Diagnostic>> {
    let failed = |error: String| {
        let words = t!("This project file can't be read: {error}", error);
        let mut problem = Diagnostic::about_program(words);
        (problem.file, problem.line) = (file.to_owned(), 1);
        Box::new(problem)
    };
    let bytes = fs::read(file).map_err(|error| failed(error.to_string()))?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    // Older versions wrote other letters than ASCII in the way of their Windows.
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

fn parse<'a>(file: &Path, text: &'a str) -> Result<roxmltree::Document<'a>, Box<Diagnostic>> {
    roxmltree::Document::parse(text).map_err(|error| {
        let words = t!("This project file can't be read: {error}", error);
        let mut problem = Diagnostic::about_program(words);
        problem.file = file.to_owned();
        (problem.line, problem.column) = (error.pos().row.max(1), error.pos().col.max(1));
        Box::new(problem)
    })
}

/// Both IDEs write the separators of Windows.
fn place(folder: &Path, path: &str) -> PathBuf {
    clover_toolchain::paths::joined(folder, &path.trim().replace('\\', "/"))
}
