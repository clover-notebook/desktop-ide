//! Remembers the memory of the program at each stop, so that people can go back to it.
//! For a whole run, the debugger goes from line to line by itself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use clover_cells::plan::OUTSIDE_OF_CELLS;
use clover_debug::drawn::{self, Moment, Watcher};
use clover_debug::session::{Go, Session, Stop};
use clover_debug::values::Frame;
use gpui_kit::Context;

use super::{Debugger, DebuggerEvent, State, has_text};
use crate::notebook::cell_of;

/// A program that goes on after so many steps isn't recorded further.
pub const MOST_STEPS: usize = 1500;
/// All values of all steps, which need memory.
const MOST_VALUES: usize = 400_000;
/// Functions to look through for those of the project.
const MOST_FRAMES: usize = 60;
/// The window shows new steps this often while a run is recorded.
const PAUSE: Duration = Duration::from_millis(120);

/// One line that the program was about to run.
#[derive(Clone)]
pub struct Step {
    pub moment: Rc<Moment>,
    pub file: PathBuf,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Progress {
    /// Stops are added one by one, when someone goes on.
    #[default]
    ByHand,
    /// The debugger goes from line to line.
    Going,
    /// The whole run is there.
    Whole,
    /// There was no room for more.
    Full,
    /// It ended early, by a crash or because someone stopped it.
    Broken,
}

/// The texts of the source files, as they were when the program was built.
type Texts = Rc<RefCell<HashMap<PathBuf, Vec<String>>>>;

#[derive(Default)]
pub struct Recording {
    pub steps: Vec<Step>,
    pub progress: Progress,
    values: usize,
    watcher: Option<Watcher>,
    texts: Texts,
    /// The step whose line is marked in the code.
    marked: Option<usize>,
    shown: Option<Instant>,
}

impl Recording {
    pub fn new(records: bool, texts: HashMap<PathBuf, Vec<String>>) -> Self {
        Self {
            progress: match records {
                true => Progress::Going,
                false => Progress::ByHand,
            },
            texts: Rc::new(RefCell::new(texts)),
            ..Self::default()
        }
    }

    pub fn is_going(&self) -> bool {
        self.progress == Progress::Going
    }

    /// The code of a step.
    pub fn code(&self, step: &Step) -> Option<String> {
        code(&self.texts, &step.file, step.line)
    }

    fn add(&mut self, step: Step) {
        let is_same = self.steps.last().is_some_and(|last| {
            (last.line, &last.file) == (step.line, &step.file) && last.moment == step.moment
        });
        // After a function gave back its result, the program is in the same line again.
        if is_same {
            return;
        }
        step.moment.each(&mut |_| self.values += 1);
        self.steps.push(step);
    }

    fn is_full(&self) -> bool {
        self.steps.len() >= MOST_STEPS || self.values > MOST_VALUES
    }
}

fn code(texts: &Texts, file: &Path, line: u32) -> Option<String> {
    let mut texts = texts.borrow_mut();
    let lines = texts.entry(file.to_owned()).or_insert_with(|| {
        let text = std::fs::read(file).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        text.lines().map(str::to_owned).collect()
    });
    lines.get((line as usize).checked_sub(1)?).cloned()
}

/// The functions of the project, the running one first, and whether the program is in
/// one of them now.
fn own_frames(frames: &[Frame], folder: &Path) -> (Vec<Frame>, bool) {
    let is_own = |frame: &Frame| {
        frame.place().is_some_and(|(file, _)| {
            cell_of(file).is_some() || file.starts_with(folder) && has_text(file)
        })
    };
    let is_here = frames.first().is_some_and(is_own);
    let own = frames.iter().filter(|frame| is_own(frame)).cloned();
    (own.collect(), is_here)
}

/// What is needed to look, without the debugger of the app.
struct Looking {
    session: Rc<Session>,
    folder: PathBuf,
    order: Rc<[PathBuf]>,
    texts: Texts,
    watcher: Option<Watcher>,
}

impl Looking {
    /// The step, and how the program should go on to the next one.
    async fn look(&mut self, thread: i64) -> (Option<Step>, Go) {
        if self.watcher.is_none() {
            drawn::prepare(&self.session).await;
        }
        let watcher = self.watcher.get_or_insert_default();
        let frames = self.session.frames(thread, MOST_FRAMES).get().await;
        let frames = frames.map(|answer| answer.stack_frames).unwrap_or_default();
        let (own, is_here) = own_frames(&frames, &self.folder);
        let Some((file, line)) = own.first().and_then(Frame::place) else {
            // The program left its last function.
            return (None, Go::On);
        };
        let (file, line) = (file.to_owned(), line);
        let project = drawn::Project {
            code: &|file, line| code(&self.texts, file, line),
            order: &self.order,
            hidden: OUTSIDE_OF_CELLS,
        };
        let moment = watcher.look(&self.session, &own, &project).await;
        let step = Step {
            moment: Rc::new(moment),
            file,
            line,
        };
        // Code of a library, such as a template of C++, is left again.
        match is_here {
            true => (Some(step), Go::Into),
            false => (Some(step), Go::Out),
        }
    }
}

impl Debugger {
    /// The next start records the whole run.
    pub fn record_next(&mut self, on: bool) {
        self.records_next = on;
    }

