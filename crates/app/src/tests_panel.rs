//! The tests of the project and how they went. What starts them is in
//! `workbench/testing.rs`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clover_tests::find::Found;
use clover_tests::inputs;
use clover_tests::{Failure, Framework, Kind, Report, State, Test};
use clover_words::{plural, t};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u};
use crate::preferences::Do;
use crate::sides::Sides;
use crate::walk::Walk;
use crate::widgets::{
    column, command_button, file_icon, heading, hint, icon, icon_button, paragraph, quiet_button,
    row, text,
};
use clover_settings::commands::Command;
use clover_settings::themes::Color;

/// A test can write without end, and nobody reads more than this here.
const MOST_LINES: usize = 40;

pub enum TestsEvent {
    /// One test, or all of a file.
    Run(PathBuf, Option<Test>),
    Debug(PathBuf, Test),
    Open(PathBuf, u32),
    /// One more input for the program with this folder.
    AddInput(PathBuf),
    /// What the program printed for an input is right from now on.
    Accept(PathBuf, Test, String),
    /// Shows it beside what was expected.
    Compare(PathBuf, Test, String),
}

/// A test, by its file and its full name. Without a name, it is about the whole file.
type Key = (PathBuf, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Waiting,
    Running,
    Done(State),
}

impl Mark {
    fn sign(self, cx: &App) -> (&'static str, Color) {
        let look = look(cx);
        match self {
            Mark::Waiting => ("clock", look.hint),
            Mark::Running => ("circle-dot", look.accent),
            Mark::Done(State::Passed) => ("circle-check", look.accent),
            Mark::Done(State::Failed) => ("circle-x", look.bad),
            Mark::Done(State::Skipped) => ("circle-slash", look.muted),
        }
    }
}

#[derive(Clone, Debug)]
struct Outcome {
    mark: Mark,
    /// Several for a test that runs with several values.
    reports: Vec<Report>,
}

impl Outcome {
    fn new(mark: Mark) -> Self {
        Self {
            mark,
            reports: Vec::new(),
        }
    }

    fn time(&self) -> Option<Duration> {
        self.reports
            .iter()
            .filter_map(|report| report.time)
            .reduce(|a, b| a + b)
    }

    fn has_details(&self) -> bool {
        self.reports
            .iter()
            .any(|report| !report.failures.is_empty() || !report.output.is_empty())
    }

    fn add(&mut self, report: Report) {
        let worst = match (self.mark, report.state) {
            (Mark::Done(State::Failed), _) | (_, State::Failed) => State::Failed,
            (Mark::Done(State::Passed), _) | (_, State::Passed) => State::Passed,
            _ => State::Skipped,
        };
        self.mark = Mark::Done(worst);
        self.reports.push(report);
    }
}

#[derive(Clone)]
enum Row {
    File(usize),
    /// Its file, its name, and its place there if it is known.
    Test(usize, String, Option<usize>),
    Detail(Detail),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Detail {
    place: Option<(PathBuf, u32)>,
    words: String,
    is_output: bool,
}

#[derive(Default)]
pub struct TestsPanel {
    walk: Walk,
    root: Option<PathBuf>,
    files: Vec<(PathBuf, Found)>,
    /// They were looked for at least once.
    has_looked: bool,
    outcomes: HashMap<Key, Outcome>,
    /// Those that show the opposite of what is usual: a failed test shows its details, and
    /// so does an input without an expected output.
    turned: HashSet<Key>,
    rows: Vec<Row>,
    is_running: bool,
    /// How long the last run took.
    time: Option<String>,
}

impl EventEmitter<TestsEvent> for TestsPanel {}

impl TestsPanel {
    pub fn set_tests(
        &mut self,
        root: Option<PathBuf>,
        files: Vec<(PathBuf, Found)>,
        cx: &mut Context<Self>,
    ) {
        if self.root != root {
            self.outcomes.clear();
            self.turned.clear();
            self.time = None;
        }
        (self.root, self.files, self.has_looked) = (root, files, true);
        self.arrange(cx);
    }

    pub fn files(&self) -> &[(PathBuf, Found)] {
        &self.files
    }

