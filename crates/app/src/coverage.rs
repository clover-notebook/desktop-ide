//! Which lines the last run with coverage reached: marks in the code, how often after
//! each line, and a list of the files. What runs the program is in
//! `workbench/coverage.rs`.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_coverage::{Line, Lines, State, Sum};
use clover_settings::commands::Command;
use clover_settings::themes::Color;
use clover_words::t;
use clover_workspace::compare;
use gpui_kit::base::input::{LineDecoration, LineDecorationProvider};
use gpui_kit::component::input::{EditorState, Rope};
use gpui_kit::{prelude::*, *};

use crate::beside;
use crate::debug_marks::Place;
use crate::look::{Look, c, look, u};
use crate::notebook::{cell_number, cell_of};
use crate::sides::Sides;
use crate::walk::Walk;
use crate::widgets::{column, command_button, file_icon, row, text};

/// A file or a cell as it was when the program was built.
pub struct Ran {
    pub path: PathBuf,
    /// The number that a cell keeps when it moves.
    pub cell: Option<u64>,
    pub lines: Lines,
    /// `None` if someone changed the file since then, so that nobody knows which lines
    /// these are.
    pub text: Option<Rope>,
}

struct Known {
    ran: Ran,
    sum: Sum,
}

pub enum CoveredEvent {
    Open(PathBuf, u32),
}

/// What the last run reached.
#[derive(Default)]
pub struct Covered {
    walk: Walk,
    files: Vec<Known>,
    /// Programs that ended without writing down what they did.
    silent: Vec<String>,
    /// The start of all paths, which nobody needs to read.
    root: PathBuf,
    /// Tests ran, and not a program that someone started.
    pub of_tests: bool,
}

impl EventEmitter<CoveredEvent> for Covered {}

impl Covered {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.silent.is_empty()
    }

    /// `None` if nothing was counted.
    pub fn percent(&self) -> Option<usize> {
        (!self.files.is_empty()).then(|| self.sum().percent())
    }

    fn sum(&self) -> Sum {
        let sums = self.files.iter().map(|file| file.sum);
        sums.fold(Sum::default(), |all, one| all + one)
    }

    pub fn show(
        &mut self,
        files: Vec<Ran>,
        silent: Vec<String>,
        root: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let known = files.into_iter().map(|ran| Known {
            sum: Sum::of(&ran.lines),
            ran,
        });
        self.files = known.collect();
        // What needs a look comes first.
        self.files
            .sort_by_key(|file| (file.sum.percent(), Reverse(file.sum.lines)));
        self.silent = silent;
        self.root = root;
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        *self = Self::default();
        cx.notify();
    }

    fn lines_of(&self, path: &Path) -> Option<&Lines> {
        let known = self.files.iter().find(|file| file.ran.path == path)?;
        known.ran.text.is_some().then_some(&known.ran.lines)
    }

    pub fn has(&self, path: &Path) -> bool {
        self.lines_of(path).is_some()
    }

    /// Moves the marks with the lines of a text. Changed lines lose theirs.
    pub fn follow(&mut self, path: &Path, now: &Rope, cx: &mut Context<Self>) {
        let known = self.files.iter_mut().find(|file| file.ran.path == path);
        let Some(ran) = known.map(|known| &mut known.ran) else {
            return;
        };
        let Some(before) = ran.text.as_mut().filter(|before| *before != now) else {
            return;
        };
        ran.lines = moved(&ran.lines, &before.to_string(), &now.to_string());
        *before = now.clone();
        cx.notify();
    }

    /// The same for the cells of a notebook, whose names say where they are now.
    pub fn follow_cells(&mut self, notebook: &Path, names: &[(u64, String)]) {
        for known in &mut self.files {
            let is_inside = known.ran.path.starts_with(notebook);
            if let Some(cell) = known.ran.cell.filter(|_| is_inside) {
                let name = names.iter().find(|(id, _)| *id == cell);
                // One that was removed has no name anymore.
                let name = name.map_or("", |(_, name)| name);
                known.ran.path = notebook.join(name);
            }
        }
    }

    pub fn renamed(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        for known in &mut self.files {
            if let Ok(rest) = known.ran.path.strip_prefix(from) {
                known.ran.path = match rest.as_os_str().is_empty() {
                    true => to.to_owned(),
                    false => to.join(rest),
                };
            }
        }
        cx.notify();
    }

    fn render_file(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let known = &self.files[index];
        let Known { ran, sum } = known;
        let (name, folder) = name_of(&self.root, &ran.path);
        let hover = c(look.hover);
        let is_missed = |line: &Line| line.state() == State::Missed;
        let is_partly = |line: &Line| line.state() == State::Partly;
        let first = |wanted: &dyn Fn(&Line) -> bool| {
            let mut lines = ran.lines.iter();
            lines
                .find(|(_, line)| wanted(line))
                .map(|(number, _)| *number)
        };
        let line = first(&is_missed).or_else(|| first(&is_partly)).unwrap_or(1);
        let path = ran.path.clone();
        let icon_name = match cell_of(&path) {
            Some((notebook, _)) => notebook.to_string_lossy().into_owned(),
            None => name.clone(),
        };
        let label = t!("{name}, {percent} percent", name, percent = sum.percent());
        let line_of = row()
            .id(("covered", index))
            .role(Role::Button)
            .aria_label(label)
            .w_full()
            .h(u(28.))
            .px(u(16.))
            .gap(u(10.))
            .hover(move |style| style.bg(hover))
            .child(file_icon(&icon_name, 14., cx))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(u(9.))
                    .child(text(name, 13., look.fg))
                    .child(text(folder, 12., look.hint).min_w_0().truncate()),
            )
            .when(ran.text.is_none(), |line| {
                line.child(text(t("changed since"), 12., look.muted))
            })
            .child(text(counted(sum), 12., look.muted).w(u(280.)).text_end())
            .child(bar(sum, &look))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(CoveredEvent::Open(path.clone(), line));
            }));
        self.walk.line(index, line_of, cx).into_any_element()
    }
}

