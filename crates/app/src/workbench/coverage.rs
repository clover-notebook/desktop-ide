//! Runs programs so that they count their lines, and shows what they reached.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clover_cells::plan::Plan as Cells;
use clover_coverage::{Coverage, Lines, Recorder};
use clover_workspace::text;
use gpui_kit::component::input::Rope;
use gpui_kit::{prelude::*, *};

use super::run::Goal;
use super::testing::is_of_others;
use super::{Panel, Workbench};
use crate::ask::failed;
use crate::coverage::{Covered, CoveredEvent, Ran};
use crate::places;

/// One program that counts its lines.
pub(super) struct Recording {
    recorder: Recorder,
    program: PathBuf,
    title: String,
    /// The project, whose files are the ones that count.
    root: PathBuf,
    /// When its files were saved. Later changes don't fit what it counted.
    pub saved: SystemTime,
    cells: Option<OfCells>,
}

struct OfCells {
    notebook: PathBuf,
    plan: Cells,
    /// The program that is made of its cells.
    main: PathBuf,
}

/// What the programs of the last run counted.
#[derive(Default)]
pub struct Recorded {
    /// Of the terminal or the notebook where the program runs.
    running: Option<(EntityId, Recording)>,
    all: Coverage,
    silent: Vec<String>,
    /// The tests that run now count their lines.
    pub of_tests: bool,
}

/// What a program counted, for its files and for its cells.
pub(super) type Read = Result<Option<(Coverage, Vec<Ran>)>, String>;

impl Recording {
    /// Forgets what this program counted before. The variables are for its start.
    pub fn start(
        recorder: Recorder,
        program: &Path,
        title: &str,
        root: &Path,
        saved: SystemTime,
    ) -> Result<(Self, Vec<(String, String)>), String> {
        let variables = recorder
            .start()
            .map_err(|error| format!("What the last run counted can't be removed: {error}"))?;
        let recording = Self {
            recorder,
            program: program.to_owned(),
            title: title.to_owned(),
            root: root.to_owned(),
            saved,
            cells: None,
        };
        Ok((recording, variables))
    }

    /// `main` is the program that was made of the cells.
    pub fn with_cells(mut self, notebook: &Path, main: PathBuf, plan: Cells) -> Self {
        self.cells = Some(OfCells {
            notebook: notebook.to_owned(),
            main,
            plan,
        });
        self
    }

    /// Asks the tools of the compiler, which takes a moment.
    fn read(&self) -> Read {
        // A tool can know the project by another name, such as /private/tmp on a Mac.
        let real = self.root.canonicalize().unwrap_or(self.root.clone());
        let place = |path: &Path| {
            let inside = path.strip_prefix(&self.root).or(path.strip_prefix(&real));
            Some(self.root.join(inside.ok()?))
        };
        let is_cell = |path: &Path| self.cells.as_ref().is_some_and(|cells| cells.owns(path));
        let is_wanted = |path: &Path| {
            let is_own = |path: PathBuf| {
                !is_of_others(&path, &self.root) && !path.starts_with(places::cache())
            };
            // GCC also names texts that we put around the cells, which are no files.
            is_cell(path) || (path.is_file() && place(path).is_some_and(is_own))
        };
        let Some(read) = self.recorder.read(&self.program, &is_wanted)? else {
            return Ok(None);
        };
        let mut coverage = Coverage::default();
        let mut cells = Vec::new();
        for (path, lines) in read.files {
            match &self.cells {
                Some(known) if known.owns(&path) => cells.push((path, lines)),
                _ => {
                    let path = place(&path).unwrap_or(path);
                    coverage.files.insert(path, lines);
                }
            }
        }
        let cells = self.cells.as_ref().map(|known| known.sort(cells));
        let mut cells = cells.unwrap_or_default();
        for cell in &mut cells {
            let text = cell.text.as_ref().map(Rope::to_string);
            let text = text.unwrap_or_default();
            self.recorder.keep_written_ways(&mut cell.lines, &text);
        }
        Ok(Some((coverage, cells)))
    }
}

impl OfCells {
    /// Clang counts the lines of the program that we made. GCC names the cells.
    fn owns(&self, path: &Path) -> bool {
        path == self.main || self.step_named(path).is_some()
    }

    fn step_named(&self, path: &Path) -> Option<usize> {
        self.plan.step_of(path.file_name()?.to_str()?)
    }

    fn sort(&self, files: Vec<(PathBuf, Lines)>) -> Vec<Ran> {
        let mut steps = vec![Lines::new(); self.plan.steps.len()];
        for (path, lines) in files {
            if path == self.main {
                let origins = self.plan.origins();
                for (number, line) in lines {
                    let origin = origins.get(number as usize - 1).copied().flatten();
                    if let Some((step, number)) = origin {
                        // An `#include` leaves an empty line in its cell.
                        steps[step].entry(number).or_insert(line);
                    }
                }
            } else if let Some(step) = self.step_named(&path) {
                // The program goes on after a cell, as if the cell had more lines.
                let count = self.plan.steps[step].source.lines().count();
                let own = lines.into_iter();
                steps[step].extend(own.filter(|(number, _)| *number as usize <= count));
            }
        }
        let paths = self.plan.paths(&self.notebook);
        let steps = steps.into_iter().zip(&self.plan.steps).zip(paths);
        let known = steps.filter(|((lines, _), _)| !lines.is_empty());
        known
            .map(|((lines, step), path)| Ran {
                cell: Some(step.cell),
                text: Some(Rope::from(step.source.as_str())),
                path,
                lines,
            })
            .collect()
    }
}