    /// What failed the last time, file by file. A file that couldn't be built counts
    /// with all of its tests.
    pub fn failed(&self) -> Vec<(PathBuf, Vec<Test>)> {
        let failed = |path: &Path, name: String| {
            let outcome = self.outcomes.get(&(path.to_owned(), name));
            outcome.is_some_and(|outcome| outcome.mark == Mark::Done(State::Failed))
        };
        let files = self.files.iter().map(|(path, found)| {
            let is_broken = failed(path, String::new());
            let tests = found.tests.iter();
            let tests = tests.filter(|test| is_broken || failed(path, test.full_name()));
            (path.clone(), tests.cloned().collect::<Vec<_>>())
        });
        files.filter(|(_, tests)| !tests.is_empty()).collect()
    }

    pub fn started_all(&mut self, cx: &mut Context<Self>) {
        (self.is_running, self.time) = (true, None);
        cx.notify();
    }

    /// These will run. Without a choice, all tests of the file.
    pub fn wait_for(&mut self, file: &Path, chosen: Option<&[Test]>, cx: &mut Context<Self>) {
        let Some((_, found)) = self.files.iter().find(|(path, _)| path == file) else {
            return;
        };
        let names = match chosen {
            Some(chosen) => chosen.iter().map(Test::full_name).collect::<Vec<_>>(),
            None => {
                // Tests of a name that isn't in the code anymore go too.
                self.outcomes.retain(|(path, _), _| path != file);
                found.tests.iter().map(Test::full_name).collect()
            }
        };
        self.outcomes.remove(&(file.to_owned(), String::new()));
        for name in names {
            let key = (file.to_owned(), name);
            self.turned.remove(&key);
            self.outcomes.insert(key, Outcome::new(Mark::Waiting));
        }
        self.arrange(cx);
    }

    /// The test in the code that a program means, best in one of `files`.
    fn key_of(&self, files: &[PathBuf], reported: &str) -> Option<Key> {
        let named = |(path, found): &(PathBuf, Found)| {
            let is_plain = found.framework == Framework::Plain && reported.is_empty();
            let mut tests = found.tests.iter();
            let test = tests.find(|test| is_plain || test.is_called(reported))?;
            Some((path.clone(), test.full_name()))
        };
        let own = self.files.iter().filter(|(path, _)| files.contains(path));
        own.clone().find_map(named).or_else(|| {
            let is_plain = reported.is_empty();
            let mut others = self.files.iter().filter(|_| !is_plain);
            others.find_map(named)
        })
    }

    pub fn started(&mut self, files: &[PathBuf], reported: &str, cx: &mut Context<Self>) {
        if let Some(key) = self.key_of(files, reported) {
            let outcome = self
                .outcomes
                .entry(key)
                .or_insert(Outcome::new(Mark::Running));
            if outcome.mark == Mark::Waiting {
                outcome.mark = Mark::Running;
            }
            cx.notify();
        }
    }

    pub fn ended(&mut self, files: &[PathBuf], report: Report, cx: &mut Context<Self>) {
        let key = self.key_of(files, &report.name).or_else(|| {
            // Made by a macro of the project, for example.
            Some((files.first()?.clone(), report.name.clone()))
        });
        if let Some(key) = key {
            let outcome = self
                .outcomes
                .entry(key)
                .or_insert(Outcome::new(Mark::Running));
            outcome.add(report);
            self.arrange(cx);
        }
    }

    /// A program came to its end, or never started. `failures` are about all of it.
    pub fn finished(&mut self, files: &[PathBuf], failures: Vec<Failure>, cx: &mut Context<Self>) {
        self.outcomes.retain(|(path, _), outcome| {
            !files.contains(path) || matches!(outcome.mark, Mark::Done(_))
        });
        if let Some(first) = files.first().filter(|_| !failures.is_empty()) {
            let mut outcome = Outcome::new(Mark::Running);
            outcome.add(Report {
                name: String::new(),
                state: State::Failed,
                time: None,
                failures,
                output: String::new(),
                printed: None,
            });
            self.outcomes
                .insert((first.clone(), String::new()), outcome);
        }
        self.arrange(cx);
    }

    /// Whether anything of these files failed.
    pub fn has_failed(&self, files: &[PathBuf]) -> bool {
        self.outcomes.iter().any(|((path, _), outcome)| {
            files.contains(path) && outcome.mark == Mark::Done(State::Failed)
        })
    }

    pub fn ended_all(&mut self, time: Option<String>, cx: &mut Context<Self>) {
        (self.is_running, self.time) = (false, time);
        self.outcomes
            .retain(|_, outcome| matches!(outcome.mark, Mark::Done(_)));
        self.arrange(cx);
    }

