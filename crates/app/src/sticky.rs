//! The first lines of the function, the class and the loops around the visible code stay at
//! the top while it scrolls.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use clover_page::Styles;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{EditorState, InputEvent, RopeExt};
use gpui_kit::{prelude::*, *};

use crate::brackets::named_blocks;
use crate::look::{self, c, look, zoom};
use crate::preferences::settings;

/// More would leave too little room for the code.
const MOST: usize = 5;

/// Longer lines are cut.
const LONGEST: usize = 400;

/// Looking through a longer text for every letter would make typing slow.
const LONG: usize = 256 * 1024;

/// How long nobody types before a long text is read.
const PAUSE: Duration = Duration::from_millis(200);

/// Between the line numbers and the code.
const GUTTER: f32 = 24.;

pub struct Sticky {
    editor: WeakEntity<EditorState>,
    language: &'static str,
    /// The first and the last line of each block.
    blocks: Vec<Range<usize>>,
    /// The colors of the lines that were shown.
    colors: RefCell<HashMap<String, Styles>>,
    reading: Option<Task<()>>,
    _changes: Subscription,
}

/// Shows these lines above an editor from now on.
pub fn follow(
    editor: &Entity<EditorState>,
    language: &'static str,
    cx: &mut App,
) -> Entity<Sticky> {
    cx.new(|cx| {
        let changes = cx.subscribe(editor, |this: &mut Sticky, editor, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.read(&editor, cx);
            }
        });
        let mut sticky = Sticky {
            editor: editor.downgrade(),
            language,
            blocks: Vec::new(),
            colors: RefCell::default(),
            reading: None,
            _changes: changes,
        };
        sticky.read(editor, cx);
        sticky
    })
}

impl Sticky {
    fn read(&mut self, editor: &Entity<EditorState>, cx: &mut Context<Self>) {
        let text = editor.read(cx).text().clone();
        if text.len() < LONG {
            self.reading = None;
            self.blocks = named_blocks(&text.to_string(), "//");
            return cx.notify();
        }
        self.reading = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let read = async move { named_blocks(&text.to_string(), "//") };
            let blocks = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                this.blocks = blocks;
                cx.notify();
            });
        }));
    }

    /// The lines to show, from the top, and how high one is.
    fn lines(&self, frame: Bounds<Pixels>, cx: &App) -> Option<(Vec<usize>, Pixels)> {
        let editor = self.editor.upgrade()?;
        let editor = editor.read(cx);
        let height = editor.line_height()?;
        let tops = editor
            .visible_row_range()?
            .take(3 * MOST)
            .filter_map(|row| {
                let start = editor.text().line_start_offset(row);
                Some((row, editor.range_to_bounds(&(start..start))?.top()))
            });
        let tops: Vec<(usize, Pixels)> = tops.collect();
        // Which line is behind a place at the top.
        let behind = |index: usize| {
            // There is some space above the first line.
            let y = frame.top() + height * (index as f32 + 0.6);
            let mut above = tops.iter().rev().filter(|(_, top)| *top <= y);
            above.next().map(|(row, _)| *row)
        };
        // The line that someone writes in is never covered.
        let cursor = editor.cursor_position().line as usize;
        let lines = choose(&self.blocks, behind, cursor);
        (!lines.is_empty()).then_some((lines, height))
    }

    fn colors_of(&self, line: &str, cx: &App) -> Styles {
        let mut known = self.colors.borrow_mut();
        if known.len() > 500 {
            known.clear();
        }
        let colors = known.entry(line.to_owned());
        colors
            .or_insert_with(|| look::colored(self.language, line, &cx.theme().highlight_theme))
            .clone()
    }

    fn draw(&self, frame: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let Some((lines, height)) = self.lines(frame, cx) else {
            return;
        };
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let look = look(cx).clone();
        let editor = editor.read(cx);
        let text = editor.text().clone();
        let Some(first) = editor.visible_row_range().map(|rows| rows.start) else {
            return;
        };
        let start = text.line_start_offset(first);
        let Some(left) = editor.range_to_bounds(&(start..start)).map(|it| it.left()) else {
            return;
        };
        let size = px(f32::from(settings(cx).editor.font_size) * zoom(cx));
        let tab = " ".repeat(settings(cx).editor.tab_width.into());
        let code = left - editor.scroll_offset().x;
        let shown = Bounds::new(
            frame.origin,
            gpui_kit::size(frame.size.width, height * lines.len() as f32),
        );
        let inner = Bounds::from_corners(point(code, shown.top()), shown.bottom_right());
        window.paint_quad(fill(shown, c(look.bg)));
        let system = window.text_system().clone();
        let run = |len: usize, color: Hsla| TextRun {
            len,
            font: look.code_font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        for (index, line) in lines.iter().enumerate() {
            let y = frame.top() + height * index as f32;
            if settings(cx).editor.line_numbers {
                let number = (line + 1).to_string();
                let run = run(number.len(), c(look.hint));
                let number = system.shape_line(number.into(), size, &[run], None);
                let x = code - px(GUTTER * zoom(cx)) - number.width;
                let _ = number.paint(point(x, y), height, TextAlign::Left, None, window, cx);
            }
            let words: String = text.slice_line(*line).chars().take(LONGEST).collect();
            let words = words.trim_end().replace('\t', &tab);
            let mut runs = Vec::new();
            let mut at = 0;
            for (range, style) in self.colors_of(&words, cx) {
                if range.start < at || range.end > words.len() {
                    continue;
                }
                runs.push(run(range.start - at, c(look.fg)));
                runs.push(run(range.len(), rgb(style.color).into()));
                at = range.end;
            }
            runs.push(run(words.len() - at, c(look.fg)));
            runs.retain(|run| run.len > 0);
            let words = system.shape_line(words.into(), size, &runs, None);
            window.with_content_mask(Some(ContentMask { bounds: inner }), |window| {
                let _ = words.paint(point(left, y), height, TextAlign::Left, None, window, cx);
            });
        }
        let edge = Bounds::new(
            point(shown.left(), shown.bottom() - px(1.)),
            gpui_kit::size(shown.size.width, px(1.)),
        );
        window.paint_quad(fill(edge, c(look.line)));
    }
}

