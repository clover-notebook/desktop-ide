//! What a debugged program looks like in the code: the places where it stops, the
//! line where it is, and values beside the lines.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_debug::breakpoints::Breakpoint;
use gpui_kit::base::input::{GutterColumn, InputHitArea, LineDecoration, LineDecorationProvider};
use gpui_kit::component::input::EditorState;
use gpui_kit::{prelude::*, *};

use crate::beside;
use crate::breakpoint_form;
use crate::debugger::Debugger;
use crate::document::Document;
use crate::look::{c, look};
use crate::notebook::NotebookView;
use crate::preferences::settings;
use crate::test_signs;

struct Marks {
    debugger: Entity<Debugger>,
    place: Place,
}

/// Says which file an editor shows now, or which cell of a notebook. It has none
/// when nothing in it can run.
#[derive(Clone)]
pub struct Place(Rc<Named>);

type Named = dyn Fn(&App) -> Option<PathBuf>;

impl Place {
    pub fn of_file(document: &Entity<Document>) -> Self {
        let document = document.downgrade();
        Self(Rc::new(move |cx| {
            let document = document.upgrade()?;
            let document = document.read(cx);
            document.path_of_code().map(ToOwned::to_owned)
        }))
    }

    /// Also for a file without code.
    pub fn of_text(document: &Entity<Document>) -> Self {
        let document = document.downgrade();
        Self(Rc::new(move |cx| {
            Some(document.upgrade()?.read(cx).path.clone())
        }))
    }

    pub fn path(&self, cx: &App) -> Option<PathBuf> {
        (self.0)(cx)
    }

    pub fn of_cell(notebook: WeakEntity<NotebookView>, cell: u64) -> Self {
        Self(Rc::new(move |cx| {
            notebook.upgrade()?.read(cx).path_of_code(cell)
        }))
    }
}

/// The debugger, for the editors of cells, which know nothing of the window.
struct Shared(Entity<Debugger>);

impl Global for Shared {}

pub fn share(debugger: &Entity<Debugger>, cx: &mut App) {
    cx.set_global(Shared(debugger.clone()));
}

/// Whether the program stands still, so that it can't wait for someone to type.
pub fn is_paused(cx: &App) -> bool {
    let shared = cx.try_global::<Shared>();
    shared.is_some_and(|Shared(debugger)| debugger.read(cx).picture().is_some())
}

/// Whether a line has a sign of the debugger.
pub fn has_sign(path: &Path, line: u32, cx: &App) -> bool {
    let shared = cx.try_global::<Shared>();
    shared.is_some_and(|Shared(debugger)| {
        let debugger = debugger.read(cx);
        debugger.breakpoint(path, line).is_some() || debugger.here() == Some((path, line))
    })
}

/// Whether the pointer is where a click sets a breakpoint in this line.
pub fn is_pointed(path: &Path, line: u32, cx: &App) -> bool {
    let shared = cx.try_global::<Shared>();
    shared.is_some_and(|Shared(debugger)| debugger.read(cx).pointed() == Some((path, line)))
}

/// Whether the pointer is beside the code, where the toolkit takes it for the first
/// word of the line.
pub fn is_beside_code(cx: &App) -> bool {
    let shared = cx.try_global::<Shared>();
    let is_at_number = shared.is_some_and(|Shared(it)| it.read(cx).pointed().is_some());
    is_at_number || test_signs::is_pointed(cx)
}

pub fn point_at_nothing(cx: &mut App) {
    let shared = cx.try_global::<Shared>();
    let debugger = shared.map(|Shared(debugger)| debugger.clone());
    if let Some(debugger) = debugger.filter(|it| it.read(cx).pointed().is_some()) {
        debugger.update(cx, |debugger, cx| debugger.point_at(None, cx));
    }
}

/// Shows the marks in this editor from now on.
pub fn follow(
    debugger: &Entity<Debugger>,
    editor: &Entity<EditorState>,
    place: Place,
    cx: &mut App,
) {
    let marks = Rc::new(Marks {
        debugger: debugger.clone(),
        place,
    });
    editor.update(cx, |editor, cx| {
        editor.create_line_decorations_collection(marks, cx);
    });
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
        let Some(path) = &self.place.path(cx) else {
            return Vec::new();
        };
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

/// Puts an editor into this, so that clicks beside the code set breakpoints. A right
/// click asks for their options.
pub fn around(
    editor_view: AnyElement,
    editor: &Entity<EditorState>,
    path: Option<PathBuf>,
    cx: &App,
) -> AnyElement {
    let shared = cx.try_global::<Shared>();
    let Some((Shared(debugger), path)) = shared.zip(path) else {
        return editor_view;
    };
    let frame = div().relative().size_full().child(editor_view);
    let (pointed, clicked) = (debugger.clone(), debugger.clone());
    let (moved_over, clicked_in) = (editor.clone(), editor.clone());
    let (clicked_path, shown_path) = (path.clone(), path.clone());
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
                    breakpoint_form::open(clicked.clone(), breakpoint, window, cx);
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
        .child(values(editor, shown_path, debugger))
        .into_any_element()
}

/// Draws the values after the code of their lines. It draws once the editor has,
/// so that they never lag behind while the code scrolls.
fn values(
    editor: &Entity<EditorState>,
    path: PathBuf,
    debugger: &Entity<Debugger>,
) -> impl IntoElement {
    let (editor, debugger) = (editor.clone(), debugger.clone());
    let draw = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        let read = debugger.read(cx);
        let Some((file, here)) = read.here() else {
            return;
        };
        let Some(picture) = read.picture().filter(|_| *file == *path) else {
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
