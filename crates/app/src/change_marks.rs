//! What changed in a file since the last commit, marked beside its lines. A click on
//! a mark shows what was there before.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use clover_git::program::{Problem, Repository};
use clover_words::{plural, t};
use clover_workspace::compare::{self, Part, meet};
use clover_workspace::text;
use gpui_kit::base::input::{
    GutterColumn, GutterDecoration, GutterDecorationCollection, InputHitArea,
    OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane,
};
use gpui_kit::component::Sizable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::diff::{Diff, DiffFile, DiffHunkSeparator, DiffState};
use gpui_kit::component::input::{EditorState, InputEvent, Rope, RopeExt};
use gpui_kit::{prelude::*, *};

use crate::ask::failed;
use crate::document::{Document, Stores};
use crate::edits::Edit;
use crate::look::{Look, c, look, u, zoom};
use crate::preferences::{Preferences, settings};
use crate::widgets::{column, icon_button, quiet_button, row, text as words};

/// Typing moves the marks at once, and after this pause they are drawn again.
const WAIT: Duration = Duration::from_millis(150);
const WIDTH: f32 = 4.;
/// Longer changes scroll.
const MOST_LINES: usize = 14;

/// What the file is compared with.
#[derive(Clone)]
pub struct Source {
    pub repository: Arc<Repository>,
    /// The commit, and what the file is called there.
    pub commit: String,
    pub committed_name: String,
    /// What the file is called now.
    pub name: String,
    /// Some of it is in the next commit already.
    pub has_chosen: bool,
    /// Its changes can go in the next commit one by one. Not in a conflict, and not
    /// for a file of a repository inside of the open one.
    pub can_choose: bool,
}

impl Source {
    pub fn read(&self, commit: &str, name: &str) -> Option<Arc<str>> {
        let bytes = self.repository.file_at(commit, name).ok()?;
        Some(text::decode(&bytes)?.source.into())
    }
}

/// The texts to compare with, and what each says about the text now.
#[derive(Clone)]
struct Earlier {
    committed: Arc<str>,
    /// How the next commit has the file.
    chosen: Arc<str>,
}

/// One change with the bytes that it has in the text now.
#[derive(Clone)]
struct Mark {
    part: Part,
    bytes: Range<usize>,
}

impl Mark {
    fn color(&self, look: &Look) -> Hsla {
        c(if self.part.before.is_empty() {
            look.accent
        } else if self.part.after.is_empty() {
            look.bad
        } else {
            look.warn
        })
    }

    fn title(&self) -> String {
        let lines = |count: usize| plural(count, "{count} line", "{count} lines", &[]);
        let (before, after) = (self.part.before.len(), self.part.after.len());
        match (before, after) {
            (0, after) => plural(after, "{count} new line", "{count} new lines", &[]),
            (before, 0) => t!("{lines} removed", lines = lines(before)),
            (before, after) if before == after => t!("{lines} changed", lines = lines(after)),
            (before, after) => t!("{lines} instead of {before}", lines = lines(after), before),
        }
    }

    /// The rows where a click means this change. Removed lines are between two rows.
    fn has_row(&self, row: usize) -> bool {
        meet(&self.part.after, &(row..row + 1))
    }
}

struct Open {
    mark: usize,
    /// What was there before beside what is there now. New lines have nothing.
    diff: Option<Entity<DiffState>>,
}

pub enum ChangeMarksEvent {
    /// Puts a change in the next commit or takes it out of there.
    Choose(Choice),
}

