//! Runs programs that are measured, and shows where they spent their time or who asked for
//! their memory.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clover_cells::plan::Plan as Cells;
use clover_profile::{Profile, Profiler, Read, What};
use clover_words::t;
use clover_workspace::text;
use gpui_kit::component::input::Rope;
use gpui_kit::{prelude::*, *};

use super::testing::is_of_others;
use super::{Panel, Workbench};
use crate::ask::failed;
use crate::places;
use crate::profiler::{Found, Measured, MeasuredEvent, Run, Source, View};

/// One program that is measured.
pub(super) struct Measuring {
    profiler: Profiler,
    title: String,
    /// The project, whose functions are the ones that count.
    root: PathBuf,
    /// When its files were saved. Later changes don't fit what was found.
    saved: SystemTime,
    cells: Option<OfCells>,
}

struct OfCells {
    plan: Cells,
    paths: Vec<PathBuf>,
}

impl Measuring {
    /// Forgets the last run of this program. The variables are for its start.
    pub fn start(
        profiler: Profiler,
        title: &str,
        root: &Path,
        saved: SystemTime,
    ) -> Result<(Self, Vec<(String, String)>), String> {
        let variables = profiler
            .start()
            .map_err(|error| t!("What the last run left can't be removed: {error}", error))?;
        let measuring = Self {
            profiler,
            title: title.to_owned(),
            root: root.to_owned(),
            saved,
            cells: None,
        };
        Ok((measuring, variables))
    }

    pub fn with_cells(mut self, notebook: &Path, plan: Cells) -> Self {
        let paths = plan.paths(notebook);
        self.cells = Some(OfCells { plan, paths });
        self
    }

    fn step_named(&self, path: &Path) -> Option<usize> {
        let cells = self.cells.as_ref()?;
        cells.plan.step_of(path.file_name()?.to_str()?)
    }

    /// Finds the names and lines of everything that ran, which takes a moment.
    fn read(&self) -> io::Result<Run> {
        // A compiler can know the project by another name, such as /private/tmp on a Mac.
        let real = self.root.canonicalize().unwrap_or(self.root.clone());
        let is_own = |path: &Path| {
            let is_ours =
                |path: PathBuf| !is_of_others(&path, &self.root) && !places::is_ours(&path);
            self.step_named(path).is_some() || self.place(path, &real).is_some_and(is_ours)
        };
        let mut run = Run {
            is_of_memory: self.profiler.what == What::Memory,
            ..Run::default()
        };
        let found = |view, total, profile: Option<Profile>| Found {
            view,
            total,
            profile: profile.map(|profile| self.with_sources(profile, &real)),
        };
        match self.profiler.read(&is_own)? {
            Some(Read::Time(profile)) => {
                run.is_full = profile.is_full;
                run.answers = vec![found(View::Time, profile.root.total, Some(profile))];
            }
            Some(Read::Memory(memory)) => {
                run.answers = vec![
                    found(View::Peak, memory.peak.bytes, memory.peak.profile),
                    found(View::Left, memory.left.bytes, memory.left.profile),
                    found(View::All, memory.all.bytes, memory.all.profile),
                    found(View::Often, memory.all.blocks, memory.often),
                ];
                (run.curve, run.lasted) = (memory.curve, memory.lasted);
                run.is_full = memory.is_full;
            }
            None => {}
        }
        Ok(run)
    }

    /// Where a file of the project is, by the name that people know. `real` is the folder
    /// of the project without links.
    fn place(&self, path: &Path, real: &Path) -> Option<PathBuf> {
        let inside = path.strip_prefix(&self.root).or(path.strip_prefix(real));
        Some(self.root.join(inside.ok()?))
    }

    /// Takes the lines out of it, and adds the texts that they are from.
    fn with_sources(&self, mut profile: Profile, real: &Path) -> (Profile, Vec<Source>) {
        let known = |path: &Path| match (&self.cells, self.step_named(path)) {
            (Some(cells), Some(step)) => cells.paths[step].clone(),
            _ => self.place(path, real).unwrap_or(path.to_owned()),
        };
        for function in &mut profile.functions {
            if let Some((path, _)) = &mut function.place {
                *path = known(path);
            }
        }
        let lines = std::mem::take(&mut profile.lines).into_iter();
        let sources = lines.map(|(path, lines)| {
            let step = self.step_named(&path);
            let step = self.cells.as_ref().zip(step);
            let step = step.map(|(cells, step)| &cells.plan.steps[step]);
            let path = known(&path);
            let text = match step {
                Some(step) => Some(Rope::from(step.source.as_str())),
                None => self.text_of(&path),
            };
            Source {
                cell: step.map(|step| step.cell),
                path,
                lines,
                text,
            }
        });
        let sources = sources.collect();
        (profile, sources)
    }