    /// How many passed, failed and were skipped, and how many are still to come.
    fn count(&self) -> [usize; 4] {
        let mut counts = [0; 4];
        for outcome in self.outcomes.values() {
            counts[match outcome.mark {
                Mark::Done(State::Passed) => 0,
                Mark::Done(State::Failed) => 1,
                Mark::Done(State::Skipped) => 2,
                Mark::Waiting | Mark::Running => 3,
            }] += 1;
        }
        counts
    }

    fn is_open(&self, key: &Key) -> bool {
        let outcome = self.outcomes.get(key);
        let is_usual = outcome.is_some_and(|it| {
            // Someone still has to decide whether this output is right.
            let is_new = it.reports.iter().any(|report| report.printed.is_some());
            it.mark == Mark::Done(State::Failed) || is_new
        });
        is_usual ^ self.turned.contains(key)
    }

    /// The marks of a file with all of its tests, as one.
    fn mark_of_file(&self, path: &Path) -> Option<Mark> {
        let of_file = self.outcomes.iter().filter(|((file, _), _)| file == path);
        let marks: Vec<_> = of_file.map(|(_, outcome)| outcome.mark).collect();
        let order = [
            Mark::Running,
            Mark::Waiting,
            Mark::Done(State::Failed),
            Mark::Done(State::Passed),
            Mark::Done(State::Skipped),
        ];
        order.into_iter().find(|mark| marks.contains(mark))
    }

    /// Decides which rows there are.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let mut rows = Vec::new();
        for (at, (path, found)) in self.files.iter().enumerate() {
            rows.push(Row::File(at));
            let whole = (path.clone(), String::new());
            if let Some(outcome) = self.outcomes.get(&whole) {
                rows.extend(details(outcome, false).map(Row::Detail));
            }
            // A file is folded by turning it.
            if self.turned.contains(&whole) {
                continue;
            }
            let names: Vec<_> = found.tests.iter().map(Test::full_name).collect();
            let of_file = self.outcomes.keys().filter(|(file, _)| file == path);
            let mut others: Vec<_> = of_file
                .map(|(_, name)| name.clone())
                .filter(|name| !name.is_empty() && !names.contains(name))
                .collect();
            others.sort();
            let known = names.into_iter().enumerate();
            let known = known.map(|(place, name)| (name, Some(place)));
            for (name, place) in known.chain(others.into_iter().map(|name| (name, None))) {
                let key = (path.clone(), name.clone());
                rows.push(Row::Test(at, name, place));
                if let Some(outcome) = self.outcomes.get(&key).filter(|_| self.is_open(&key)) {
                    let is_one = place.is_none_or(|it| found.tests[it].kind == Kind::Single);
                    rows.extend(details(outcome, !is_one).map(Row::Detail));
                }
            }
        }
        self.rows = rows;
        cx.notify();
    }

    fn turn(&mut self, key: Key, cx: &mut Context<Self>) {
        if !self.turned.remove(&key) {
            self.turned.insert(key);
        }
        self.arrange(cx);
    }

    fn sign(&self, mark: Option<Mark>, cx: &App) -> Svg {
        let (name, color) = match mark {
            None => ("dot", look(cx).hint),
            Some(mark) => mark.sign(cx),
        };
        icon(name, 14., color)
    }

    /// The icon that says how a test went, once it was started.
    pub fn sign_of(&self, file: &Path, name: &str, cx: &App) -> Option<(&'static str, Color)> {
        let outcome = self.outcomes.get(&(file.to_owned(), name.to_owned()));
        outcome.map(|outcome| outcome.mark.sign(cx))
    }