    /// Changes with each program.
    pub fn starts(&self) -> u64 {
        self.starts
    }

    pub fn records_next(&self) -> bool {
        self.records_next
    }

    pub fn draws(&self) -> bool {
        self.draws
    }

    pub fn recording(&self) -> &Recording {
        &self.recording
    }

    /// Whether someone sees the drawing. Without that, a stop needs less time.
    pub fn set_drawing(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.draws == on {
            return;
        }
        self.draws = on;
        if !on {
            self.mark_step(None, cx);
        } else if self.is_stopped() {
            self.draw_stop(false, cx);
        }
    }

    fn looking(&mut self) -> Option<Looking> {
        Some(Looking {
            session: self.run.as_ref()?.session.clone(),
            folder: self.folder.clone(),
            order: self.cells.order.clone(),
            texts: self.recording.texts.clone(),
            watcher: self.recording.watcher.take(),
        })
    }

    /// Takes this stop as a step of the recording, and goes on. `false` if someone
    /// should see it, because the program can't or shouldn't go on.
    pub(super) fn record(&mut self, stop: &Stop, cx: &mut Context<Self>) -> bool {
        if stop.is_crash() || stop.reason == "pause" {
            self.recording.progress = Progress::Broken;
            return false;
        }
        let Some(mut looking) = self.looking() else {
            return false;
        };
        let thread = stop.thread_id.unwrap_or_default();
        let work = cx.spawn(async move |this, cx| {
            let (step, how) = looking.look(thread).await;
            let _ = this.update(cx, |this, cx| {
                this.recording.watcher = looking.watcher.take();
                // On the way out of a library there is nothing new to see.
                if let Some(step) = step.filter(|_| how == Go::Into) {
                    this.recording.add(step);
                }
                let how = match this.recording.is_full() {
                    true => {
                        this.recording.progress = Progress::Full;
                        Go::On
                    }
                    false => how,
                };
                this.go_on_recording(how, thread, cx);
            });
        });
        if let Some(run) = &mut self.run {
            run.looking = Some(work);
        }
        true
    }

    fn go_on_recording(&mut self, how: Go, thread: i64, cx: &mut Context<Self>) {
        let Some(run) = &self.run else { return };
        drop(run.session.go(how, thread));
        let recording = &mut self.recording;
        let is_due = recording.shown.is_none_or(|last| last.elapsed() > PAUSE);
        if is_due || !recording.is_going() {
            recording.shown = Some(Instant::now());
            cx.notify();
        }
    }

    /// Adds the stop that someone sees. `again` if something changed there since.
    pub(super) fn draw_stop(&mut self, again: bool, cx: &mut Context<Self>) {
        let Some(thread) = self.picture().map(|picture| picture.thread) else {
            return;
        };
        let Some(mut looking) = self.looking() else {
            return;
        };
        let number = self.starts;
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let (step, _) = looking.look(thread).await;
            let _ = this.update(cx, |this, cx| {
                if this.starts != number {
                    return;
                }
                let recording = &mut this.recording;
                recording.watcher = looking.watcher.take();
                if again {
                    recording.steps.pop();
                }
                if recording.steps.len() >= MOST_STEPS {
                    recording.steps.remove(0);
                }
                if let Some(step) = step {
                    recording.add(step);
                }
                cx.notify();
            });
        }));
    }

    /// The program ended.
    pub(super) fn end_recording(&mut self) {
        let recording = &mut self.recording;
        if recording.is_going() {
            recording.progress = Progress::Whole;
        }
        recording.watcher = None;
        self.drawing = None;
    }

    /// Someone doesn't want to wait for the rest.
    pub fn stop_recording(&mut self) {
        if self.recording.is_going() {
            self.recording.progress = Progress::Broken;
        }
    }

    /// Marks the line of a step in the code, or none.
    pub fn mark_step(&mut self, step: Option<usize>, cx: &mut Context<Self>) {
        // Where the program stands is marked anyway.
        let is_last = step.is_some_and(|step| step + 1 == self.recording.steps.len());
        let step = step.filter(|_| !(is_last && self.state() == Some(State::Stopped)));
        if self.recording.marked == step {
            return;
        }
        self.recording.marked = step;
        if let Some(step) = step.and_then(|step| self.recording.steps.get(step)) {
            cx.emit(DebuggerEvent::Mark(step.file.clone(), step.line));
        }
        cx.notify();
    }

    pub(super) fn marked(&self) -> Option<(&Path, u32)> {
        let step = self.recording.steps.get(self.recording.marked?)?;
        Some((step.file.as_path(), step.line))
    }

    /// The lines of this file may no longer be those of the recording.
    pub(super) fn recorded_text_changed(&mut self, file: &Path) {
        if self.marked().is_some_and(|(marked, _)| marked == file) {
            self.recording.marked = None;
        }
    }
}
