//! Walking through the lines of a list with the keyboard. A list is one stop of
//! Tab, however long it is, and the arrow keys choose the line. Enter and the space
//! bar then do what a click does.

use gpui_kit::{prelude::*, *};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use crate::look::{c, look};

/// Which line of a list the keyboard is on.
#[derive(Default)]
pub struct Walk {
    /// There is one for all lines, and the chosen line has it.
    focus: OnceCell<FocusHandle>,
    /// The list itself. It has the keyboard while the chosen line isn't drawn, such
    /// as after someone scrolled it away.
    around: OnceCell<FocusHandle>,
    at: Rc<Cell<usize>>,
    count: Cell<usize>,
    /// The list has to follow it.
    pub scroll: UniformListScrollHandle,
}

impl Walk {
    fn focus(&self, cx: &App) -> &FocusHandle {
        self.focus.get_or_init(|| cx.focus_handle().tab_stop(true))
    }

    fn holder(&self, cx: &App) -> &FocusHandle {
        self.around.get_or_init(|| cx.focus_handle())
    }

    /// Prepares one line, which already says what a click does.
    pub fn line(&self, index: usize, line: Stateful<Div>, cx: &App) -> Stateful<Div> {
        // Its name comes from the texts in it, unless it has one of its own.
        let line = line
            .role(Role::Button)
            .aria_position_in_set(index + 1)
            .aria_size_of_set(self.count.get());
        if self.at.get() != index {
            return line;
        }
        let accent = c(look(cx).accent);
        line.track_focus(self.focus(cx))
            .focus_visible(move |style| style.border_1().border_color(accent))
    }

    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.focus(cx).contains_focused(window, cx) || self.holder(cx).is_focused(window)
    }

    /// Whether the keyboard is on this line or on one of its buttons. Buttons that
    /// only show under the pointer show then too.
    pub fn is_on(&self, index: usize, window: &Window, cx: &App) -> bool {
        self.at.get() == index && window.last_input_was_keyboard() && self.has_keyboard(window, cx)
    }

    /// Not on one of the buttons inside of the line.
    pub fn is_at_line(&self, window: &Window) -> bool {
        self.focus.get().is_some_and(|it| it.is_focused(window))
    }

    /// A button inside of a line. Tab only stops at those of the chosen line.
    pub fn button(&self, index: usize, button: Stateful<Div>) -> Stateful<Div> {
        button.tab_stop(self.at.get() == index)
    }

    /// Goes around the list. `is_line` leaves out headings.
    pub fn around(
        &self,
        list: impl IntoElement,
        count: usize,
        is_line: impl Fn(usize) -> bool + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        self.count.set(count);
        let (top, height) = seen(&self.scroll, count);
        let has_keyboard = self.has_keyboard(window, cx);
        // Tab only reaches a line that is drawn.
        let at = match self.at.get() {
            at if !has_keyboard && !(top..top.saturating_add(height)).contains(&at) => top,
            at => at,
        };
        self.at.set(nearest(at, count, &is_line));
        let (at, scroll) = (self.at.clone(), self.scroll.clone());
        let focus = self.focus(cx).clone();
        let is_drawn = (top..top.saturating_add(height)).contains(&at.get());
        if is_drawn && self.holder(cx).is_focused(window) {
            let focus = focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        div()
            .track_focus(self.holder(cx))
            .flex_1()
            .min_h_0()
            .on_key_down(move |event, window, cx| {
                let key = &event.keystroke;
                if key.modifiers.modified() || key.modifiers.shift {
                    return;
                }
                let Some(next) = step(&key.key, at.get(), count, height, &is_line) else {
                    return;
                };
                at.set(next);
                // It can have been on a button of the line before.
                window.focus(&focus, cx);
                scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                window.refresh();
                cx.stop_propagation();
            })
            .child(list)
    }
}

/// The first line that is drawn, and how many there are.
fn seen(scroll: &UniformListScrollHandle, count: usize) -> (usize, usize) {
    let state = scroll.0.borrow();
    let Some(size) = state.last_item_size else {
        return (0, usize::MAX);
    };
    let line = f32::from(size.contents.height) / count.max(1) as f32;
    if line <= 0. {
        return (0, usize::MAX);
    }
    let top = -f32::from(state.base_handle.offset().y) / line;
    let height = f32::from(size.item.height) / line;
    (top.ceil() as usize, (height as usize).max(1))
}

fn nearest(at: usize, count: usize, is_line: &impl Fn(usize) -> bool) -> usize {
    let at = at.min(count.saturating_sub(1));
    let after = (at..count).find(|&at| is_line(at));
    after
        .or_else(|| (0..at).rev().find(|&at| is_line(at)))
        .unwrap_or(at)
}

/// The line that a key leads to. At an end it stays where it is.
fn step(
    key: &str,
    at: usize,
    count: usize,
    height: usize,
    is_line: &impl Fn(usize) -> bool,
) -> Option<usize> {
    let down = |from: usize| (from..count).find(|&at| is_line(at));
    let up = |from: usize| (0..from.min(count)).rev().find(|&at| is_line(at));
    let page = height.clamp(2, count.max(2)) - 1;
    let next = match key {
        "down" => down(at + 1),
        "up" => up(at),
        "home" => down(0),
        "end" => up(count),
        "pagedown" => down(at + page).or_else(|| up(count)),
        "pageup" => up((at + 1).saturating_sub(page)).or_else(|| down(0)),
        _ => return None,
    };
    Some(next.unwrap_or(at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn walks_from_line_to_line() {
        // 0 and 4 are headings.
        let is_line = |at: usize| !at.is_multiple_of(4);
        let go = |key, at| step(key, at, 10, 4, &is_line);
        assert_eq!(go("down", 1), Some(2));
        assert_eq!(go("down", 3), Some(5));
        assert_eq!(go("down", 9), Some(9));
        assert_eq!(go("up", 5), Some(3));
        assert_eq!(go("up", 1), Some(1));
        assert_eq!(go("home", 7), Some(1));
        assert_eq!(go("end", 1), Some(9));
        assert_eq!(go("pagedown", 2), Some(5));
        assert_eq!(go("pagedown", 9), Some(9));
        assert_eq!(go("pageup", 7), Some(3));
        assert_eq!(go("pageup", 2), Some(1));
        assert_eq!(go("a", 2), None);
        assert_eq!(step("down", 0, 0, 1, &|_| true), Some(0));
    }

    #[test]
    fn stays_on_a_line_when_the_list_gets_shorter() {
        assert_eq!(nearest(9, 4, &|_| true), 3);
        assert_eq!(nearest(0, 4, &|at| at > 0), 1);
        assert_eq!(nearest(3, 4, &|at| at < 2), 1);
        assert_eq!(nearest(5, 0, &|_| true), 0);
    }
}
