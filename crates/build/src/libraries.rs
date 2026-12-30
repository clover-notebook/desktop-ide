//! The libraries that a build needs: those that the project names, and others that the code
//! includes.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_libraries::own::{Failure, Own, OwnShelf, Program};
use clover_libraries::{Named, Problem, Shelf, Watch, recipe};
use clover_project::Project;
use clover_toolchain::build::Outcome;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::options::{Options, Ready};
use clover_vcpkg::Vcpkg;
use clover_words::t;
use clover_workspace::files;

/// Its code says which libraries it needs.
pub struct Including {
    pub main: String,
    /// Where the project looks for headers itself.
    pub folders: Vec<PathBuf>,
    pub others: Others,
}

/// The other files that can be parts of a program.
pub enum Others {
    Nothing,
    Known(Arc<Vec<PathBuf>>),
    /// All in this folder.
    In(PathBuf),
}

impl Others {
    fn list(self) -> io::Result<Arc<Vec<PathBuf>>> {
        Ok(match self {
            Self::Nothing => Arc::default(),
            Self::Known(files) => files,
            Self::In(folder) => {
                let all = files::list(&folder)?.into_iter();
                let files = all.filter(|entry| !entry.is_folder);
                Arc::new(files.map(|entry| entry.path).collect())
            }
        })
    }
}

/// The libraries that a project names. The code says which others it needs.
pub fn libraries_of(project: &Project) -> Result<Vec<String>, String> {
    let ids: Vec<String> = project.libraries.keys().cloned().collect();
    match ids.iter().find(|id| recipe::find(id).is_none()) {
        Some(unknown) => Err(t!(
            "The project uses the library “{unknown}”, which this version of Clover Notebook doesn't know. A newer one may.",
            unknown
        )),
        None => Ok(ids),
    }
}

/// Where a project looks for headers itself.
pub fn headers_of_project(options: &Options, folder: &Path) -> Vec<PathBuf> {
    let folders = options.include_folders.iter();
    folders.map(|inner| folder.join(inner)).collect()
}

/// What a build gets, and what is new about the libraries of the person, if they were
/// looked at.
pub type Collected = (Vec<Ready>, Option<(Vec<Failure>, Vec<Own>)>);

/// Downloads and builds what is missing of these libraries, and builds the others on this
/// computer that a program includes. It can take minutes.
pub fn collect(
    ids: &[String],
    program: Option<Including>,
    (shelf, own): (&Shelf, &OwnShelf),
    compiler: &Compiler,
    watch: &Watch,
) -> Result<Collected, Problem> {
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let Some(Including {
        main,
        folders,
        others,
    }) = program
    else {
        return Ok((shelf.prepare(&ids, compiler, watch)?, None));
    };
    let files = others.list()?;
    let program = Program {
        main: &main,
        files: &files,
        folders: &folders,
    };
    let mut made = own.prepare(&program, &ids, shelf, compiler, watch)?;
    let vcpkg = Vcpkg::new(&shelf.folder());
    if vcpkg.is_here() && Vcpkg::builds_with(compiler) {
        let mut names = own.outside(&program)?;
        let folders: Vec<_> = made.ready.iter().flat_map(|it| &it.include).collect();
        names.retain(|name| !folders.iter().any(|folder| folder.join(name).is_file()));
        let names = names.iter().map(String::as_str);
        let system = clover_vcpkg::system(compiler);
        made.ready
            .extend(vcpkg.installed(compiler).ready_for(names, system));
    }
    Ok((made.ready, Some((made.failures, own.all()?))))
}

/// What to say instead of a build.
pub fn explain(problem: &Problem, library: Option<Named>) -> Outcome {
    if matches!(problem, Problem::Stopped) {
        return Outcome::Stopped;
    }
    let message = match (problem, library) {
        // It says the name itself.
        (Problem::System(_), _) | (_, None) => problem.to_string(),
        (_, Some(library)) => t!(
            "{name} can't be used yet. {problem}",
            name = library.name,
            problem
        ),
    };
    Outcome::Failed {
        problems: vec![Diagnostic::about_program(message)],
        details: String::new(),
    }
}