pub struct ChangeMarks {
    document: WeakEntity<Document>,
    editor: Entity<EditorState>,
    source: Option<Source>,
    earlier: Option<Earlier>,
    /// The text that the marks belong to.
    text: Rope,
    marks: Vec<Mark>,
    /// Where the text differs from the next commit.
    not_chosen: Vec<Part>,
    open: Option<Open>,
    beside: GutterDecorationCollection,
    on_scrollbar: OverviewRulerDecorationCollection,
    reading: Option<Task<()>>,
    comparing: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ChangeMarksEvent> for ChangeMarks {}

impl ChangeMarks {
    pub fn new(
        document: &Entity<Document>,
        editor: Entity<EditorState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (beside, on_scrollbar) = editor.update(cx, |editor, cx| {
            editor.set_gutter_decorations_width(px(WIDTH), cx);
            (
                editor.create_gutter_decorations_collection(Vec::new(), cx),
                editor.create_overview_ruler_decorations_collection(Vec::new(), cx),
            )
        });
        let subscriptions = vec![
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.close(cx);
                    this.compare(WAIT, cx);
                }
            }),
            cx.observe(&editor, |this, _, cx| {
                // The code may have scrolled.
                if this.open.is_some() {
                    cx.notify();
                }
            }),
            // Other colors.
            cx.observe_global::<Preferences>(|this, cx| this.draw(cx)),
        ];
        Self {
            document: document.downgrade(),
            text: editor.read(cx).text().clone(),
            editor,
            source: None,
            earlier: None,
            marks: Vec::new(),
            not_chosen: Vec::new(),
            open: None,
            beside,
            on_scrollbar,
            reading: None,
            comparing: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    pub fn has_any(&self) -> bool {
        !self.marks.is_empty()
    }

    /// The repository may have changed. Nothing is marked without a source.
    pub fn follow(&mut self, source: Option<Source>, cx: &mut Context<Self>) {
        let Some(source) = source else {
            if self.source.take().is_some() {
                self.forget(cx);
            }
            return;
        };
        let before = self.source.replace(source.clone());
        let same_commit = before.as_ref().is_some_and(|before| {
            before.commit == source.commit
                && before.committed_name == source.committed_name
                && Arc::ptr_eq(&before.repository, &source.repository)
        });
        let had_chosen = before.is_some_and(|before| before.has_chosen);
        if same_commit && !source.has_chosen && !had_chosen {
            return;
        }
        let known = self.earlier.as_ref().filter(|_| same_commit);
        let committed = known.map(|earlier| earlier.committed.clone());
        let work = cx.background_executor().spawn(async move {
            let committed =
                committed.or_else(|| source.read(&source.commit, &source.committed_name))?;
            let chosen = if source.has_chosen {
                source.read("", &source.name)
            } else {
                None
            };
            Some(Earlier {
                chosen: chosen.unwrap_or_else(|| committed.clone()),
                committed,
            })
        });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let earlier = work.await;
            let _ = this.update(cx, |this, cx| {
                this.earlier = earlier;
                if this.earlier.is_some() {
                    this.compare(Duration::ZERO, cx);
                } else {
                    // Git has no such file, for example because it ignores it.
                    this.forget(cx);
                }
            });
        }));
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self.reading = None;
        self.comparing = None;
        self.earlier = None;
        self.marks.clear();
        self.not_chosen.clear();
        self.close(cx);
        self.draw(cx);
    }

    fn compare(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let Some(earlier) = self.earlier.clone() else {
            return;
        };
        self.comparing = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(now) = this.read_with(cx, |this, cx| this.editor.read(cx).text().clone()) else {
                return;
            };
            let text = now.clone();
            let work = cx
                .background_executor()
                .spawn(async move { find(&earlier, &text.to_string()) });
            let (marks, not_chosen) = work.await;
            let _ = this.update(cx, |this, cx| this.take(now, marks, not_chosen, cx));
        }));
    }

    fn take(
        &mut self,
        text: Rope,
        marks: Vec<Mark>,
        not_chosen: Vec<Part>,
        cx: &mut Context<Self>,
    ) {
        let shown = self.open.as_ref().map(|open| self.marks[open.mark].clone());
        if let (Some(open), Some(shown)) = (&mut self.open, shown) {
            match marks.iter().position(|mark| mark.part == shown.part) {
                Some(mark) => open.mark = mark,
                None => self.open = None,
            }
        }
        self.text = text;
        self.marks = marks;
        self.not_chosen = not_chosen;
        self.draw(cx);
        cx.notify();
    }

    fn draw(&self, cx: &mut Context<Self>) {
        let look = look(cx).clone();
        let beside = self
            .marks
            .iter()
            .map(|mark| GutterDecoration::new(mark.bytes.clone()).with_color(mark.color(&look)))
            .collect();
        self.beside.set(beside, cx);
        let on_scrollbar = self
            .marks
            .iter()
            .map(|mark| {
                OverviewRulerDecoration::new(mark.bytes.clone())
                    .with_lane(OverviewRulerLane::Left)
                    .with_color(mark.color(&look))
            })
            .collect();
        self.on_scrollbar.set(on_scrollbar, cx);
    }

    /// Before something happens to a change, the marks have to fit the text.
    fn is_fresh(&self, cx: &App) -> bool {
        *self.editor.read(cx).text() == self.text
    }

    fn at(&self, row: usize) -> Option<usize> {
        let exactly = |mark: &Mark| mark.part.after.contains(&row);
        let marks = &self.marks;
        marks
            .iter()
            .position(exactly)
            .or_else(|| marks.iter().position(|mark| mark.has_row(row)))
    }

    fn row_of_cursor(&self, cx: &App) -> usize {
        self.editor.read(cx).cursor_position().line as usize
    }

    /// A click beside the code. Returns whether it was on a mark.
    pub fn click(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let hit = self.editor.read(cx).hit_test(position);
        let Some(hit) = hit.filter(|_| self.is_fresh(cx)) else {
            return false;
        };
        let is_beside = matches!(
            hit.area,
            InputHitArea::Gutter {
                column: Some(GutterColumn::Decorations),
                ..
            }
        );
        let Some(mark) = hit.row.filter(|_| is_beside).and_then(|row| self.at(row)) else {
            return false;
        };
        if self.open.as_ref().is_some_and(|open| open.mark == mark) {
            self.close(cx);
        } else {
            self.show(mark, cx);
        }
        true
    }

    /// Goes to the next change after the cursor, or the one before it, and shows it.
    /// After the last comes the first. Returns whether there is one.
    pub fn go(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let count = self.marks.len();
        if count == 0 || !self.is_fresh(cx) {
            return count > 0;
        }
        let row = self.row_of_cursor(cx);
        let next = match (&self.open, forward) {
            (Some(open), true) => (open.mark + 1) % count,
            (Some(open), false) => (open.mark + count - 1) % count,
            (None, true) => {
                let after = |mark: &Mark| mark.part.after.start > row;
                self.marks.iter().position(after).unwrap_or(0)
            }
            (None, false) => {
                let before = |mark: &Mark| mark.part.after.start < row;
                self.marks.iter().rposition(before).unwrap_or(count - 1)
            }
        };
        let to = self.marks[next].bytes.start;
        self.editor.update(cx, |editor, cx| {
            let place = editor.text().offset_to_position(to);
            editor.set_cursor_position(place, window, cx);
        });
        self.show(next, cx);
        true
    }

    fn show(&mut self, mark: usize, cx: &mut Context<Self>) {
        let Some(earlier) = &self.earlier else { return };
        let part = &self.marks[mark].part;
        let language = self.document.upgrade();
        let language = language.map_or("text", |document| document.read(cx).language);
        let files = (!part.before.is_empty())
            .then(|| patch(&earlier.committed, &self.text.to_string(), part))
            .and_then(|patch| DiffFile::parse(&patch).ok());
        let diff = files.map(|files| {
            let files = files.into_iter().map(|file| file.with_language(language));
            let files: Vec<_> = files.collect();
            cx.new(|cx| DiffState::new(files, cx))
        });
        self.open = Some(Open { mark, diff });
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            cx.notify();
        }
    }

    /// The change that is shown or, without one, the one at the cursor.
    fn chosen(&self, cx: &App) -> Option<usize> {
        match &self.open {
            _ if !self.is_fresh(cx) => None,
            Some(open) => Some(open.mark),
            None => self.at(self.row_of_cursor(cx)),
        }
    }

    /// Brings one change back as it was in the last commit. Undo in the editor takes
    /// that back. Returns whether there was a change.
    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (Some(mark), Some(earlier), Some(document)) =
            (self.chosen(cx), &self.earlier, self.document.upgrade())
        else {
            return false;
        };
        let mark = self.marks[mark].clone();
        let lines = earlier.committed.split_inclusive('\n');
        let lines = lines
            .skip(mark.part.before.start)
            .take(mark.part.before.len());
        let text: String = lines.collect();
        let (path, bytes) = {
            let document = document.read(cx);
            (document.path.clone(), document.bytes(cx))
        };
        if let Err(error) = cx.global::<Stores>().history.keep(&path, &bytes) {
            let message = t!(
                "Nothing was changed, because your text now can't be kept in the history: {error}",
                error
            );
            failed(message, window, cx);
            return true;
        }
        self.close(cx);
        document.update(cx, |document, cx| {
            document.edit(window, cx, |_, _| {
                let start = mark.bytes.start;
                Some(Edit {
                    range: mark.bytes,
                    text,
                    selection: start..start,
                })
            });
        });
        true
    }

    fn is_chosen(&self, mark: usize) -> bool {
        let after = &self.marks[mark].part.after;
        !self.not_chosen.iter().any(|part| meet(&part.after, after))
    }

    /// Puts a change in the next commit, or takes it out if it is there. Returns
    /// whether there was a change.
    pub fn choose(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(mark), Some(earlier), Some(source)) =
            (self.chosen(cx), &self.earlier, &self.source)
        else {
            return false;
        };
        if !source.can_choose {
            return false;
        }
        cx.emit(ChangeMarksEvent::Choose(Choice {
            name: source.name.clone(),
            committed: earlier.committed.clone(),
            part: self.marks[mark].part.clone(),
            on: !self.is_chosen(mark),
        }));
        true
    }
}

