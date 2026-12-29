//! What happens in a notebook while its cells run.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clover_cells::file::{Kind, Mode, Output, is_notebook};
use clover_cells::media::Picture;
use clover_cells::plan::{Plan, Step, Which};
use clover_cells::recorder::Drawn;
use clover_cells::run::{self, Event, Running};
use clover_cells::session::{self, Session};
use clover_cells::{charts, media};
use clover_run::ending::Ending;
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::options::Options;
use clover_words::t;
use gpui_kit::component::input::EditorState;
use gpui_kit::{prelude::*, *};

use crate::debug_marks;

use super::chart_view::ChartView;
use super::media_view::{PictureView, SoundView};
use super::{Cell, Drawings, NotebookView};

/// A quick program is over before a field for its input would be of use.
const INPUT_AFTER: Duration = Duration::from_millis(350);

/// One run, from building its program to the end of its last cell.
pub struct Run {
    steps: Vec<Step>,
    replayed: usize,
    quiet_end: bool,
    /// `None` while the compiler works.
    program: Option<Running>,
    began: Instant,
    /// The step that runs now.
    step: Option<usize>,
    /// The cells whose output is from this run.
    begun: Vec<u64>,
    /// The program runs for so long that it may be waiting for input.
    pub(super) takes_input: bool,
    /// Someone works in the notebook meanwhile, so the keyboard stays there.
    pub(super) is_busy_elsewhere: bool,
    /// The last cell that got the keyboard for its input.
    asked: Option<u64>,
}

impl Run {
    /// The cell whose output comes now.
    fn cell(&self) -> Option<u64> {
        let step = self.step.unwrap_or(self.replayed);
        let step = step.min(self.steps.len().checked_sub(1)?);
        Some(self.steps[step].cell)
    }
}