/// The name to show for a file or a cell, and what tells it from others with the same one.
/// `root` is the start of all paths, which nobody needs to read.
pub fn name_of(root: &Path, path: &Path) -> (String, String) {
    let short = |path: &Path| {
        let inside = path.strip_prefix(root).unwrap_or(path);
        inside.to_string_lossy().replace('\\', "/")
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let parent = path.parent().map(short).unwrap_or_default();
    match cell_of(path).and(cell_number(&name)) {
        Some(number) => (t!("Cell {number}", number), parent),
        None => (name.into_owned(), parent),
    }
}

impl Render for Covered {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let page = column().size_full();
        if self.is_empty() {
            let words =
                t("Run with coverage shows which lines of a program ran, and which never did.");
            return page
                .items_center()
                .justify_center()
                .gap(u(12.))
                .child(text(words, 13., look.muted))
                .child(
                    crate::widgets::quiet_button(
                        "start-covered",
                        "play",
                        t("Run with coverage"),
                        cx,
                    )
                    .on_click(|_, window, cx| {
                        let run = crate::preferences::Do(Command::RunCovered);
                        window.dispatch_action(Box::new(run), cx);
                    }),
                );
        }
        let sum = self.sum();
        let about = (!self.files.is_empty()).then(|| {
            row()
                .gap(u(10.))
                .child(bar(&sum, &look))
                .child(text(counted(&sum), 12.5, look.soft))
        });
        let silent = (!self.silent.is_empty()).then(|| {
            let words = t!(
                "{names} crashed or was stopped, so nobody knows what it reached.",
                names = self.silent.join(", ")
            );
            text(words, 12.5, look.warn).min_w_0().truncate()
        });
        let again = match self.of_tests {
            true => Command::RunTestsCovered,
            false => Command::RunCovered,
        };
        let head = row()
            .flex_none()
            .h(u(34.))
            .px(u(16.))
            .gap(u(16.))
            .children(about)
            .children(silent)
            .child(div().flex_1())
            .child(command_button("rotate-ccw", again, cx))
            .child(command_button("trash", Command::ClearCoverage, cx));
        let list = uniform_list(
            "covered-files",
            self.files.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|index| this.render_file(index, cx)).collect()
            }),
        )
        .track_scroll(&self.walk.scroll)
        .size_full();
        let count = self.files.len();
        page.child(head)
            .child(self.walk.around(list, count, |_| true, window, cx))
    }
}

fn counted(sum: &Sum) -> String {
    let lines = t!(
        "{reached} of {lines} lines",
        reached = sum.reached,
        lines = sum.lines
    );
    match sum.ways {
        0 => lines,
        ways => t!(
            "{lines}, {taken} of {ways} outcomes",
            lines,
            taken = sum.ways_taken,
            ways
        ),
    }
}

fn color_of(percent: usize, look: &Look) -> Color {
    match percent {
        80.. => look.accent,
        50.. => look.warn,
        _ => look.bad,
    }
}

/// How much of it was reached, as a picture and as a number.
fn bar(sum: &Sum, look: &Look) -> Div {
    let percent = sum.percent();
    let color = color_of(percent, look);
    row()
        .flex_none()
        .gap(u(9.))
        .child(
            div()
                .w(u(90.))
                .h(u(5.))
                .rounded(u(3.))
                .overflow_hidden()
                .bg(c(look.hover))
                .child(
                    div()
                        .h_full()
                        .rounded(u(3.))
                        .w(relative(percent as f32 / 100.))
                        .bg(c(color)),
                ),
        )
        .child(text(format!("{percent}%"), 12.5, color).w(u(38.)))
}

/// What is known about the lines of a text, after someone changed it. What was known about
/// changed lines is gone.
pub fn moved<T: Clone>(lines: &BTreeMap<u32, T>, before: &str, now: &str) -> BTreeMap<u32, T> {
    let parts = compare::parts(before, now);
    let mut moved = BTreeMap::new();
    let mut parts = parts.into_iter().peekable();
    let mut shift = 0;
    for (number, line) in lines {
        let row = *number as usize - 1;
        while let Some(part) = parts.next_if(|part| part.before.end <= row) {
            shift = part.after.end as i64 - part.before.end as i64;
        }
        if parts.peek().is_none_or(|part| row < part.before.start) {
            moved.insert((i64::from(*number) + shift) as u32, line.clone());
        }
    }
    moved
}

