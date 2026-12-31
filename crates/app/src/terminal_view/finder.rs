//! The small bar that finds words in the output of a terminal.

use clover_run::screen::{Match, Screen};
use clover_words::{plural, t};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use super::TerminalView;
use crate::look::{Look, c, look, u};
use crate::widgets::{Reachable, hint, icon, icon_button, row, text};

pub struct Finder {
    words: Entity<InputState>,
    match_case: bool,
    found: Vec<Match>,
    /// The one that is shown.
    at: Option<usize>,
    _changes: Subscription,
}

impl TerminalView {
    /// Opens the bar, with the selected text if it is part of one line.
    pub fn open_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = &self.terminal else {
            return;
        };
        let chosen = terminal.selected_text();
        let chosen = chosen.filter(|text| !text.trim().is_empty() && !text.contains('\n'));
        let finder = self.finder.get_or_insert_with(|| {
            let words = t("Find in the output");
            let words = cx.new(|cx| InputState::new(window, cx).placeholder(words));
            let changes = cx.subscribe(&words, |this, _, event, cx| match event {
                InputEvent::Change => {
                    this.find_words(cx);
                    this.go_to_match(false, cx);
                }
                InputEvent::PressEnter { shift, .. } => this.go_to_match(*shift, cx),
                _ => {}
            });
            Finder {
                words,
                match_case: false,
                found: Vec::new(),
                at: None,
                _changes: changes,
            }
        });
        finder.words.update(cx, |words, cx| {
            if let Some(chosen) = chosen {
                words.set_value(chosen, window, cx);
            }
            words.focus(window, cx);
            let end = words.value().len();
            words.set_selected_range(0..end, cx);
        });
        self.find_words(cx);
        cx.notify();
    }

    fn close_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finder = None;
        self.focus(window, cx);
        cx.notify();
    }

    /// Looks again, because of other words or more output.
    pub(super) fn find_words(&mut self, cx: &mut Context<Self>) {
        let Some(finder) = &mut self.finder else {
            return;
        };
        let words = finder.words.read(cx).value();
        let shown = finder.at.and_then(|at| finder.found.get(at)).copied();
        let terminal = self.terminal.as_ref();
        finder.found = terminal
            .map(|terminal| terminal.find(&words, finder.match_case))
            .unwrap_or_default();
        finder.at = shown.and_then(|shown| finder.found.iter().position(|it| *it == shown));
        cx.notify();
    }

    /// Output is read from its end, so the last one comes first.
    fn go_to_match(&mut self, is_down: bool, cx: &mut Context<Self>) {
        let (Some(finder), Some(terminal)) = (&mut self.finder, &self.terminal) else {
            return;
        };
        let count = finder.found.len();
        if count == 0 {
            return;
        }
        let next = match (finder.at, is_down) {
            (None, _) => count - 1,
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
        };
        finder.at = Some(next);
        terminal.show_line(finder.found[next].from.0);
        cx.notify();
    }

    /// Goes behind the letters.
    pub(super) fn paint_matches(&self, screen: &Screen, look: &Look, window: &mut Window) {
        let Some(finder) = &self.finder else {
            return;
        };
        let first = screen.history.saturating_sub(screen.scrolled);
        let last = first + screen.lines.len();
        let from = finder.found.partition_point(|it| it.to.0 < first);
        let seen = finder.found[from..]
            .iter()
            .take_while(|it| it.from.0 < last);
        for (index, found) in seen.enumerate() {
            let strength = if finder.at == Some(from + index) {
                0.5
            } else {
                0.2
            };
            for (corner, width) in self.on_screen(found, screen) {
                let place = Bounds::new(corner, size(width, self.cell.height));
                window.paint_quad(fill(place, c(look.warn).opacity(strength)));
            }
        }
    }

    pub(super) fn render_finder(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let finder = self.finder.as_ref()?;
        let look = look(cx).clone();
        let count = match (finder.at, finder.found.len()) {
            _ if finder.words.read(cx).value().is_empty() => String::new(),
            (_, 0) => t("Nothing found").to_owned(),
            (Some(at), count) => t!("{at} of {count}", at = at + 1, count),
            (None, count) => plural(count, "{count} match", "{count} matches", &[]),
        };
        let is_exact = finder.match_case;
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
                if let Some(finder) = &mut this.finder {
                    finder.match_case ^= true;
                }
                this.find_words(cx);
            }));
        let step = |name: &'static str, sign, words, is_down: bool| {
            icon_button(name, sign, words, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.go_to_match(is_down, cx)))
        };
        let close = icon_button("find-close", "x", t("Close"), cx)
            .on_click(cx.listener(|this, _, window, cx| this.close_finder(window, cx)));
        let bar = row()
            .id("find-in-terminal")
            .absolute()
            .top(u(6.))
            .right(u(10.))
            .gap(u(4.))
            .p(u(5.))
            .rounded(u(9.))
            .border_1()
            .border_color(c(look.edge))
            .bg(look.floating())
            .shadow_md()
            .occlude()
            .cursor_default()
            // The field keeps Escape for itself otherwise.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_finder(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                row()
                    .w(u(210.))
                    .h(u(28.))
                    .px(u(8.))
                    .gap(u(6.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(c(look.line))
                    .bg(c(look.field))
                    .child(icon("search", 13., look.muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&finder.words).appearance(false).bordered(false)),
                    ),
            )
            .child(case)
            .child(step("find-back", "arrow-up", t("Previous match"), false))
            .child(step("find-next", "arrow-down", t("Next match"), true))
            .child(text(count, 12., look.muted).min_w(u(80.)))
            .child(close);
        Some(bar)
    }

    /// Whether someone writes or reads here.
    pub fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }
}
