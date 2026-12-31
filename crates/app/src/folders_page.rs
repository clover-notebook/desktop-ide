//! Two folders beside each other: which files differ, and which ones only one has.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clover_words::{plural, t};
use clover_workspace::folders::{Compared, Difference, Row, compare};
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u};
use crate::widgets::{
    Reachable, column, file_icon, icon, icon_button, medium, paragraph, row, text,
};

/// In each folder. More than that is rather a whole disk by mistake.
const MOST_FILES: usize = 50_000;
/// Programs often change many files one after the other.
const PAUSE: Duration = Duration::from_millis(400);
const LINE: f32 = 34.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    First,
    Second,
}

#[derive(Clone, Debug)]
pub enum FoldersEvent {
    /// A file that both have.
    Compare(PathBuf, PathBuf),
    /// One that only one of them has.
    Open(PathBuf),
    Copy {
        from: PathBuf,
        to: PathBuf,
    },
}

impl EventEmitter<FoldersEvent> for FoldersPage {}

pub struct FoldersPage {
    first: PathBuf,
    second: PathBuf,
    /// Nothing while it looks for the first time.
    found: Option<Compared>,
    /// Which kind is shown. Otherwise all are.
    only: Option<Difference>,
    /// Places in the rows that were found.
    shown: Vec<usize>,
    chosen: usize,
    work: Option<(Stop, Task<()>)>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

/// Ends the work in the background when a newer question comes or the tab closes.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Focusable for FoldersPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FoldersPage {
    pub fn new(first: PathBuf, second: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            first,
            second,
            found: None,
            only: None,
            shown: Vec::new(),
            chosen: 0,
            work: None,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.look(Duration::ZERO, cx);
        this
    }

    pub fn is_about(&self, one: &Path, other: &Path) -> bool {
        (self.first == one && self.second == other) || (self.first == other && self.second == one)
    }

    pub fn name(&self) -> String {
        let (first, second) = self.names();
        format!("{first} ↔ {second}")
    }

    /// Short names, or longer ones where both are the same.
    fn names(&self) -> (String, String) {
        let last = |path: &Path, count: usize| {
            let parts: Vec<_> = path.components().rev().take(count).collect();
            let path: PathBuf = parts.into_iter().rev().collect();
            path.to_string_lossy().into_owned()
        };
        let most = self
            .first
            .components()
            .count()
            .max(self.second.components().count());
        let count = (1..most).find(|&count| last(&self.first, count) != last(&self.second, count));
        let count = count.unwrap_or(most);
        (last(&self.first, count), last(&self.second, count))
    }

    /// Other programs changed these files.
    pub fn look_again_at(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let is_ours =
            |path: &PathBuf| path.starts_with(&self.first) || path.starts_with(&self.second);
        if paths.iter().any(is_ours) {
            self.look(PAUSE, cx);
        }
    }