fn find(earlier: &Earlier, now: &str) -> (Vec<Mark>, Vec<Part>) {
    let parts = compare::parts(&earlier.committed, now);
    let not_chosen = if Arc::ptr_eq(&earlier.committed, &earlier.chosen) {
        parts.clone()
    } else {
        compare::parts(&earlier.chosen, now)
    };
    (marks(parts, now), not_chosen)
}

fn marks(parts: Vec<Part>, now: &str) -> Vec<Mark> {
    let mut starts = Vec::from([0]);
    for line in now.split_inclusive('\n') {
        starts.push(starts[starts.len() - 1] + line.len());
    }
    let mark = |part: Part| Mark {
        bytes: starts[part.after.start]..starts[part.after.end],
        part,
    };
    parts.into_iter().map(mark).collect()
}

/// Only this change, in the form that Git uses.
fn patch(before: &str, after: &str, part: &Part) -> String {
    let mut patch = format!(
        "--- a/file\n+++ b/file\n@@ -{},{} +{},{} @@\n",
        part.before.start + 1,
        part.before.len(),
        // Git counts nothing from the line before it.
        part.after.start + usize::from(!part.after.is_empty()),
        part.after.len(),
    );
    for (sign, text, lines) in [('-', before, &part.before), ('+', after, &part.after)] {
        let text = text.split_inclusive('\n');
        for line in text.skip(lines.start).take(lines.len()) {
            patch.push(sign);
            patch.push_str(line);
            if !line.ends_with('\n') {
                patch.push_str("\n\\ No newline at end of file\n");
            }
        }
    }
    patch
}