    fn render_row(&self, index: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let base = row()
            .id(("test", index))
            .group("test")
            .relative()
            .h(u(26.))
            .w_full()
            .px(u(10.))
            .gap(u(6.))
            .overflow_hidden()
            .hover(move |style| style.bg(hover));
        // They only show under the pointer, so that names have all the room.
        let is_on = self.walk.is_on(index, window, cx);
        let buttons = || {
            row()
                .absolute()
                .end(u(6.))
                .gap(u(2.))
                .bg(c(look.side))
                .rounded(u(7.))
                .when(!is_on, |buttons| {
                    buttons
                        .invisible()
                        .group_hover("test", |style| style.visible())
                })
        };
        let can_run = !self.is_running;
        let stop = |button| self.walk.button(index, button);
        let line = match &self.rows[index] {
            Row::File(at) => {
                let (path, found) = &self.files[*at];
                let has_inputs = found.framework == Framework::Inputs;
                let source = inputs::source_of(path).filter(|_| has_inputs);
                let shown = source.as_ref().unwrap_or(path);
                let name = shown.file_name().unwrap_or_default().to_string_lossy();
                let folder = path.parent().zip(self.root.as_ref());
                let folder = folder
                    .and_then(|(folder, root)| folder.strip_prefix(root).ok())
                    .map(|folder| folder.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let folder = match has_inputs {
                    true => t("Inputs").to_owned(),
                    false => folder,
                };
                let more = has_inputs.then(|| {
                    let folder = path.clone();
                    icon_button(("add-input", index), "plus", t("Add an input"), cx)
                        .size(u(22.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(TestsEvent::AddInput(folder.clone()));
                        }))
                });
                let key = (path.clone(), String::new());
                let arrow = match self.turned.contains(&key) {
                    true => "chevron-right",
                    false => "chevron-down",
                };
                let whole = path.clone();
                let run = icon_button(("run-file", index), "play", t("Run this file"), cx)
                    .size(u(22.))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(TestsEvent::Run(whole.clone(), None));
                    }));
                let about = match found.framework {
                    Framework::Inputs => {
                        t("What the program prints for each input is compared with what you expect")
                            .to_owned()
                    }
                    Framework::Plain => t("Passes if it ends with 0").to_owned(),
                    Framework::CTest => t("Tests that this project lists for CTest").to_owned(),
                    Framework::Meson => t("Tests that this project lists in Meson").to_owned(),
                    framework => t!("Tests of {name}", name = framework.name()),
                };
                base.role(Role::Button)
                    .aria_label(name.clone().into_owned())
                    .tooltip(hint(about))
                    .child(icon(arrow, 13., look.hint))
                    .child(self.sign(self.mark_of_file(path), cx))
                    .child(file_icon(&name, 14., cx))
                    .child(text(name.into_owned(), 13., look.fg))
                    .child(text(folder, 12., look.hint).flex_1().min_w_0().truncate())
                    .when(can_run, |line| {
                        let (more, run) = (more.map(stop), stop(run));
                        line.child(buttons().children(more).child(run))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.turn(key.clone(), cx)))
            }
            Row::Test(at, name, place) => {
                let (path, found) = &self.files[*at];
                let key = (path.clone(), name.clone());
                let outcome = self.outcomes.get(&key);
                let test = place.map(|place| found.tests[place].clone());
                let time = outcome
                    .and_then(Outcome::time)
                    .filter(|time| *time >= Duration::from_millis(1));
                let arrow = match self.is_open(&key) {
                    true => "chevron-down",
                    false => "chevron-right",
                };
                let turned = key.clone();
                let (has_details, is_open) = (
                    outcome.is_some_and(Outcome::has_details),
                    self.is_open(&key),
                );
                let unfolded = key.clone();
                let arrow = div().id(("details", index)).size(u(13.)).flex_none().when(
                    has_details,
                    |slot| {
                        slot.role(Role::Button)
                            .aria_label(t("Details"))
                            .child(icon(arrow, 13., look.hint))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.turn(turned.clone(), cx);
                            }))
                    },
                );
                let mut line = base
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        let turns = match event.keystroke.key.as_str() {
                            "right" => !is_open,
                            "left" => is_open,
                            _ => false,
                        };
                        if turns && has_details {
                            this.turn(unfolded.clone(), cx);
                        }
                    }))
                    .ps(u(22.))
                    .child(arrow)
                    .child(self.sign(outcome.map(|it| it.mark), cx))
                    .child(
                        text(name.clone(), 13., look.soft)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .children(time.map(|time| text(short(time), 11.5, look.muted)));
                if let Some(test) = test {
                    let (file, one) = (path.clone(), test.clone());
                    let run = icon_button(("run-test", index), "play", t("Run this test"), cx)
                        .size(u(22.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(TestsEvent::Run(file.clone(), Some(one.clone())));
                        }));
                    let (file, one) = (path.clone(), test.clone());
                    let debug = icon_button(("debug-test", index), "bug", t("Debug this test"), cx)
                        .size(u(22.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(TestsEvent::Debug(file.clone(), one.clone()));
                        }));
                    let printed =
                        outcome.and_then(|it| it.reports.iter().find_map(|it| it.printed.clone()));
                    let has_expected = inputs::output_of(path, name).is_file();
                    let compare = printed.clone().filter(|_| has_expected).map(|printed| {
                        let (file, one) = (path.clone(), test.clone());
                        icon_button(
                            ("compare-output", index),
                            "columns-2",
                            t("Compare with what you expected"),
                            cx,
                        )
                        .size(u(22.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(TestsEvent::Compare(
                                file.clone(),
                                one.clone(),
                                printed.clone(),
                            ));
                        }))
                    });
                    let accept = printed.map(|printed| {
                        let (file, one) = (path.clone(), test.clone());
                        icon_button(
                            ("accept-output", index),
                            "check",
                            t("This output is right: expect it from now on"),
                            cx,
                        )
                        .size(u(22.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(TestsEvent::Accept(
                                file.clone(),
                                one.clone(),
                                printed.clone(),
                            ));
                        }))
                    });
                    let file = match found.framework {
                        Framework::Inputs => inputs::text_of(path, name),
                        _ => path.clone(),
                    };
                    line = line
                        .when(can_run, |line| {
                            line.child(
                                buttons()
                                    .children(compare.map(stop))
                                    .children(accept.map(stop))
                                    .child(stop(run))
                                    .child(stop(debug)),
                            )
                        })
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(TestsEvent::Open(file.clone(), test.line));
                        }));
                }
                line
            }
            Row::Detail(detail) => {
                let color = match detail.is_output {
                    true => look.muted,
                    false => look.soft,
                };
                let place = detail.place.clone();
                let label = place.as_ref().map(|(path, line)| {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    text(format!("{name}:{line}"), 12., look.accent)
                });
                let line = base
                    .ps(u(56.))
                    .children(label)
                    .child(
                        text(detail.words.clone(), 12., color)
                            .font(look.code_font.clone())
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    // Many are longer than the panel is wide.
                    .when(!detail.words.is_empty(), |line| {
                        line.tooltip(hint(detail.words.clone()))
                    });
                match place {
                    Some((path, number)) => line.on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(TestsEvent::Open(path.clone(), number));
                    })),
                    None => line,
                }
            }
        };
        self.walk.line(index, line, cx).into_any_element()
    }

    fn render_summary(&self, cx: &App) -> Div {
        let look = look(cx);
        let [passed, failed, skipped, waiting] = self.count();
        let part =
            |count: usize, words: String, color| (count > 0).then(|| text(words, 12.5, color));
        let done = passed + failed + skipped;
        let first = match (self.is_running, done) {
            (true, _) => Some(t!(
                "Running, {done} of {waiting}",
                done,
                waiting = done + waiting
            )),
            (false, 0) => {
                let count: usize = self.files.iter().map(|(_, found)| found.tests.len()).sum();
                Some(plural(count, "{count} test", "{count} tests", &[]))
            }
            _ => None,
        };
        let time = self.time.clone().filter(|_| !self.is_running && done > 0);
        row()
            .flex_none()
            .h(u(28.))
            .px(u(14.))
            .gap(u(10.))
            .children(first.map(|words| text(words, 12.5, look.muted)))
            .children(part(
                failed,
                plural(failed, "{count} failed", "{count} failed", &[]),
                look.bad,
            ))
            .children(part(
                passed,
                plural(passed, "{count} passed", "{count} passed", &[]),
                look.accent,
            ))
            .children(part(
                skipped,
                plural(skipped, "{count} skipped", "{count} skipped", &[]),
                look.muted,
            ))
            .child(div().flex_1())
            .children(time.map(|time| text(time, 12., look.hint)))
    }
}

