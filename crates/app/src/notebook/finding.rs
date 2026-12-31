//! Finding and replacing in all cells of a notebook together.

use std::ops::Range;

use clover_words::{plural, t};
use clover_workspace::search::{self, Query};
use gpui_kit::component::input::{
    Input, InputEvent, InputState, RangeDecoration, RangeDecorationStyle,
};
use gpui_kit::{prelude::*, *};

use super::NotebookView;
use crate::look::{c, look, u};
use crate::widgets::{Reachable, column, hint, icon, icon_button, row, text};

/// More matches than anyone goes through.
const MOST_MATCHES: usize = 10_000;

pub struct Finder {
    is_open: bool,
    words: Entity<InputState>,
    other: Entity<InputState>,
    query: Query,
    /// The cell and the part of its text.
    matches: Vec<(u64, Range<usize>)>,
    /// The one that is selected.
    at: Option<usize>,
}

impl Finder {
    pub fn new(window: &mut Window, cx: &mut Context<NotebookView>) -> Self {
        let words = cx.new(|cx| InputState::new(window, cx).placeholder(t("Find in all cells")));
        let other = cx.new(|cx| InputState::new(window, cx).placeholder(t("Replace with")));
        cx.subscribe_in(&words, window, |this, _, event, window, cx| match event {
            InputEvent::Change => {
                this.find(cx);
                this.go_to_match(true, true, window, cx);
            }
            InputEvent::PressEnter { shift, .. } => this.go_to_match(!shift, false, window, cx),
            _ => {}
        })
        .detach();
        cx.subscribe_in(&other, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.replace_match(window, cx);
            }
        })
        .detach();
        Self {
            is_open: false,
            words,
            other,
            query: Query::default(),
            matches: Vec::new(),
            at: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.is_open
    }
}