/// Each line that is shown covers another one, which decides if one more is needed.
fn choose(
    blocks: &[Range<usize>],
    behind: impl Fn(usize) -> Option<usize>,
    cursor: usize,
) -> Vec<usize> {
    let mut lines = Vec::new();
    let top = behind(0);
    while lines.len() < MOST {
        let Some(line) = behind(lines.len()) else {
            break;
        };
        if top.is_some_and(|top| cursor >= top) && line >= cursor {
            break;
        }
        let after = lines.last().map_or(0, |last| last + 1);
        let mut around = blocks.iter().filter(|block| block.start >= after);
        let Some(next) = around.find(|block| block.start < line && line < block.end) else {
            break;
        };
        lines.push(next.start);
    }
    lines
}

/// Puts an editor into this, which has the lines above it.
pub fn around(view: AnyElement, sticky: &Entity<Sticky>, cx: &App) -> AnyElement {
    if !settings(cx).editor.sticky_lines {
        return view;
    }
    let (looked, drawn) = (sticky.clone(), sticky.clone());
    div()
        .relative()
        .size_full()
        .child(view)
        .child(
            canvas(
                move |bounds, window, cx| {
                    let (lines, height) = looked.read(cx).lines(bounds, cx)?;
                    let size = size(bounds.size.width, height * lines.len() as f32);
                    let place = Bounds::new(bounds.origin, size);
                    Some(window.insert_hitbox(place, HitboxBehavior::BlockMouseExceptScroll))
                },
                move |bounds, hitbox, window, cx| {
                    drawn.update(cx, |sticky, cx| sticky.draw(bounds, window, cx));
                    let Some(hitbox) = hitbox else { return };
                    window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || event.button != MouseButton::Left
                            || !hitbox.is_hovered(window)
                        {
                            return;
                        }
                        cx.stop_propagation();
                        go(&drawn, event.position.y - bounds.top(), bounds, window, cx);
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}

/// Goes to the line that is shown at this height.
fn go(
    sticky: &Entity<Sticky>,
    y: Pixels,
    frame: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let read = sticky.read(cx);
    let Some((lines, height)) = read.lines(frame, cx) else {
        return;
    };
    let line = lines.get((y / height) as usize).copied();
    let Some((line, editor)) = line.zip(read.editor.upgrade()) else {
        return;
    };
    editor.update(cx, |editor, cx| {
        let start = editor.text().line_start_offset(line);
        let row = editor.text().slice_line(line).to_string();
        let start = start + row.len() - row.trim_start().len();
        let place = editor.text().offset_to_position(start);
        editor.set_cursor_position(place, window, cx);
        editor.focus(window, cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn chooses_the_lines_above() {
        let blocks = [0..50, 2..20, 5..10, 22..40];
        let at = |top: usize, cursor: usize| choose(&blocks, |index| Some(top + index), cursor);
        assert!(at(0, 90).is_empty());
        assert_eq!(at(1, 90), [0]);
        assert_eq!(at(2, 90), [0, 2]);
        assert_eq!(at(6, 0), [0, 2, 5]);
        // The last lines of a block need no first line anymore.
        assert_eq!(at(9, 0), [0, 2]);
        assert_eq!(at(19, 0), [0]);
        assert!(at(60, 0).is_empty());
        // The cursor isn't covered.
        assert_eq!(at(6, 7), [0]);
        assert!(at(6, 6).is_empty());
    }
}
