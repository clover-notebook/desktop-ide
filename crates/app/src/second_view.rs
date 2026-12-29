//! A file that is seen twice side by side. The second view is a document of its own with
//! an editor, a cursor and marks of its own, but the first one alone reads and writes the
//! file. Each edit goes from one editor to the other.

use std::ops::Range;

use gpui_kit::component::input::{EditorState, InputEvent, Rope, RopeExt};
use gpui_kit::*;

use crate::document::Document;

/// What a second view knows about the first one.
pub struct Beside {
    pub first: Entity<Document>,
    /// The editor of the first one. A file that is renamed can get another.
    editor: Entity<EditorState>,
    /// Someone wrote here last, so Undo has to begin here.
    wrote_here: bool,
    _changes: [Subscription; 2],
}

impl Beside {
    pub fn new(
        first: &Entity<Document>,
        editor: Entity<EditorState>,
        own: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Document>,
    ) -> Self {
        let there = cx.subscribe_in(&editor, window, |this, editor, event, window, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(own) = this.editor().cloned()
                && pass_on(editor, &own, window, cx)
                && let Some(beside) = &mut this.beside
            {
                beside.wrote_here = false;
            }
        });
        let here = cx.subscribe_in(own, window, |this, own, event, window, cx| {
            let Some(beside) = &mut this.beside else {
                return;
            };
            match event {
                InputEvent::Change => {
                    if pass_on(own, &beside.editor, window, cx) {
                        beside.wrote_here = true;
                    }
                }
                InputEvent::Blur => {
                    let first = beside.first.clone();
                    first.update(cx, |first, cx| first.save_when_left(cx));
                }
                _ => {}
            }
        });
        Self {
            first: first.clone(),
            editor,
            wrote_here: false,
            _changes: [there, here],
        }
    }

    /// The first view has another editor now.
    pub fn is_outdated(&self, cx: &App) -> bool {
        self.first.read(cx).editor() != Some(&self.editor)
    }

    /// The editor that knows the steps for Undo as someone made them. In the other one,
    /// each letter is a step.
    pub fn writer(&self, own: &Entity<EditorState>) -> Entity<EditorState> {
        if self.wrote_here {
            own.clone()
        } else {
            self.editor.clone()
        }
    }
}

/// Changes the other editor so that both have the same text. False if they had.
fn pass_on(
    from: &Entity<EditorState>,
    to: &Entity<EditorState>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let text = from.read(cx).text().clone();
    let before = to.read(cx).text().clone();
    if text == before {
        return false;
    }
    let (old, new) = crate::code::changed_bytes(&before, &text);
    to.update(cx, |editor, cx| {
        let cursor = editor.selected_range();
        let scroll = editor.scroll_offset();
        let lines = |rope: &Rope, at: usize| rope.offset_to_position(at).line as f32;
        // What is seen stays where it is, also when lines above it come or go.
        let top = editor.visible_row_range().map_or(0, |rows| rows.start);
        let is_above = lines(&before, old.end) < top as f32;
        let more = lines(&text, new.end) - lines(&before, old.end);
        let height = editor.line_height().unwrap_or_default();
        editor.set_selected_range(old.clone(), cx);
        editor.replace(text.slice(new.clone()).to_string(), window, cx);
        let start = after(cursor.start, &old, &new);
        let end = after(cursor.end, &old, &new);
        editor.set_selected_range(start..end, cx);
        let moved = if is_above { height * more } else { px(0.) };
        editor.set_scroll_offset(point(scroll.x, scroll.y - moved), cx);
    });
    true
}

/// Where a place is once `old` became `new`.
fn after(at: usize, old: &Range<usize>, new: &Range<usize>) -> usize {
    if at <= old.start {
        at
    } else if at >= old.end {
        at - old.end + new.end
    } else {
        old.start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn keeps_places() {
        let (old, new) = (4..7, 4..5);
        let places = [0, 4, 5, 7, 9].map(|at| after(at, &old, &new));
        assert_eq!(places, [0, 4, 4, 5, 7]);
        assert_eq!(after(4, &(4..4), &(4..9)), 4);
    }
}