/// One change that goes into the next commit, or out of it.
#[derive(Clone)]
pub struct Choice {
    name: String,
    committed: Arc<str>,
    part: Part,
    on: bool,
}

impl Choice {
    /// The rest of the file stays in the next commit as it was there.
    pub fn apply(&self, repository: &Repository) -> Result<(), Problem> {
        let not_text = || Problem::Refused(t!("{name} isn't text.", name = self.name));
        let chosen = repository.file_at("", &self.name)?;
        let mut chosen = text::decode(&chosen).ok_or_else(not_text)?;
        chosen.source = if self.on {
            let now = std::fs::read(repository.root.join(&self.name));
            let now = now.map_err(|error| Problem::Refused(error.to_string()))?;
            let now = text::decode(&now).ok_or_else(not_text)?;
            compare::with_parts(&chosen.source, &now.source, |part| {
                meet(&part.after, &self.part.after)
            })
        } else {
            compare::with_parts(&chosen.source, &self.committed, |part| {
                meet(&part.after, &self.part.before)
            })
        };
        let bytes = text::encode(&chosen.source, &chosen.format);
        repository.choose_text(&self.name, &bytes)
    }
}

/// Puts the editor of a file into this, so that clicks on the marks show them.
pub fn around(view: AnyElement, marks: &Entity<ChangeMarks>) -> AnyElement {
    let clicked = marks.clone();
    div()
        .id("changes")
        .relative()
        .size_full()
        .capture_any_mouse_down(move |event, _, cx| {
            if event.button == MouseButton::Left
                && clicked.update(cx, |marks, cx| marks.click(event.position, cx))
            {
                cx.stop_propagation();
            }
        })
        .child(view)
        .child(marks.clone())
        .into_any_element()
}