/// The files with their texts, unless they were changed after `saved`.
fn with_texts(coverage: &Coverage, saved: SystemTime) -> Vec<Ran> {
    let files = coverage.files.iter().map(|(path, lines)| {
        let changed = fs::metadata(path).and_then(|about| about.modified());
        let is_same = changed.is_ok_and(|changed| changed <= saved);
        let bytes = is_same.then(|| fs::read(path).ok()).flatten();
        let decoded = bytes.and_then(|bytes| text::decode(&bytes));
        Ran {
            path: path.clone(),
            cell: None,
            lines: lines.clone(),
            text: decoded.map(|decoded| Rope::from(decoded.source.as_str())),
        }
    });
    files.collect()
}

impl Workbench {
    /// Whether the program that is built now has to count its lines.
    pub(super) fn counts_lines(&self, goal: Goal) -> bool {
        goal == Goal::RunCovered || (goal == Goal::Test && self.recorded.of_tests)
    }

    /// Remembers what to read once the program in this terminal or notebook has ended.
    pub(super) fn record(&mut self, runs_in: EntityId, recording: Recording) {
        self.recorded.running = Some((runs_in, recording));
    }

    pub(super) fn forget_coverage(&mut self, cx: &mut Context<Self>) {
        let of_tests = self.recorded.of_tests;
        self.recorded = Recorded {
            of_tests,
            ..Recorded::default()
        };
        self.covered.update(cx, |covered, cx| covered.clear(cx));
    }

    /// A program has ended in this terminal or notebook.
    pub(super) fn read_recording(&mut self, ran_in: EntityId, cx: &mut Context<Self>) {
        let running = self.recorded.running.take();
        let Some((_, recording)) = running.filter(|(place, _)| *place == ran_in) else {
            return;
        };
        self.recorded.of_tests = false;
        self.forget_coverage(cx);
        let read = self.read_counted(recording, cx);
        let main = self.window;
        cx.spawn(async move |this, cx| {
            let problem = read.await;
            let _ = main.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let Some(problem) = problem {
                        return failed(problem, window, cx);
                    }
                    // Beside the output there is a tab for it. Without the output in this
                    // place, there is room for the list.
                    let is_covered = this.panel == Some(Panel::Terminal);
                    if !is_covered || this.is_apart() {
                        this.show_panel(Panel::Coverage, cx);
                    }
                });
            });
        })
        .detach();
    }

    /// Adds what a program counted to what is shown. Gives back why that isn't possible.
    pub(super) fn read_counted(
        &mut self,
        recording: Recording,
        cx: &mut Context<Self>,
    ) -> Task<Option<String>> {
        let before = std::mem::take(&mut self.recorded.all);
        let work = cx.background_executor().spawn(async move {
            let read = recording.read();
            let mut all = before;
            let (cells, problem, is_silent) = match read {
                Ok(Some((more, cells))) => {
                    all.add(more);
                    (cells, None, false)
                }
                Ok(None) => (Vec::new(), None, true),
                Err(problem) => (Vec::new(), Some(problem), false),
            };
            let files = with_texts(&all, recording.saved);
            (all, files, cells, problem, is_silent, recording)
        });
        cx.spawn(async move |this, cx| {
            let (all, mut files, cells, problem, is_silent, recording) = work.await;
            let shown = this.update(cx, |this, cx| {
                this.recorded.all = all;
                if is_silent {
                    this.recorded.silent.push(recording.title);
                }
                files.extend(cells);
                let silent = this.recorded.silent.clone();
                let of_tests = this.recorded.of_tests;
                this.covered.update(cx, |covered, cx| {
                    covered.of_tests = of_tests;
                    covered.show(files, silent, recording.root, cx);
                });
                // Someone may have typed meanwhile.
                for document in this.documents() {
                    this.move_coverage(&document, cx);
                }
                cx.notify();
            });
            problem.filter(|_| shown.is_ok())
        })
    }

    /// Moves the marks with the lines of a document.
    pub(super) fn move_coverage(
        &self,
        document: &Entity<crate::document::Document>,
        cx: &mut Context<Self>,
    ) {
        if self.covered.read(cx).is_empty() {
            return;
        }
        let document = document.read(cx);
        let path = document.path.clone();
        if let Some(view) = document.notebook().cloned() {
            let names = view.read(cx).names();
            let texts = names.iter().enumerate().map(|(index, (_, name))| {
                let text = view.read(cx).cell_text(index, cx);
                text.map(|text| (path.join(name), text))
            });
            let texts: Vec<_> = texts.flatten().collect();
            return self.covered.update(cx, |covered, cx| {
                covered.follow_cells(&path, &names);
                for (path, text) in texts {
                    covered.follow(&path, &text, cx);
                }
            });
        }
        if let Some(editor) = document.editor() {
            let text = editor.read(cx).text().clone();
            self.covered
                .update(cx, |covered, cx| covered.follow(&path, &text, cx));
        }
    }

    pub(super) fn on_covered(
        &mut self,
        _: &Entity<Covered>,
        event: &CoveredEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let CoveredEvent::Open(path, line) = event;
        self.go_to_place(path, *line, 1, window, cx);
    }
}