    pub fn look(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let stop = Arc::new(AtomicBool::new(false));
        let (first, second, stopped) = (self.first.clone(), self.second.clone(), stop.clone());
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let work = cx
                .background_executor()
                .spawn(async move { compare(&first, &second, MOST_FILES, &stopped) });
            let Some(found) = work.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let chosen = this.chosen_row().map(|row| row.name.clone());
                this.found = Some(found);
                this.arrange();
                let rows = &this.found.as_ref().expect("just found").rows;
                let at = |name: PathBuf| this.shown.iter().position(|&row| rows[row].name == name);
                this.chosen = chosen.and_then(at).unwrap_or(this.chosen);
                this.chosen = this.chosen.min(this.shown.len().saturating_sub(1));
                cx.notify();
            });
        });
        self.work = Some((Stop(stop), task));
        cx.notify();
    }

    fn arrange(&mut self) {
        let rows = self.found.iter().flat_map(|found| &found.rows).enumerate();
        let is_shown = |row: &Row| self.only.is_none_or(|only| row.difference == only);
        let shown = rows.filter(|(_, row)| is_shown(row));
        self.shown = shown.map(|(at, _)| at).collect();
        // The last one of its kind is gone, and so is its button.
        if self.shown.is_empty() && self.only.take().is_some() {
            self.arrange();
        }
    }

    fn chosen_row(&self) -> Option<&Row> {
        self.row_at(self.chosen)
    }

    fn row_at(&self, index: usize) -> Option<&Row> {
        self.found.as_ref()?.rows.get(*self.shown.get(index)?)
    }

    fn show_only(&mut self, only: Option<Difference>, cx: &mut Context<Self>) {
        self.only = only;
        self.arrange();
        self.chosen = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn turn_around(&mut self, cx: &mut Context<Self>) {
        std::mem::swap(&mut self.first, &mut self.second);
        let turned = |difference: Difference| match difference {
            Difference::OnlyFirst => Difference::OnlySecond,
            Difference::OnlySecond => Difference::OnlyFirst,
            other => other,
        };
        for row in self.found.iter_mut().flat_map(|found| &mut found.rows) {
            row.difference = turned(row.difference);
        }
        self.only = self.only.map(turned);
        self.look(Duration::ZERO, cx);
    }

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        self.chosen = index;
        let Some(row) = self.row_at(index) else {
            return;
        };
        let (first, second) = (self.first.join(&row.name), self.second.join(&row.name));
        cx.emit(match row.difference {
            Difference::OnlyFirst => FoldersEvent::Open(first),
            Difference::OnlySecond => FoldersEvent::Open(second),
            _ => FoldersEvent::Compare(first, second),
        });
        cx.notify();
    }

    fn copy(&mut self, index: usize, from: Side, cx: &mut Context<Self>) {
        let Some(row) = self.row_at(index) else {
            return;
        };
        let (first, second) = (self.first.join(&row.name), self.second.join(&row.name));
        let (from, to) = match from {
            Side::First => (first, second),
            Side::Second => (second, first),
        };
        cx.emit(FoldersEvent::Copy { from, to });
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let last = self.shown.len().saturating_sub(1);
        let to = match event.keystroke.key.as_str() {
            "down" => self.chosen + 1,
            "up" => self.chosen.saturating_sub(1),
            "pagedown" => self.chosen + 15,
            "pageup" => self.chosen.saturating_sub(15),
            "home" => 0,
            "end" => last,
            "enter" => {
                cx.stop_propagation();
                return self.open(self.chosen, cx);
            }
            _ => return,
        };
        cx.stop_propagation();
        self.chosen = to.min(last);
        self.scroll
            .scroll_to_item(self.chosen, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn render_folder(&self, path: &Path, name: String, look: &Look) -> Div {
        column()
            .min_w_0()
            .flex_1()
            .gap(u(2.))
            .child(
                row()
                    .gap(u(8.))
                    .child(icon("folder", 16., look.accent))
                    .child(
                        text(name, 14., look.fg)
                            .font_weight(medium())
                            .min_w_0()
                            .truncate(),
                    ),
            )
            .child(
                text(path.to_string_lossy().into_owned(), 11.5, look.muted)
                    .min_w_0()
                    .truncate(),
            )
    }

    fn render_head(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let (first, second) = self.names();
        row()
            .flex_none()
            .px(u(18.))
            .py(u(12.))
            .gap(u(14.))
            .border_b_1()
            .border_color(c(look.edge))
            .child(self.render_folder(&self.first, first, &look))
            .child(
                icon_button("turn", "arrow-left-right", t("Change sides"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.turn_around(cx))),
            )
            .child(self.render_folder(&self.second, second, &look))
            .child(
                icon_button("again", "refresh-cw", t("Look again"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.look(Duration::ZERO, cx))),
            )
    }

    /// One button for each kind of difference that there is.
    fn render_kinds(&self, found: &Compared, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let (first, second) = self.names();
        let count = |kind: Difference| {
            let rows = found.rows.iter();
            rows.filter(|row| row.difference == kind).count()
        };
        let kinds = [
            (None, t("All").to_owned(), found.rows.len()),
            (
                Some(Difference::Changed),
                t("Different").to_owned(),
                count(Difference::Changed),
            ),
            (
                Some(Difference::LineEnds),
                t("Only line ends").to_owned(),
                count(Difference::LineEnds),
            ),
            (
                Some(Difference::OnlyFirst),
                t!("Only in {folder}", folder = first),
                count(Difference::OnlyFirst),
            ),
            (
                Some(Difference::OnlySecond),
                t!("Only in {folder}", folder = second),
                count(Difference::OnlySecond),
            ),
            (
                Some(Difference::Unknown),
                t("Can't be read").to_owned(),
                count(Difference::Unknown),
            ),
        ];
        let kinds = kinds.into_iter().filter(|(_, _, count)| *count > 0);
        let kinds = kinds.enumerate().map(|(at, (kind, words, count))| {
            let is_on = self.only == kind;
            let hover = c(look.hover);
            row()
                .id(("kind", at))
                .h(u(27.))
                .px(u(10.))
                .gap(u(7.))
                .rounded(u(7.))
                .when(is_on, |button| button.bg(c(look.pick)))
                .when(!is_on, |button| button.hover(move |style| style.bg(hover)))
                .role(Role::Button)
                .aria_label(words.clone())
                .reachable(cx)
                .child(text(words, 12.5, if is_on { look.fg } else { look.muted }))
                .child(text(count.to_string(), 11.5, look.muted))
                .on_click(cx.listener(move |this, _, _, cx| this.show_only(kind, cx)))
        });
        let kinds: Vec<_> = kinds.collect();
        let same = plural(
            found.same,
            "{count} file is the same",
            "{count} files are the same",
            &[],
        );
        row()
            .flex_none()
            .flex_wrap()
            .px(u(12.))
            .py(u(8.))
            .gap(u(4.))
            .children(kinds)
            .child(div().flex_1())
            .child(text(same, 12., look.muted).px(u(6.)))
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let Some(found) = self.row_at(index) else {
            return div().into_any_element();
        };
        let name = found.name.file_name().unwrap_or_default().to_string_lossy();
        let folder = found.name.parent().unwrap_or(Path::new(""));
        let folder = folder.to_string_lossy().into_owned();
        let (first, second) = self.names();
        let (words, color) = match found.difference {
            Difference::Changed => (t("Different").to_owned(), look.warn),
            Difference::LineEnds => (t("Only line ends").to_owned(), look.muted),
            Difference::OnlyFirst => (t!("Only in {folder}", folder = first.clone()), look.accent),
            Difference::OnlySecond => {
                (t!("Only in {folder}", folder = second.clone()), look.accent)
            }
            Difference::Unknown => (t("Can't be read").to_owned(), look.bad),
        };
        let is_chosen = index == self.chosen;
        let hover = c(look.hover);
        let group = SharedString::from(format!("row-{index}"));
        let button = |id: &'static str, sign, to: String, from: Side| {
            icon_button((id, index), sign, &t!("Copy to {folder}", folder = to), cx).on_click(
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.copy(index, from, cx);
                }),
            )
        };
        let is_readable = found.difference != Difference::Unknown;
        let to_second = (is_readable && found.difference != Difference::OnlySecond)
            .then(|| button("to-second", "arrow-right", second, Side::First));
        let to_first = (is_readable && found.difference != Difference::OnlyFirst)
            .then(|| button("to-first", "arrow-left", first, Side::Second));
        let gap = |button: Option<Stateful<Div>>| match button {
            Some(button) => button.into_any_element(),
            None => div().size(u(28.)).into_any_element(),
        };
        let line = row()
            .id(("file", index))
            .role(Role::Button)
            .aria_selected(is_chosen)
            .group(group.clone())
            .size_full()
            .px(u(10.))
            .gap(u(9.))
            .rounded(u(7.))
            .when(is_chosen, |line| line.bg(c(look.pick)))
            .when(!is_chosen, |line| line.hover(move |style| style.bg(hover)))
            .child(file_icon(&name, 15., cx))
            .child(text(name.into_owned(), 13., look.fg).flex_none())
            .child(text(folder, 12., look.muted).min_w_0().flex_1().truncate())
            .child(
                row()
                    .flex_none()
                    .when(!is_chosen, |buttons| {
                        buttons
                            .invisible()
                            .group_hover(group, |style| style.visible())
                    })
                    .child(gap(to_first))
                    .child(gap(to_second)),
            )
            .child(text(words, 12., color).flex_none().w(u(150.)).truncate())
            .on_click(cx.listener(move |this, _, _, cx| this.open(index, cx)));
        div()
            .w_full()
            .h(u(LINE))
            .px(u(8.))
            .child(line)
            .into_any_element()
    }
}

impl Render for FoldersPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let note = |words: String| div().p(u(22.)).child(paragraph(words, 13., look.muted));
        let page = column()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(self.render_head(cx));
        let Some(found) = &self.found else {
            return page.child(note(t("Comparing the files").to_owned()));
        };
        let cut = found.is_cut.then(|| {
            t!(
                "There are more than {count} files, so some were left out.",
                count = MOST_FILES
            )
        });
        if found.rows.is_empty() {
            let words = match cut {
                Some(cut) => cut,
                None => t("Both folders have the same files.").to_owned(),
            };
            return page.child(note(words));
        }
        let list = uniform_list(
            "folders",
            self.shown.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|index| this.render_row(index, cx)).collect()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        page.child(self.render_kinds(found, cx))
            .children(cut.map(|cut| {
                div()
                    .px(u(18.))
                    .pb(u(8.))
                    .child(paragraph(cut, 12., look.warn))
            }))
            .child(div().flex_1().min_h_0().pb(u(8.)).child(list))
    }
}
