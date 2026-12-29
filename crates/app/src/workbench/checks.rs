//! Runs programs with checks, and shows the mistakes that these find at their lines.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_cells::plan::Plan as Cells;
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::reports::{Reporter, Reports};
use clover_words::{plural, t};
use gpui_kit::*;

use super::Workbench;
use super::testing::is_of_others;
use crate::notebook;
use crate::places;

/// One program that runs with checks.
pub(super) struct Checking {
    reporter: Reporter,
    root: PathBuf,
    files: Arc<Vec<PathBuf>>,
    cells: Option<(PathBuf, Cells)>,
}

impl Checking {
    pub fn new(reporter: Reporter, root: &Path, files: Arc<Vec<PathBuf>>) -> Self {
        Self {
            reporter,
            root: root.to_owned(),
            files,
            cells: None,
        }
    }

    pub fn with_cells(mut self, notebook: &Path, plan: Cells) -> Self {
        self.cells = Some((notebook.to_owned(), plan));
        self
    }

    /// A file of the project, by the name that a report has for it.
    fn own(&self, path: &Path) -> Option<PathBuf> {
        let name = path.file_name()?;
        if let Some((_, plan)) = &self.cells
            && plan.step_of(name.to_str()?).is_some()
        {
            return Some(path.to_owned());
        }
        if path.is_relative() && path.components().count() == 1 {
            // Apple's tools leave the folder out.
            let mut same = self
                .files
                .iter()
                .filter(|file| file.file_name() == Some(name));
            return same.next().filter(|_| same.next().is_none()).cloned();
        }
        // A compiler can know the project by another name, such as /private/tmp on a Mac.
        let real = self.root.canonicalize().unwrap_or(self.root.clone());
        let inside = path.strip_prefix(&self.root).or(path.strip_prefix(&real));
        let path = self.root.join(inside.ok()?);
        let is_own = path.is_file() && !is_of_others(&path, &self.root) && !places::is_ours(&path);
        is_own.then_some(path)
    }

    fn read(&self, said: &str) -> Result<Reports, String> {
        let read = self.reporter.read(said, &|path| self.own(path));
        let mut reports =
            read.map_err(|error| t!("What the checks found can't be read: {error}.", error))?;
        if let Some((notebook, plan)) = &self.cells {
            reports.problems = notebook::messages(reports.problems, plan, notebook);
        }
        Ok(reports)
    }
}

impl Workbench {
    /// Remembers what to read once the program in this terminal or notebook has ended.
    pub(super) fn check(&mut self, runs_in: EntityId, checking: Checking) {
        self.checking = Some((runs_in, checking));
    }

    /// A program has ended in this terminal or notebook.
    pub(super) fn read_reports(&mut self, ran_in: EntityId, cx: &mut Context<Self>) {
        // Another program can end first.
        let checking = self.checking.take_if(|(place, _)| *place == ran_in);
        let Some((_, checking)) = checking else {
            return;
        };
        let said = self.said_in(ran_in, cx);
        let work = cx
            .background_executor()
            .spawn(async move { checking.read(&said) });
        cx.spawn(async move |this, cx| {
            let reports = work.await;
            let _ = this.update(cx, |this, cx| this.show_reports(ran_in, reports, cx));
        })
        .detach();
    }

    /// Everything that the program wrote in this terminal or notebook.
    fn said_in(&self, ran_in: EntityId, cx: &App) -> String {
        let terminal = self.terminals.iter().find(|it| it.entity_id() == ran_in);
        if let Some(terminal) = terminal {
            return terminal.read(cx).all_text();
        }
        let documents = self.documents();
        let mut notebooks = documents.iter().filter_map(|it| it.read(cx).notebook());
        let notebook = notebooks.find(|it| it.entity_id() == ran_in);
        notebook.map_or_else(String::new, |it| it.read(cx).all_output())
    }

    fn show_reports(
        &mut self,
        ran_in: EntityId,
        reports: Result<Reports, String>,
        cx: &mut Context<Self>,
    ) {
        let (problems, text, words) = match reports {
            Ok(reports) => {
                let words = self.words_for(&reports);
                (reports.problems, reports.text, words)
            }
            Err(problem) => (Vec::new(), String::new(), Some(problem)),
        };
        let terminal = self.terminals.iter().find(|it| it.entity_id() == ran_in);
        if let Some(terminal) = terminal {
            terminal.update(cx, |terminal, cx| terminal.explain(words, cx));
        }
        let is_there = |document: &Entity<crate::document::Document>| {
            let view = document.read(cx).notebook()?.clone();
            (view.entity_id() == ran_in).then_some(view)
        };
        if let Some(view) = self.documents().iter().find_map(is_there) {
            view.update(cx, |view, cx| view.found(&problems, cx));
        }
        if problems.is_empty() && text.is_empty() {
            return;
        }
        // What the compiler said about this program still counts.
        let mut all = self.runner.problems.clone();
        all.extend(problems);
        self.show_problems(all, cx);
        self.runner.details = text;
        cx.notify();
    }

    /// The first mistake in one sentence, for below the output of the program.
    fn words_for(&self, reports: &Reports) -> Option<String> {
        let Some(first) = reports.problems.first() else {
            let line = reports.text.lines().find(|line| !line.is_empty())?;
            return Some(line.to_owned());
        };
        let is_mistake = |problem: &&Diagnostic| problem.severity == Severity::Error;
        let first = reports.problems.iter().find(is_mistake).unwrap_or(first);
        let place = match first.line {
            0 => String::new(),
            line => format!("{}: ", self.problem_place(&first.file, line)),
        };
        let more = match reports.problems.len() - 1 {
            0 => String::new(),
            more => format!(
                " {}",
                plural(
                    more,
                    "There is {count} more.",
                    "There are {count} more.",
                    &[]
                )
            ),
        };
        Some(format!("{place}{}{more}", first.message))
    }
}