/// Such as "12 ms" or "1.5 s".
fn short(time: Duration) -> String {
    match time.as_millis() {
        millis @ ..1000 => format!("{millis} ms"),
        _ => format!("{:.1} s", time.as_secs_f32()),
    }
}

/// `with_names` says which of several values or types a report is about.
fn details(outcome: &Outcome, with_names: bool) -> impl Iterator<Item = Detail> {
    let mut found = Vec::new();
    let line = |words: &str, is_output: bool| Detail {
        place: None,
        words: words.to_owned(),
        is_output,
    };
    for report in &outcome.reports {
        let is_empty = report.failures.is_empty() && report.output.is_empty();
        if with_names && !is_empty {
            found.push(line(&report.name, true));
        }
        for failure in &report.failures {
            let place = (!failure.file.is_empty() && failure.line > 0)
                .then(|| (PathBuf::from(&failure.file), failure.line));
            // A line of its own, because the panel is narrow.
            found.extend(place.is_some().then(|| Detail {
                place,
                ..line("", false)
            }));
            let lines = failure.message.lines().take(MOST_LINES);
            found.extend(lines.map(|words| line(words, false)));
        }
        let mut lines = report.output.lines();
        found.extend(
            lines
                .by_ref()
                .take(MOST_LINES)
                .map(|words| line(words, true)),
        );
        if lines.next().is_some() {
            found.push(line(t("… and more"), true));
        }
    }
    found.into_iter()
}