struct Marks {
    covered: Entity<Covered>,
    place: Place,
}

/// Shows the marks in this editor from now on.
pub fn follow(covered: &Entity<Covered>, editor: &Entity<EditorState>, place: Place, cx: &mut App) {
    let marks = Rc::new(Marks {
        covered: covered.clone(),
        place,
    });
    editor.update(cx, |editor, cx| {
        editor.create_line_decorations_collection(marks, cx);
    });
}

fn state_color(state: State, look: &Look) -> Color {
    match state {
        State::Reached => look.accent,
        State::Partly => look.warn,
        State::Missed => look.bad,
    }
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let covered = self.covered.read(cx);
        if covered.files.is_empty() {
            return Vec::new();
        }
        let path = self.place.path(cx);
        let Some(lines) = path.as_deref().and_then(|path| covered.lines_of(path)) else {
            return Vec::new();
        };
        let look = look(cx);
        let shown = lines.range(rows.start as u32 + 1..rows.end as u32 + 1);
        shown
            .map(|(number, line)| {
                let color = c(state_color(line.state(), look));
                LineDecoration::new(*number as usize - 1).with_background(color.opacity(0.11))
            })
            .collect()
    }
}

/// How often it ran.
fn words_for(line: &Line) -> String {
    let times = match line.count {
        0 => t("never").to_owned(),
        count => format!("{}×", short(count)),
    };
    let taken = line.ways.iter().filter(|count| **count > 0).count();
    match line.state() {
        State::Partly => t!(
            "{times}, {taken} of {ways} outcomes",
            times,
            taken,
            ways = line.ways.len()
        ),
        _ => times,
    }
}

/// Such as "1.2 million".
pub fn short(count: u64) -> String {
    match count {
        0..10_000 => count.to_string(),
        10_000..1_000_000 => t!("{count} thousand", count = count / 1000),
        1_000_000..1_000_000_000 => t!(
            "{amount} million",
            amount = format!("{:.1}", count as f64 / 1e6)
        ),
        _ => t!(
            "{amount} billion",
            amount = format!("{:.1}", count as f64 / 1e9)
        ),
    }
}

struct Shared(Entity<Covered>);

impl Global for Shared {}

/// For the editors of cells, which know nothing of the window.
pub fn share(covered: &Entity<Covered>, cx: &mut App) {
    cx.set_global(Shared(covered.clone()));
}

/// Puts an editor into this, so that it shows how often each line ran.
pub fn around(
    view: AnyElement,
    editor: &Entity<EditorState>,
    path: Option<PathBuf>,
    is_quiet: bool,
    cx: &App,
) -> AnyElement {
    let covered = cx.try_global::<Shared>().map(|shared| shared.0.clone());
    let path = path.filter(|_| !is_quiet);
    let Some((covered, path)) = covered.zip(path) else {
        return view;
    };
    if !covered.read(cx).has(&path) {
        return view;
    }
    beside::around(view, editor, move |rows, cx| {
        let look = look(cx);
        let Some(lines) = covered.read(cx).lines_of(&path) else {
            return Vec::new();
        };
        let shown = lines.range(rows.start as u32 + 1..rows.end as u32 + 1);
        let shown = shown.filter_map(|(number, line)| {
            let is_missed = |line: &Line| line.state() == State::Missed;
            if is_missed(line) && lines.get(&(number - 1)).is_some_and(is_missed) {
                // Once is enough for lines that belong together.
                return None;
            }
            let color = match line.state() {
                State::Reached => look.hint,
                state => state_color(state, look),
            };
            Some((*number as usize - 1, words_for(line), c(color)))
        });
        shown.collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn line(count: u64, ways: &[u64]) -> Line {
        Line {
            count,
            ways: ways.to_vec(),
        }
    }

    #[test]
    fn marks_move_with_their_lines() {
        let lines: Lines = (1..=4).map(|it| (it, line(it.into(), &[]))).collect();
        let counts = |now: &str| -> Vec<_> {
            let moved = moved(&lines, "a\nb\nc\nd\n", now);
            moved
                .into_iter()
                .map(|(at, line)| (at, line.count))
                .collect()
        };
        assert_eq!(counts("a\nb\nc\nd\n"), [(1, 1), (2, 2), (3, 3), (4, 4)]);
        assert_eq!(counts("new\na\nb\nc!\nd\n"), [(2, 1), (3, 2), (5, 4)]);
        assert_eq!(counts("a\nd\n"), [(1, 1), (2, 4)]);
        assert_eq!(counts(""), []);
    }

    #[test]
    fn says_how_often_a_line_ran() {
        assert_eq!(words_for(&line(0, &[0, 0])), "never");
        assert_eq!(words_for(&line(3, &[3, 0])), "3×, 1 of 2 outcomes");
        assert_eq!(words_for(&line(2_500_000, &[1, 1])), "2.5 million×");
    }
}