/// The name of a cell in the messages of the compiler.
pub fn cell_name(index: usize, is_cpp: bool) -> String {
    let extension = if is_cpp { "cpp" } else { "c" };
    format!("cell-{}.{extension}", index + 1)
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

/// Whether code seems to read what people type. A guess: only the program knows.
fn reads_input(source: &str) -> bool {
    const NAMES: [&str; 9] = [
        "scanf", "getchar", "fgets", "fgetc", "getc", "getline", "gets_s", "stdin", "cin",
    ];
    source
        .split(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
        .any(|word| NAMES.contains(&word))
}

/// The notebook and the place of the cell that such a path names.
pub fn cell_of(path: &Path) -> Option<(&Path, usize)> {
    let notebook = path.parent().filter(|path| is_notebook(path))?;
    let number = cell_number(&path.file_name()?.to_string_lossy())?;
    Some((notebook, number.checked_sub(1)?))
}

/// The number of a cell in such a name.
pub fn cell_number(name: &str) -> Option<usize> {
    let number = name.strip_prefix("cell-")?;
    let (number, extension) = number.split_once('.')?;
    matches!(extension, "c" | "cpp" | "md").then_some(())?;
    number.parse().ok()
}

impl NotebookView {
    pub fn is_busy(&self) -> bool {
        self.run.is_some()
    }

    pub fn is_running(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.program.is_some())
    }

    /// The program for these cells, and the C file that goes with it.
    pub fn plan(&self, which: Which, cx: &App) -> Result<(Plan, String), String> {
        let cells: Vec<_> = self.cells.iter().map(|cell| cell.step(cx)).collect();
        let past = &self.session;
        let plan = Plan::new(&cells, which, self.mode(), &past.steps, self.is_cpp)?;
        let support = if plan.replayed > 0 {
            past.support(plan.replayed)
        } else {
            Session::default().support(0)
        };
        Ok((plan, support))
    }

    /// What the cells that run again get as input, and what the clocks said then.
    pub fn past(&self, plan: &Plan) -> (Vec<u8>, Vec<i64>) {
        if plan.replayed > 0 {
            (self.session.input.clone(), self.session.times.clone())
        } else {
            (Vec::new(), Vec::new())
        }
    }

    /// The compiler starts to work on it.
    pub fn begin(&mut self, plan: &Plan, cx: &mut Context<Self>) {
        self.run = Some(Run {
            steps: plan.steps.clone(),
            replayed: plan.replayed,
            quiet_end: plan.quiet_end,
            program: None,
            began: Instant::now(),
            step: None,
            begun: Vec::new(),
            takes_input: false,
            is_busy_elsewhere: false,
            asked: None,
        });
        self.is_code_changed = false;
        cx.notify();
    }

    /// It was only a build, or it can't start.
    pub fn give_up(&mut self, cx: &mut Context<Self>) {
        self.run = None;
        cx.notify();
    }

    /// What all cells wrote, one after the other.
    pub fn all_output(&self) -> String {
        let outputs = self.cells.iter().filter_map(|cell| cell.output.as_ref());
        let texts: Vec<_> = outputs.map(|output| output.text.as_str()).collect();
        texts.join("\n")
    }

    /// Adds what the checks found to the cell that it is about.
    pub fn found(&mut self, problems: &[Diagnostic], cx: &mut Context<Self>) {
        let mistakes = problems.iter();
        for problem in mistakes.filter(|problem| problem.severity == Severity::Error) {
            let name = problem.file.file_name().unwrap_or_default();
            let number = cell_number(&name.to_string_lossy());
            let index = number.and_then(|number| number.checked_sub(1));
            let Some(cell) = index.and_then(|index| self.cells.get_mut(index)) else {
                continue;
            };
            let mut output = cell.output.clone().unwrap_or_default();
            if !output.text.is_empty() && !output.text.ends_with('\n') {
                output.text.push('\n');
            }
            output.text += &t!(
                "Line {line}: {message}\n",
                line = problem.line,
                message = problem.message
            );
            output.error = true;
            cell.set_output(Some(output));
        }
        cx.notify();
    }

    /// Shows what the compiler said at the cell it is about.
    pub fn failed(
        &mut self,
        problems: &[Diagnostic],
        details: &str,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let run = self.run.take()?;
        let errors: Vec<_> = problems
            .iter()
            .filter(|problem| problem.severity == Severity::Error)
            .collect();
        let named = errors.iter().find_map(|problem| {
            let name = problem.file.file_name()?.to_str()?;
            cell_number(name)?.checked_sub(1)
        });
        let ran = self.index_of(run.steps.last()?.cell);
        let index = named.or(ran).filter(|&index| index < self.cells.len())?;
        let mut text: String = errors
            .iter()
            .map(|problem| match problem.file.file_name() {
                Some(name) if problem.line > 0 => {
                    let name = name.to_string_lossy();
                    let (line, message) = (problem.line, &problem.message);
                    let words = match cell_number(&name) {
                        Some(number) if number == index + 1 => {
                            t!("Line {line}: {message}", line, message)
                        }
                        Some(number) => {
                            t!(
                                "Cell {number}, line {line}: {message}",
                                number,
                                line,
                                message
                            )
                        }
                        None => t!("{name}, line {line}: {message}", name, line, message),
                    };
                    words + "\n"
                }
                _ => format!("{}\n", problem.message),
            })
            .collect();
        if errors.is_empty() {
            text.push_str(details);
        }
        self.cells[index].set_output(Some(Output {
            text,
            error: true,
            ..Output::default()
        }));
        self.cells[index].is_fresh = true;
        self.has_other_text(cx);
        Some(())
    }

    /// The program runs now.
    pub fn launched(&mut self, program: Running, cx: &mut Context<Self>) {
        let Some(run) = &mut self.run else { return };
        run.program = Some(program);
        run.began = Instant::now();
        if self.mode() == Mode::TopToBottom {
            // Results of another run don't fit to those that come now.
            self.cells.iter_mut().for_each(Cell::mark_stale);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INPUT_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(run) = &mut this.run
                    && run.program.is_some()
                    && run.began.elapsed() >= INPUT_AFTER
                {
                    run.takes_input = true;
                    this.ask(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn stop(&self) {
        if let Some(program) = self.run.as_ref().and_then(|run| run.program.as_ref()) {
            program.stop();
        }
    }

    pub(super) fn send_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.input.read(cx).value().to_string();
        let Some(program) = self.run.as_ref().and_then(|run| run.program.as_ref()) else {
            return;
        };
        program.send(&line);
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        // As in a terminal, what was typed stands beside the question.
        self.add_text(&format!("{line}\n"), cx);
        cx.notify();
    }

    pub(super) fn end_input(&mut self, cx: &mut Context<Self>) {
        if let Some(program) = self.run.as_ref().and_then(|run| run.program.as_ref()) {
            program.end_input();
        }
        cx.notify();
    }

    /// The cell that `step` belongs to, unless it was changed or removed since the
    /// run began. Then the result isn't its own anymore.
    fn cell_of(&mut self, id: u64, cx: &App) -> Option<&mut Cell> {
        let run = self.run.as_ref()?;
        let step = run.steps.iter().rev().find(|step| step.cell == id)?;
        let index = self.index_of(id)?;
        let cell = &self.cells[index];
        let same = cell.kind == step.kind && cell.source(cx) == step.source;
        same.then_some(&mut self.cells[index])
    }

    fn output(&mut self, cx: &App) -> Option<&mut Output> {
        Some(self.running_cell(cx)?.output.get_or_insert_default())
    }

    /// The cell that runs now. Its output is empty when it begins.
    fn running_cell(&mut self, cx: &App) -> Option<&mut Cell> {
        let run = self.run.as_mut()?;
        let id = run.cell()?;
        let begins = !run.begun.contains(&id);
        if begins {
            run.begun.push(id);
        }
        let cell = self.cell_of(id, cx)?;
        if begins {
            // Its text can stay in the same editor.
            let shown = cell.shown.take();
            cell.set_output(None);
            cell.shown = shown;
            cell.is_fresh = true;
        }
        cell.output.get_or_insert_default();
        Some(cell)
    }

    /// Where the notebook is, for what people save from it.
    pub(super) fn folder(&self) -> Arc<Path> {
        self.path.parent().unwrap_or(Path::new("")).into()
    }

    /// Takes what the program did since the last time.
    pub fn take(&mut self, events: Vec<Event>, cx: &mut Context<Self>) {
        for event in events {
            match event {
                Event::Step(step) => {
                    if let Some(run) = &mut self.run {
                        run.step = Some(step);
                    }
                    self.output(cx);
                    self.ask(cx);
                }
                Event::Text(text) => self.add_text(&text, cx),
                Event::TooMuch => {
                    let most = run::MOST_TEXT / 1024 / 1024;
                    self.add_text(
                        &t!(
                            "\n[More than {most} MB of text. The rest isn't shown.]\n",
                            most
                        ),
                        cx,
                    );
                }
                Event::Drawn(drawn) => {
                    if let Some(cell) = self.running_cell(cx) {
                        cell.add_charts(drawn);
                    }
                }
                Event::Picture(picture) => {
                    let folder = self.folder();
                    if let Some(cell) = self.running_cell(cx) {
                        cell.add_picture(picture, folder, cx);
                    }
                }
                Event::Sound(sound) => {
                    let folder = self.folder();
                    if let Some(cell) = self.running_cell(cx) {
                        cell.sounds
                            .push(cx.new(|cx| SoundView::new(sound, folder, cx)));
                    }
                }
                Event::Ended(ending) => self.ended(ending, cx),
            }
        }
        self.has_other_text(cx);
    }

    fn add_text(&mut self, text: &str, cx: &App) {
        if let Some(output) = self.output(cx) {
            output.text.push_str(text);
        }
    }

    fn ended(&mut self, ending: run::Ending, cx: &mut Context<Self>) {
        let mode = self.mode();
        if !ending.is_complete
            && let Some(output) = self.output(cx)
        {
            if !output.text.is_empty() && !output.text.ends_with('\n') {
                output.text.push('\n');
            }
            output.text.push_str(&explain(&ending, mode));
            output.error = !ending.stopped || ending.refused.is_some();
        }
        let Some(run) = self.run.take() else { return };
        // A cell that shows nothing has no output.
        for cell in &mut self.cells {
            let is_empty = cell.output == Some(Output::default()) && cell.sounds.is_empty();
            if is_empty && run.begun.contains(&cell.id) {
                cell.output = None;
            }
        }
        if !ending.is_complete {
            return;
        }
        // What ran as a whole program has destroyed its objects, so no cell can go on
        // from there.
        if run.quiet_end {
            self.session = Session {
                steps: run.steps,
                input: ending.input,
                times: ending.times,
            };
        } else {
            self.last_run = run.steps;
        }
    }

    /// The number of the last run of a cell, as long as its code is still the same.
    pub(super) fn number(&self, index: usize, cx: &App) -> Option<usize> {
        let steps = match self.mode() {
            Mode::Free => &self.session.steps,
            Mode::TopToBottom => {
                let mut cells = self.cells[..=index]
                    .iter()
                    .filter(|cell| cell.kind.runs())
                    .zip(&self.last_run);
                if !cells.all(|(cell, step)| cell.step(cx) == *step) {
                    return None;
                }
                &self.last_run
            }
        };
        let cell = &self.cells[index];
        let last = steps.iter().rposition(|step| step.cell == cell.id)?;
        let is_same = steps[last].kind == cell.kind && steps[last].source == cell.source(cx);
        is_same.then_some(last + 1)
    }

    pub(super) fn has_session(&self) -> bool {
        !self.session.steps.is_empty() || !self.last_run.is_empty()
    }

    /// Whether this cell runs now, or still waits for its turn.
    pub(super) fn is_waiting(&self, id: u64) -> bool {
        self.run.as_ref().is_some_and(|run| {
            let next = run.step.unwrap_or(run.replayed);
            run.steps.iter().skip(next).any(|step| step.cell == id)
        })
    }

    /// The debugger let the program go on, which can ask for input now. Until then the
    /// keyboard was where the program stood.
    pub fn goes_on(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.run {
            run.asked = None;
            run.is_busy_elsewhere = false;
        }
        self.ask(cx);
    }

    /// Shows the cell that probably waits for input and gives it the keyboard, unless
    /// someone is typing elsewhere.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.asks_in(cx) else { return };
        let Some(run) = &mut self.run else { return };
        let reads = run.steps.iter().any(|step| {
            let counts = step.cell == id || step.kind == Kind::Declarations;
            counts && reads_input(&step.source)
        });
        if !reads || run.is_busy_elsewhere || run.asked == Some(id) {
            return;
        }
        run.asked = Some(id);
        self.wants_input = true;
        self.active = id;
        self.reveal(id);
        cx.notify();
    }

    /// The cell that runs now, if the program may be waiting for someone to type.
    pub(super) fn asks_in(&self, cx: &App) -> Option<u64> {
        if debug_marks::is_paused(cx) {
            return None;
        }
        let run = self.run.as_ref().filter(|run| run.takes_input)?;
        run.cell()
    }

    /// The output of a cell as text that people can select, brought up to date.
    pub(super) fn show_output(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<EditorState>> {
        let runs = self.asks_in(cx) == Some(self.cells[index].id);
        let cell = &mut self.cells[index];
        let output = cell.output.as_ref()?;
        let text = clover_cells::shown::shown(&output.text);
        let text = text.strip_suffix('\n').unwrap_or(&text);
        if text.is_empty() {
            cell.shown = None;
            return None;
        }
        if let Some(shown) = &cell.shown {
            let is_same = *shown.read(cx).text() == *text;
            if !is_same {
                let text = text.to_owned();
                shown.update(cx, |shown, cx| {
                    // Someone who clicked elsewhere is reading there.
                    let follows = shown.cursor() == shown.text().len();
                    let end = text.len();
                    shown.set_value(text, window, cx);
                    if runs || follows {
                        // The news of a long output are at its end.
                        shown.set_selected_range(end..end, cx);
                    }
                });
            }
            return Some(shown.clone());
        }
        let text = text.to_owned();
        let shown = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("text")
                .line_number(false)
                .soft_wrap(true)
                .indent_guides(false)
                .folding(false)
                .active_line_only_when_focused(true)
                .scroll_beyond_last_line(Some(0))
                .default_value(text)
        });
        cell.shown = Some(shown.clone());
        Some(shown)
    }
}

impl Cell {
    fn add_charts(&mut self, drawn: Drawn) {
        let output = self.output.get_or_insert_default();
        // A cell can run twice in one run of the notebook.
        if let serde_json::Value::Array(series) = charts::lines_to_value(&drawn.series) {
            output.series.extend(series);
        }
        let more = drawn.charts.iter().map(charts::Chart::to_value);
        add_to_list(&mut output.charts, more);
        self.drawings = None;
    }

    fn add_picture(&mut self, picture: Picture, folder: Arc<Path>, cx: &mut App) {
        let output = self.output.get_or_insert_default();
        add_to_list(&mut output.pictures, [picture.to_value()]);
        // Those before it stay as they are, so that nothing flickers.
        if let Some(drawings) = &mut self.drawings {
            let picture = cx.new(|cx| PictureView::new(picture, folder, cx));
            drawings.pictures.push(picture);
        }
    }

    /// Its charts and pictures. They are made once, and again only when they change.
    pub(super) fn drawings(&mut self, folder: &Arc<Path>, cx: &mut App) -> Drawings {
        let Some(output) = &self.output else {
            return Drawings::default();
        };
        let make = || {
            let charts = charts::read(output).into_iter();
            let pictures = media::read(output).into_iter();
            Drawings {
                charts: charts
                    .map(|chart| cx.new(|cx| ChartView::new(Arc::new(chart), folder, false, cx)))
                    .collect(),
                pictures: pictures
                    .map(|picture| cx.new(|cx| PictureView::new(picture, folder.clone(), cx)))
                    .collect(),
            }
        };
        self.drawings.get_or_insert_with(make).clone()
    }
}

fn add_to_list(
    list: &mut Option<serde_json::Value>,
    more: impl IntoIterator<Item = serde_json::Value>,
) {
    let mut more = more.into_iter().peekable();
    if more.peek().is_none() {
        return;
    }
    let list = list.get_or_insert_with(|| serde_json::json!([]));
    if let Some(list) = list.as_array_mut() {
        list.extend(more);
    }
}

/// Why the program ended before its last cell did.
fn explain(ending: &run::Ending, mode: Mode) -> String {
    let after = match mode {
        Mode::Free => t(" The variables are as they were before."),
        Mode::TopToBottom => "",
    };
    if let Some(problem) = &ending.refused {
        return format!("{problem}{after}");
    }
    if ending.stopped {
        return t!("Stopped.{after}", after);
    }
    let ended = Ending::of(ending.code, ending.signal);
    if ended.is_success() {
        return t!(
            "The program ended before the end of the cell.{after}",
            after
        );
    }
    let reason = ended.reason().map(|reason| format!(" {reason}"));
    format!("{}.{}{after}", ended.title(), reason.unwrap_or_default())
}

/// Turns the messages of the compiler into ones about the cells. Those about cells
/// that ran before are left out, unless they are why the build failed.
pub fn messages(
    problems: Vec<Diagnostic>,
    plan: &Plan,
    notebook: &std::path::Path,
) -> Vec<Diagnostic> {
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
    use core::prelude::v1::test;
    use std::path::Path;

    use clover_cells::file::Kind;

    use super::*;

    #[test]
    fn finds_the_cell_in_a_name() {
        assert_eq!(cell_number(&cell_name(2, false)), Some(3));
        assert_eq!(cell_number(&cell_name(11, true)), Some(12));
        assert_eq!(cell_number("cell-3.h"), None);
        assert_eq!(cell_number("execution-3.c"), None);
    }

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

    #[test]
    fn says_why_it_ended() {
        let ending = run::Ending {
            is_complete: false,
            stopped: false,
            refused: None,
            code: Some(0),
            signal: None,
            input: Vec::new(),
            times: Vec::new(),
        };
        let words = explain(&ending, Mode::TopToBottom);
        assert_eq!(words, "The program ended before the end of the cell.");
        let crashed = run::Ending {
            code: None,
            signal: Some(11),
            ..ending
        };
        assert!(explain(&crashed, Mode::Free).starts_with("Crashed. It used memory"));
    }
}