impl Render for ChangeMarks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nothing = || div().into_any_element();
        let Some(open) = &self.open else {
            return nothing();
        };
        let mark = &self.marks[open.mark];
        let after = &mark.part.after;
        let editor = self.editor.read(cx);
        let visible = editor.input_bounds();
        let is_visible = |place: &Bounds<Pixels>| {
            place.bottom() > visible.top() && place.top() < visible.bottom()
        };
        let last_row = editor.text().lines_len().saturating_sub(1);
        let mut rows = after.start..after.end.max(after.start + 1);
        let shown = editor.visible_row_range().unwrap_or(0..0);
        rows.start = rows.start.max(shown.start).min(last_row);
        rows.end = rows.end.min(shown.end).min(last_row + 1);
        let mut places = rows
            .filter_map(|row| editor.row_bounds(row))
            .filter(is_visible);
        let Some(first) = places.next() else {
            return nothing();
        };
        let last = places.last().unwrap_or(first);

        let look = look(cx).clone();
        let zoom = zoom(cx);
        let line = f32::from(editor.line_height().unwrap_or(px(20.)));
        let lines = (mark.part.before.len() + after.len()).min(MOST_LINES);
        let content = open.diff.as_ref().map(|state| {
            div()
                .h(px(lines as f32 * line + 14. * zoom))
                .w_full()
                .border_t_1()
                .border_color(c(look.edge))
                .font(look.code_font.clone())
                .child(
                    Diff::new(state)
                        .header_visible(false)
                        .hunk_separator(DiffHunkSeparator::Simple)
                        .soft_wrap(settings(cx).editor.wrap)
                        .size_full(),
                )
        });
        let can_choose = self.source.as_ref().is_some_and(|it| it.can_choose);
        let choose = can_choose.then(|| {
            Checkbox::new("choose-change")
                .small()
                .label(t("In the next commit"))
                .checked(self.is_chosen(open.mark))
                .on_click(cx.listener(|this, _: &bool, _, cx| {
                    this.choose(cx);
                }))
        });
        let step = |id, name, label, forward| {
            icon_button(id, name, label, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.go(forward, window, cx);
            }))
        };
        let many = self.marks.len() > 1;
        let bar = row()
            .h(u(42.))
            .flex_none()
            .px(u(12.))
            .gap(u(10.))
            .child(
                div()
                    .flex_none()
                    .w(u(4.))
                    .h(u(16.))
                    .rounded(u(2.))
                    .bg(mark.color(&look)),
            )
            .child(words(mark.title(), 13., look.fg).font_weight(FontWeight::SEMIBOLD))
            .when(many, |bar| {
                let place = t!(
                    "{index} of {all}",
                    index = open.mark + 1,
                    all = self.marks.len()
                );
                bar.child(words(place, 12., look.muted))
            })
            .child(div().flex_1())
            .children(choose)
            .child(
                quiet_button("undo-change", "undo-2", t("Undo"), cx)
                    .h(u(26.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.undo(window, cx);
                    })),
            )
            .when(many, |bar| {
                bar.child(
                    row()
                        .child(step(
                            "previous-change",
                            "chevron-up",
                            t("Previous change"),
                            false,
                        ))
                        .child(step("next-change", "chevron-down", t("Next change"), true)),
                )
            })
            .child(
                icon_button("close-change", "x", t("Close"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            );
        let gutter = px(56. * zoom);
        let width = (visible.size.width - gutter - px(28. * zoom)).min(px(860. * zoom));
        let height = px(44. * zoom)
            + match &open.diff {
                Some(_) => px(lines as f32 * line + 15. * zoom),
                None => px(0.),
            };
        let card = column()
            .id("change")
            .occlude()
            .w(width)
            .overflow_hidden()
            .rounded(u(10.))
            .border_1()
            .border_color(c(look.line))
            .bg(look.floating())
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(bar)
            .children(content);
        // Below the lines, which stay visible, or above them near the lower end.
        let (left, gap) = (visible.left() + gutter, px(4.));
        let is_above = last.bottom() + gap + height > visible.bottom()
            && first.top() - gap - height > visible.top();
        let (corner, at) = if is_above {
            (Anchor::BottomLeft, point(left, first.top() - gap))
        } else {
            (Anchor::TopLeft, point(left, last.bottom() + gap))
        };
        deferred(
            anchored()
                .anchor(corner)
                .position(at)
                .snap_to_window_with_margin(px(8.))
                .child(card),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn marks_belong_to_bytes() {
        let (before, now) = ("a\nb\nc\nd\n", "é\nb\nd\nnew");
        let marks = marks(compare::parts(before, now), now);
        let bytes: Vec<_> = marks.iter().map(|mark| mark.bytes.clone()).collect();
        assert_eq!(bytes, [0..3, 5..5, 7..10]);
        let titles: Vec<_> = marks.iter().map(Mark::title).collect();
        assert_eq!(titles, ["1 line changed", "1 line removed", "1 new line"]);
        // The line that is gone was between b and d, which are rows 1 and 2.
        let rows: Vec<_> = (0..4).filter(|row| marks[1].has_row(*row)).collect();
        assert_eq!(rows, [1, 2]);
    }

    #[test]
    fn shows_one_change_alone() {
        let (before, now) = ("a\nb\nc", "x\na\nC");
        let parts = compare::parts(before, now);
        let shown = patch(before, now, &parts[1]);
        assert_eq!(
            shown,
            "--- a/file\n+++ b/file\n@@ -2,2 +3,1 @@\n-b\n-c\n\\ No newline at end of file\n+C\n\\ No newline at end of file\n"
        );
        assert_eq!(DiffFile::parse(&shown).unwrap().len(), 1);
        let gone = patch("a\nb\n", "a\n", &compare::parts("a\nb\n", "a\n")[0]);
        assert!(gone.contains("@@ -2,1 +1,0 @@"));
        assert!(DiffFile::parse(&gone).is_ok());
    }

    fn git(repository: &Repository, arguments: &[&str]) {
        repository.run(arguments).unwrap();
    }

    #[test]
    fn one_change_of_a_file_goes_into_the_commit() {
        let folder = tempfile::tempdir().unwrap();
        let program =
            clover_git::program::find(std::path::Path::new("")).expect("the tests need Git");
        let repository = Repository::create(&program, folder.path()).unwrap();
        git(&repository, &["config", "user.name", "Ada"]);
        git(&repository, &["config", "user.email", "ada@example.com"]);
        git(&repository, &["config", "commit.gpgSign", "false"]);
        // The folder has Windows line endings and the commits have not.
        git(&repository, &["config", "core.autocrlf", "true"]);
        let name = "é [a].c";
        let write = |text: &str| {
            let text = text.replace('\n', "\r\n");
            std::fs::write(repository.root.join(name), text).unwrap();
        };
        let committed = "a\nb\nc\nd\ne\nf\n";
        write(committed);
        git(&repository, &["add", "-A"]);
        git(&repository, &["commit", "-q", "-m", "First"]);
        let now = "a\nB\nc\ne\nf\ng\n";
        write(now);

        let parts = compare::parts(committed, now);
        assert_eq!(parts.len(), 3);
        let choose = |part: usize, on| {
            let choice = Choice {
                name: name.into(),
                committed: committed.into(),
                part: parts[part].clone(),
                on,
            };
            choice.apply(&repository).unwrap();
        };
        let next = || {
            let blob = repository
                .run(&["cat-file", "blob", &format!(":{name}")])
                .unwrap();
            String::from_utf8(blob).unwrap()
        };
        choose(1, true);
        assert_eq!(next(), "a\nb\nc\ne\nf\n");
        choose(2, true);
        assert_eq!(next(), "a\nb\nc\ne\nf\ng\n");
        choose(1, false);
        assert_eq!(next(), "a\nb\nc\nd\ne\nf\ng\n");
        choose(0, true);
        choose(1, true);
        assert_eq!(next(), now);
        let status = repository.status().unwrap();
        assert!(status.changes[0].chosen.is_some() && status.changes[0].open.is_none());
        for part in 0..3 {
            choose(part, false);
        }
        assert!(!repository.status().unwrap().has_chosen());
    }
}