    /// Nothing if someone changed it since the program was built.
    fn text_of(&self, path: &Path) -> Option<Rope> {
        let changed = fs::metadata(path).and_then(|about| about.modified());
        let decoded = changed
            .is_ok_and(|changed| changed <= self.saved)
            .then(|| text::decode(&fs::read(path).ok()?))??;
        Some(Rope::from(decoded.source.as_str()))
    }
}

impl Workbench {
    /// Remembers what to read once the program in this terminal or notebook has ended.
    pub(super) fn measure(&mut self, runs_in: EntityId, measuring: Measuring) {
        self.measuring = Some((runs_in, measuring));
    }

    pub(super) fn forget_profile(&mut self, cx: &mut Context<Self>) {
        self.measured.update(cx, |measured, cx| measured.clear(cx));
    }

    /// A program has ended in this terminal or notebook.
    pub(super) fn read_measured(&mut self, ran_in: EntityId, cx: &mut Context<Self>) {
        let measuring = self.measuring.take_if(|(place, _)| *place == ran_in);
        let Some((_, measuring)) = measuring else {
            return;
        };
        // Both write after the lines.
        self.forget_coverage(cx);
        self.forget_profile(cx);
        let work = cx.background_executor().spawn(async move {
            let read = measuring.read();
            (read, measuring)
        });
        let main = self.window;
        cx.spawn(async move |this, cx| {
            let (read, measuring) = work.await;
            let _ = main.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    let read = match read {
                        Ok(read) => read,
                        Err(error) => {
                            let problem =
                                t!("What the profiler found can't be read: {error}", error);
                            return failed(problem, window, cx);
                        }
                    };
                    this.measured.update(cx, |measured, cx| {
                        measured.show(read, measuring.title, measuring.root, cx);
                    });
                    // Someone may have typed meanwhile.
                    for document in this.documents() {
                        this.move_profile(&document, cx);
                    }
                    this.show_panel(Panel::Profiler, cx);
                });
            });
        })
        .detach();
    }

    /// Moves the marks with the lines of a document.
    pub(super) fn move_profile(
        &self,
        document: &Entity<crate::document::Document>,
        cx: &mut Context<Self>,
    ) {
        if self.measured.read(cx).is_empty() {
            return;
        }
        let texts = texts_of(document, cx);
        self.measured.update(cx, |measured, cx| {
            if let Some((notebook, names)) = &texts.cells {
                measured.follow_cells(notebook, names);
            }
            for (path, text) in &texts.texts {
                measured.follow(path, text, cx);
            }
        });
    }

    pub(super) fn on_measured(
        &mut self,
        _: &Entity<Measured>,
        event: &MeasuredEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let MeasuredEvent::Open(path, line) = event;
        self.go_to_place(path, *line, 1, window, cx);
    }
}

/// The code of an open file, or of all cells of a notebook with their names.
pub(super) struct Texts {
    pub cells: Option<(PathBuf, Vec<(u64, String)>)>,
    pub texts: Vec<(PathBuf, Rope)>,
}

pub(super) fn texts_of(document: &Entity<crate::document::Document>, cx: &App) -> Texts {
    let document = document.read(cx);
    let path = document.path.clone();
    if let Some(view) = document.notebook() {
        let view = view.read(cx);
        let names = view.names();
        let texts = names.iter().enumerate().filter_map(|(index, (_, name))| {
            let text = view.cell_text(index, cx)?;
            Some((path.join(name), text))
        });
        return Texts {
            texts: texts.collect(),
            cells: Some((path, names)),
        };
    }
    let editor = document.editor();
    let text = editor.map(|editor| (path, editor.read(cx).text().clone()));
    Texts {
        cells: None,
        texts: text.into_iter().collect(),
    }
}
