//! Notebooks as programs: what a build of one needs, and which cell a message is about.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_cells::plan::Plan;
use clover_cells::session;
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::options::Options;
use clover_workspace::{files, save};

/// Everything that its thread needs to build a notebook.
pub struct Work {
    pub source: String,
    pub support: String,
    pub is_cpp: bool,
    pub is_untitled: bool,
    /// The files of the open folder, if the notebook is in it.
    pub listed: Option<Arc<Vec<PathBuf>>>,
    pub output: PathBuf,
}

/// The program that is made of the cells.
pub fn main_name(is_cpp: bool) -> &'static str {
    if is_cpp { "notebook.cpp" } else { "notebook.c" }
}

impl Work {
    /// Writes the program into the folder of its build and finds the files that it
    /// may use.
    pub fn prepare(&self, folder: &Path) -> io::Result<(PathBuf, Vec<PathBuf>)> {
        // A notebook that has no place yet has no folder either.
        fs::create_dir_all(folder)?;
        fs::create_dir_all(&self.output)?;
        let main = self.output.join(main_name(self.is_cpp));
        let support = self.output.join("clover-support.c");
        save::write(&main, self.source.as_bytes())?;
        save::write(&support, self.support.as_bytes())?;
        let mut all = match &self.listed {
            _ if self.is_untitled => Vec::new(),
            Some(listed) => listed.to_vec(),
            None => {
                let beside = files::list(folder)?.into_iter();
                let beside = beside.filter(|entry| !entry.is_folder);
                beside.map(|entry| entry.path).collect()
            }
        };
        all.extend([main.clone(), support]);
        Ok((main, all))
    }
}

/// What is different for the program of a notebook, whoever reads or compiles it.
pub fn set_options(options: &mut Options, notebook: &Path, folder: &Path) {
    options.defines.push(session::IN_NOTEBOOK.to_owned());
    // What people chose themselves comes later, and so it wins.
    options
        .extra
        .splice(0..0, session::QUIET.map(str::to_owned));
    // The program is elsewhere, but looks for headers from here.
    let beside = notebook.parent().unwrap_or(Path::new(""));
    for folder in [beside, folder] {
        options.extra.push(format!("-iquote{}", folder.display()));
    }
}

/// Turns the messages of the compiler into ones about the cells. Those about cells
/// that ran before are left out, unless they are why the build failed.
pub fn messages(problems: Vec<Diagnostic>, plan: &Plan, notebook: &Path) -> Vec<Diagnostic> {
    let ours = |mut problem: Diagnostic| {
        problem.message = session::plain_message(&problem.message);
        let name = problem.file.file_name().unwrap_or_default().to_owned();
        if let Some(step) = plan.step_of(&name.to_string_lossy()) {
            problem.file = notebook.join(name);
            return (problem, Some(step));
        }
        (problem, None)
    };
    let mut result = Vec::new();
    for problem in problems {
        let (mut problem, step) = ours(problem);
        let is_past = step.is_some_and(|step| step < plan.replayed);
        if is_past && problem.severity != Severity::Error {
            continue;
        }
        problem.notes = std::mem::take(&mut problem.notes)
            .into_iter()
            .map(|note| ours(note).0)
            .collect();
        result.push(problem);
    }
    result
}

#[cfg(test)]
mod tests {
    use clover_cells::file::{Kind, Mode};
    use clover_cells::plan::{Step, Which};

    use super::*;

    #[test]
    fn leaves_out_warnings_about_the_past() {
        let step = |cell: u64, source: &str| Step {
            cell,
            kind: Kind::Code,
            source: source.into(),
        };
        let cells = [step(1, "int a;"), step(2, "clock();")];
        let past = &cells[..1];
        let plan = Plan::new(&cells, Which::One(1), Mode::Free, past, false).unwrap();
        let about = |file: &str, severity, message: &str| Diagnostic {
            severity,
            file: format!("/cache/{file}").into(),
            line: 1,
            ..Diagnostic::about_program(message.into())
        };
        let problems = vec![
            about("cell-1.c", Severity::Warning, "unused a"),
            about("cell-1.c", Severity::Error, "bad a"),
            about("cell-2.c", Severity::Warning, "call to clover_taken_clock"),
            about("list.h", Severity::Warning, "other"),
        ];
        let found = messages(problems, &plan, Path::new("/x/a.ccnb"));
        let found: Vec<_> = found
            .iter()
            .map(|problem| (problem.file.as_path(), problem.message.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (Path::new("/x/a.ccnb/cell-1.c"), "bad a"),
                (Path::new("/x/a.ccnb/cell-2.c"), "call to clock"),
                (Path::new("/cache/list.h"), "other"),
            ]
        );
    }
}