impl Render for TestsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let has_failed = self.count()[1] > 0;
        let buttons = row().gap(u(2.)).map(|buttons| match self.is_running {
            true => buttons.child(command_button("square", Command::Stop, cx)),
            false => buttons
                .child(command_button("plus", Command::NewTest, cx))
                .when(has_failed, |buttons| {
                    buttons.child(command_button("rotate-ccw", Command::RunFailedTests, cx))
                })
                .when(!self.files.is_empty(), |buttons| {
                    buttons
                        .child(command_button("gauge", Command::RunTestsCovered, cx))
                        .child(command_button("play", Command::RunTests, cx))
                }),
        });
        let page = column().size_full().child(
            row()
                .h(u(38.))
                .flex_none()
                .ps(u(14.))
                .pe(u(8.))
                .child(heading(t("Tests"), cx))
                .child(div().flex_1())
                .child(buttons),
        );
        if self.files.is_empty() {
            let words = match self.has_looked {
                false => return page,
                true => t(
                    "No tests here yet. Clover Notebook finds those of GoogleTest, Catch2, doctest, Boost.Test and Unity by itself, and you get each of them with one button. Programs in a folder named “tests” count as tests too: they pass if they end with 0. So does everything that a CMake project lists with add_test.",
                ),
            };
            let button = |id: &'static str, icon, words, command| {
                quiet_button(id, icon, words, cx).on_click(move |_, window, cx| {
                    window.dispatch_action(Box::new(Do(command)), cx);
                })
            };
            let new = button("new-test", "plus", t("Write a test"), Command::NewTest);
            let libraries = button(
                "libraries",
                "boxes",
                t("Open Libraries"),
                Command::Libraries,
            );
            return page.child(
                column()
                    .px(u(14.))
                    .py(u(6.))
                    .gap(u(12.))
                    .items_start()
                    .child(paragraph(words, 12.5, look.muted))
                    .child(row().flex_wrap().gap(u(8.)).child(new).child(libraries)),
            );
        }
        let list = uniform_list(
            "tests",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, window, cx| {
                range
                    .map(|index| this.render_row(index, window, cx))
                    .collect()
            }),
        )
        .track_scroll(&self.walk.scroll)
        .size_full();
        page.child(self.render_summary(cx)).child(self.walk.around(
            list,
            self.rows.len(),
            |_| true,
            window,
            cx,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn report(name: &str, state: State) -> Report {
        Report {
            name: name.into(),
            state,
            time: Some(Duration::from_millis(400)),
            failures: Vec::new(),
            output: String::new(),
            printed: None,
        }
    }

    #[test]
    fn one_failed_value_makes_a_test_fail() {
        let mut outcome = Outcome::new(Mark::Running);
        outcome.add(report("Some/Sizes.Fit/0", State::Skipped));
        assert_eq!(outcome.mark, Mark::Done(State::Skipped));
        outcome.add(report("Some/Sizes.Fit/1", State::Passed));
        assert_eq!(outcome.mark, Mark::Done(State::Passed));
        let mut failed = report("Some/Sizes.Fit/2", State::Failed);
        failed.failures.push(Failure {
            file: "/p/sizes.cc".into(),
            line: 3,
            message: "Expected: (a) < (b)\nactual: 2 vs 2".into(),
        });
        outcome.add(failed);
        outcome.add(report("Some/Sizes.Fit/3", State::Passed));
        assert_eq!(outcome.mark, Mark::Done(State::Failed));
        assert_eq!(outcome.time().map(short).as_deref(), Some("1.6 s"));
        let details: Vec<_> = details(&outcome, true).collect();
        assert_eq!(details.len(), 4);
        assert_eq!(details[0].words, "Some/Sizes.Fit/2");
        assert_eq!(details[1].place, Some(("/p/sizes.cc".into(), 3)));
        assert_eq!(details[3].words, "actual: 2 vs 2");
    }

    #[test]
    fn long_output_is_cut() {
        let mut outcome = Outcome::new(Mark::Running);
        let mut long = report("a", State::Passed);
        long.output = "line\n".repeat(MOST_LINES + 5);
        outcome.add(long);
        assert_eq!(details(&outcome, false).count(), MOST_LINES + 1);
    }
}
