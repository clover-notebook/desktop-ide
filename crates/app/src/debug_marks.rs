//! What a debugged program looks like in the code: the places where it stops, the
//! line where it is, and values beside the lines.

use std::ops::Range;
use std::rc::Rc;

use clover_debug::breakpoints::Breakpoint;
use gpui_kit::base::input::{GutterColumn, InputHitArea, LineDecoration, LineDecorationProvider};
use gpui_kit::component::input::EditorState;
use gpui_kit::{prelude::*, *};

use crate::beside;
use crate::debugger::Debugger;
use crate::document::Document;
use crate::look::{c, look};
use crate::preferences::settings;

struct Marks {
    debugger: Entity<Debugger>,
    document: WeakEntity<Document>,
}

/// Shows the marks in the editor of this document from now on.
pub fn follow(debugger: &Entity<Debugger>, document: &Entity<Document>, cx: &mut App) {
    let read = document.read(cx);
    if !is_code(read) {
        return;
    }
    let Some(editor) = read.editor().cloned() else {
        return;
    };
    let marks = Rc::new(Marks {
        debugger: debugger.clone(),
        document: document.downgrade(),
    });
    editor.update(cx, |editor, cx| {
        editor.create_line_decorations_collection(marks, cx);
    });
}

fn is_code(document: &Document) -> bool {
    matches!(document.language, "c" | "cpp")
}

/// The picture for a breakpoint.
pub fn sign(breakpoint: &Breakpoint) -> &'static str {
    if breakpoint.off {
        "marks/breakpoint-off.svg"
    } else if !breakpoint.message.is_empty() {
        "marks/breakpoint-message.svg"
    } else if !breakpoint.is_plain() {
        "marks/breakpoint-if.svg"
    } else {
        "marks/breakpoint.svg"
    }
}

impl LineDecorationProvider for Marks {
    fn has_gutter_icons(&self) -> bool {
        true
    }

    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let Some(document) = self.document.upgrade() else {
            return Vec::new();
        };
        let path = &document.read(cx).path;
        let debugger = self.debugger.read(cx);
        let look = look(cx);
        let numbers = settings(cx).editor.line_numbers;
        let here = debugger.here().filter(|(file, _)| file == path);
        let here = here.map(|(_, line)| line);
        let mut found = Vec::new();
        for breakpoint in &debugger.breakpoints {
            let row = breakpoint.line as usize - 1;
            if breakpoint.file != *path || !rows.contains(&row) || here == Some(breakpoint.line) {
                continue;
            }
            let is_dead = breakpoint.off || debugger.trouble(breakpoint).is_some();
            let color = c(if is_dead { look.muted } else { look.bad });
            let mut mark = LineDecoration::new(row).with_gutter_icon(sign(breakpoint), color);
            if !numbers {
                // The column of the signs belongs to the line numbers.
                mark = mark.with_background(color.opacity(0.13));
            }
            found.push(mark);
        }
        if let Some(line) = here {
            // The caller of the function that is running has another color.
            let is_top = debugger.picture().is_some_and(|picture| picture.frame == 0);
            let color = c(if is_top { look.warn } else { look.accent });
            let sign = match debugger.breakpoint(path, line) {
                Some(_) => "marks/here-breakpoint.svg",
                None => "marks/here.svg",
            };
            found.push(
                LineDecoration::new(line as usize - 1)
                    .with_gutter_icon(sign, color)
                    .with_background(color.opacity(0.16)),
            );
        } else if let Some((file, line)) = debugger.pointed()
            && file == path
            && debugger.breakpoint(path, line).is_none()
        {
            found.push(
                LineDecoration::new(line as usize - 1)
                    .with_gutter_icon("marks/breakpoint.svg", c(look.bad).opacity(0.35)),
            );
        }
        found
    }
}

/// The line, counted from 1, whose number or sign is at this place.
fn line_at(editor: &EditorState, position: Point<Pixels>) -> Option<u32> {
    let hit = editor.hit_test(position)?;
    match hit.area {
        // The marks of changes have clicks of their own.
        InputHitArea::Gutter {
            column: Some(GutterColumn::FoldIcons | GutterColumn::Decorations),
            ..
        } => None,
        InputHitArea::Gutter { .. } => Some(hit.row? as u32 + 1),
        _ => None,
    }
}

/// Puts the editor of a file into this, so that clicks beside the code set
/// breakpoints. `on_options` opens what a right click asks for.
pub fn around(
    editor_view: AnyElement,
    document: &Entity<Document>,
    debugger: &Entity<Debugger>,
    on_options: impl Fn(Breakpoint, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let read = document.read(cx);
    let frame = div().relative().size_full().child(editor_view);
    let Some(editor) = read.editor().filter(|_| is_code(read)).cloned() else {
        return frame.into_any_element();
    };
    let path = read.path.clone();
    let (pointed, clicked) = (debugger.clone(), debugger.clone());
    let (moved_over, clicked_in) = (editor.clone(), editor.clone());
    let clicked_path = path.clone();
    frame
        .id("code")
        .capture_any_mouse_down(move |event, window, cx| {
            let Some(line) = line_at(clicked_in.read(cx), event.position) else {
                return;
            };
            let known = clicked.read(cx).breakpoint(&clicked_path, line).cloned();
            match event.button {
                MouseButton::Left => clicked.update(cx, |debugger, cx| {
                    debugger.toggle_breakpoint(&clicked_path, line, cx);
                }),
                MouseButton::Right => {
                    let breakpoint = known.unwrap_or_else(|| Breakpoint::new(&clicked_path, line));
                    on_options(breakpoint, window, cx);
                }
                _ => return,
            }
            cx.stop_propagation();
        })
        .on_mouse_move(move |event, _, cx| {
            let line = line_at(moved_over.read(cx), event.position);
            let at = line.map(|line| (path.clone(), line));
            if pointed.read(cx).pointed() != at.as_ref().map(|(path, line)| (path.as_path(), *line))
            {
                pointed.update(cx, |debugger, cx| debugger.point_at(at, cx));
            }
        })
        .child(values(&editor, document, debugger))
        .into_any_element()
}

/// Draws the values after the code of their lines. It draws once the editor has,
/// so that they never lag behind while the code scrolls.
fn values(
    editor: &Entity<EditorState>,
    document: &Entity<Document>,
    debugger: &Entity<Debugger>,
) -> impl IntoElement {
    let (editor, document, debugger) = (editor.clone(), document.clone(), debugger.clone());
    let draw = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        let read = debugger.read(cx);
        let Some((file, here)) = read.here() else {
            return;
        };
        let Some(picture) = read.picture().filter(|_| file == document.read(cx).path) else {
            return;
        };
        let look = look(cx).clone();
        let editor = editor.read(cx);
        let mut shown = Vec::new();
        for (line, words) in &picture.beside {
            let Some(end) = beside::end_of(editor, *line as usize - 1) else {
                continue;
            };
            let color = if *line == here { look.soft } else { look.hint };
            shown.push((end, words.clone(), c(color)));
        }
        for (end, words, color) in shown {
            beside::write(words, end, color, bounds, window, cx);
        }
    };
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| draw(bounds, window, cx),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