impl NotebookView {
    /// Opens the bar, with the selected text if it is part of one line.
    pub fn open_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.editor(cx).and_then(|editor| {
            let editor = editor.read(cx);
            let text = editor.text().to_string();
            text.get(editor.selected_range()).map(str::to_owned)
        });
        self.finder.is_open = true;
        let chosen = chosen.filter(|text| !text.is_empty() && !text.contains('\n'));
        self.finder.words.update(cx, |words, cx| {
            if let Some(chosen) = chosen {
                words.set_value(chosen, window, cx);
            }
            words.focus(window, cx);
            let end = words.value().len();
            words.set_selected_range(0..end, cx);
        });
        self.find(cx);
        cx.notify();
    }

    pub(super) fn close_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finder.is_open = false;
        self.finder.matches.clear();
        self.finder.at = None;
        self.mark_matches(cx);
        self.focus(window, cx);
    }

    /// Goes on with the words of before, also without the bar. False if there are none.
    pub fn find_again(
        &mut self,
        is_forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.finder.words.read(cx).value().is_empty() {
            return false;
        }
        let was_open = std::mem::replace(&mut self.finder.is_open, true);
        if !was_open {
            self.find(cx);
        }
        self.go_to_match(is_forward, false, window, cx);
        if !was_open {
            self.close_finder(window, cx);
        }
        true
    }

    /// Looks through all cells again, after the words or the cells changed.
    pub(super) fn find(&mut self, cx: &mut Context<Self>) {
        if !self.finder.is_open {
            return;
        }
        self.finder.query.text = self.finder.words.read(cx).value().to_string();
        self.finder.matches.clear();
        self.finder.at = None;
        if self.finder.query.text.is_empty() {
            return self.mark_matches(cx);
        }
        let Ok(expression) = self.finder.query.compile() else {
            return;
        };
        for cell in &self.cells {
            let left = MOST_MATCHES - self.finder.matches.len();
            let found = search::find(&expression, &cell.source(cx), left);
            let found = found.into_iter().map(|found| (cell.id, found.range));
            self.finder.matches.extend(found);
        }
        // The one that is selected already, from before the change.
        let place = self.cursor(cx);
        let matches = &self.finder.matches;
        self.finder.at = matches
            .iter()
            .position(|(cell, range)| (*cell, range.clone()) == place);
        self.mark_matches(cx);
    }

    /// Colors the matches in all editors, the chosen one more than the others. The
    /// editors' own marks would show a chosen one in each cell.
    pub(super) fn mark_matches(&self, cx: &mut Context<Self>) {
        let accent = c(look(cx).accent);
        let chosen = self.finder.at.map(|at| &self.finder.matches[at]);
        for cell in &self.cells {
            let Some(marks) = &cell.marks else { continue };
            let matches = &self.finder.matches;
            let from = matches.partition_point(|(id, _)| {
                // They are in the order of the cells.
                self.index_of(*id) < self.index_of(cell.id)
            });
            let here = matches[from..].iter().take_while(|(id, _)| *id == cell.id);
            let shown = here.map(|found| {
                let strength = if Some(found) == chosen { 0.5 } else { 0.18 };
                RangeDecoration::new(found.1.clone())
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(accent.opacity(strength))
            });
            marks.set(shown.collect(), cx);
        }
        cx.notify();
    }

    /// The chosen cell and what is selected there.
    fn cursor(&self, cx: &App) -> (u64, Range<usize>) {
        let editor = self.editor(cx);
        let range = editor.map_or(0..0, |editor| editor.read(cx).selected_range());
        (self.active, range)
    }

    /// Selects the next match after the cursor, or the one before it. With `stays`,
    /// the one at the cursor counts too, so that it doesn't jump while someone types.
    fn go_to_match(
        &mut self,
        forward: bool,
        stays: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.finder.matches.is_empty() {
            return;
        }
        let (active, range) = self.cursor(cx);
        let from = self.index_of(active).unwrap_or(0);
        let place =
            |(cell, range): &(u64, Range<usize>)| (self.index_of(*cell).unwrap_or(0), range.start);
        let count = self.finder.matches.len();
        let mut places = self.finder.matches.iter().map(place);
        let next = if forward {
            let is_after = |place| match self.finder.at {
                _ if stays => place >= (from, range.start),
                Some(_) => place > (from, range.start),
                None => place >= (from, range.end),
            };
            places.position(is_after).unwrap_or(0)
        } else {
            let before = places.take_while(|&place| place < (from, range.start));
            before.count().checked_sub(1).unwrap_or(count - 1)
        };
        self.finder.at = Some(next);
        let (cell, range) = self.finder.matches[next].clone();
        let Some(index) = self.index_of(cell) else {
            return;
        };
        if cell != active
            && let Some(editor) = self.editor(cx)
        {
            // Only one match looks selected.
            editor.update(cx, |editor, cx| {
                let start = editor.selected_range().start;
                editor.set_selected_range(start..start, cx);
            });
        }
        // A page doesn't show where the match is. But the first letters of what someone
        // types are in many pages.
        self.cells[index].is_edited |= !stays;
        self.go_to(index, cx);
        // The keyboard stays in the bar.
        self.wants_focus = None;
        let editor = self.make_editor(index, window, cx);
        editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
        if !self.is_rendered(&self.cells[index]) {
            self.show_cursor(cell, window, cx);
        }
        self.mark_matches(cx);
    }

    fn replace_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.finder.at else {
            return self.go_to_match(true, true, window, cx);
        };
        let (cell, range) = self.finder.matches[at].clone();
        self.replace(cell, vec![range], window, cx);
        self.find(cx);
        self.go_to_match(true, true, window, cx);
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find(cx);
        let matches = std::mem::take(&mut self.finder.matches);
        for cells in matches.chunk_by(|a, b| a.0 == b.0) {
            let ranges = cells.iter().map(|(_, range)| range.clone()).collect();
            self.replace(cells[0].0, ranges, window, cx);
        }
        self.find(cx);
    }

    /// Puts the other words in place of these parts of a cell, in one step for Undo.
    fn replace(
        &mut self,
        cell: u64,
        ranges: Vec<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(index), Some(first), Some(last)) =
            (self.index_of(cell), ranges.first(), ranges.last())
        else {
            return;
        };
        let other = self.finder.other.read(cx).value().to_string();
        let source = self.cells[index].source(cx);
        let whole = first.start..last.end;
        let mut text = String::new();
        let mut from = whole.start;
        for range in &ranges {
            text.push_str(&source[from..range.start]);
            text.push_str(&other);
            from = range.end;
        }
        let editor = self.make_editor(index, window, cx);
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(whole, cx);
            editor.replace(text, window, cx);
        });
    }

    pub(super) fn render_finder(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.finder.is_open {
            return None;
        }
        let look = look(cx).clone();
        let count = match (self.finder.at, self.finder.matches.len()) {
            _ if self.finder.query.text.is_empty() => String::new(),
            (_, 0) => t("Nothing found").to_owned(),
            (Some(at), count) => t!("{at} of {count}", at = at + 1, count),
            (None, count) => plural(count, "{count} match", "{count} matches", &[]),
        };
        let field = |input: &Entity<InputState>, sign: &str| {
            row()
                .w(u(260.))
                .h(u(28.))
                .px(u(8.))
                .gap(u(6.))
                .rounded(u(6.))
                .border_1()
                .border_color(c(look.line))
                .bg(c(look.field))
                .child(icon(sign, 13., look.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(input).appearance(false).bordered(false)),
                )
        };
        let is_exact = self.finder.query.match_case;
        let hover = c(look.hover);
        let case = row()
            .id("find-case")
            .justify_center()
            .size(u(26.))
            .rounded(u(5.))
            .role(Role::CheckBox)
            .reachable(cx)
            .aria_label(t("Match case"))
            .tooltip(hint(t("Match case")))
            .hover(move |style| style.bg(hover))
            .when(is_exact, |button| button.bg(c(look.accent).opacity(0.18)))
            .child(
                text("Aa", 12., if is_exact { look.accent } else { look.muted })
                    .font(look.code_font.clone()),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.finder.query.match_case ^= true;
                this.find(cx);
            }));
        let step = |name: &'static str, sign, words, forward: bool| {
            icon_button(name, sign, words, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.go_to_match(forward, false, window, cx);
            }))
        };
        let find = row()
            .gap(u(6.))
            .child(field(&self.finder.words, "search"))
            .child(case)
            .child(step("find-back", "arrow-up", t("Previous match"), false))
            .child(step("find-next", "arrow-down", t("Next match"), true))
            .child(text(count, 12., look.muted).min_w(u(90.)));
        let button = |name: &'static str, words: &'static str| {
            row()
                .id(name)
                .role(Role::Button)
                .reachable(cx)
                .aria_label(words)
                .h(u(26.))
                .px(u(9.))
                .rounded(u(6.))
                .border_1()
                .border_color(c(look.line))
                .hover(move |style| style.bg(hover))
                .child(text(words, 12., look.soft))
        };
        let replace = row()
            .gap(u(6.))
            .child(field(&self.finder.other, "replace"))
            .child(
                button("replace", t("Replace")).on_click(cx.listener(|this, _, window, cx| {
                    this.replace_match(window, cx);
                })),
            )
            .child(
                button("replace-all", t("Replace all")).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.replace_all(window, cx);
                    },
                )),
            );
        let close = icon_button("find-close", "x", t("Close"), cx)
            .on_click(cx.listener(|this, _, window, cx| this.close_finder(window, cx)));
        let bar = row()
            .flex_none()
            .items_start()
            .justify_between()
            .px(u(12.))
            .py(u(8.))
            .border_b_1()
            .border_color(c(look.edge))
            .bg(c(look.bar))
            .child(column().gap(u(6.)).child(find).child(replace))
            .child(close);
        Some(bar.into_any_element())
    }
}
