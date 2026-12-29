//! The signs beside the tests of a file: a click runs one, and afterwards the sign says
//! how it went.

use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use clover_tests::find::{in_file, together};
use clover_tests::{Framework, Test};
use clover_words::t;
use gpui_kit::base::input::{GutterColumn, InputHitArea, LineDecoration, LineDecorationProvider};
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::{prelude::*, *};

use crate::bookmarks::Bookmarks;
use crate::debug_marks::{self, Place};
use crate::look::{c, look};
use crate::tests_panel::{TestsEvent, TestsPanel};
use crate::widgets::hint;

pub struct TestSigns {
    editor: WeakEntity<EditorState>,
    place: Place,
    panel: Entity<TestsPanel>,
    bookmarks: Entity<Bookmarks>,
    /// As the text is now, also before it is saved.
    tests: Vec<Test>,
    /// The line of the sign under the pointer.
    pointed: Option<u32>,
    reading: Option<Task<()>>,
    _events: Subscription,
}

/// Whether the pointer is on such a sign, in any editor.
struct Pointed(bool);

impl Global for Pointed {}

pub fn is_pointed(cx: &App) -> bool {
    cx.try_global::<Pointed>().is_some_and(|pointed| pointed.0)
}

impl TestSigns {
    pub fn has_any(&self) -> bool {
        !self.tests.is_empty()
    }
}

struct Marks(WeakEntity<TestSigns>);

/// Shows the signs in this editor from now on.
pub fn follow(
    editor: &Entity<EditorState>,
    place: Place,
    panel: &Entity<TestsPanel>,
    bookmarks: &Entity<Bookmarks>,
    cx: &mut App,
) -> Entity<TestSigns> {
    let signs = cx.new(|cx| {
        let events = cx.subscribe(editor, |this: &mut TestSigns, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.on_change(cx);
            }
        });
        let mut signs = TestSigns {
            editor: editor.downgrade(),
            place,
            panel: panel.clone(),
            bookmarks: bookmarks.clone(),
            tests: Vec::new(),
            pointed: None,
            reading: None,
            _events: events,
        };
        signs.read(cx);
        signs
    });
    let marks = Rc::new(Marks(signs.downgrade()));
    editor.update(cx, |editor, cx| {
        editor.create_line_decorations_collection(marks, cx);
    });
    signs
}

/// The tests that a text has. A program that is one test as a whole has no line for a
/// sign.
fn tests_in(path: &Path, text: &str) -> Vec<Test> {
    let read = in_file(path, text).map(|read| (path, read));
    let mut found = together(read.into_iter().collect());
    let found = found.pop().map(|(_, found)| found);
    let found = found.filter(|found| found.framework != Framework::Plain);
    found.map(|found| found.tests).unwrap_or_default()
}

/// Looking through a longer text for every letter would make typing slow.
const LONG: usize = 256 * 1024;

/// How long nobody types before a long text is read.
const PAUSE: Duration = Duration::from_millis(200);

impl TestSigns {
    fn on_change(&mut self, cx: &mut Context<Self>) {
        let Some((editor, path)) = self.editor.upgrade().zip(self.place.path(cx)) else {
            return;
        };
        if editor.read(cx).text().len() < LONG {
            return self.read(cx);
        }
        self.reading = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let text = editor.read_with(cx, |editor, _| editor.text().clone());
            let read = async move { tests_in(&path, &text.to_string()) };
            let tests = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                this.tests = tests;
                cx.notify();
            });
        }));
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some((editor, path)) = self.editor.upgrade().zip(self.place.path(cx)) else {
            return;
        };
        self.tests = tests_in(&path, &editor.read(cx).text().to_string());
        cx.notify();
    }

    /// The test whose sign is in this line, unless something else has the place.
    fn test_at(&self, path: &Path, line: u32, cx: &App) -> Option<&Test> {
        let test = self.tests.iter().find(|test| test.line == line)?;
        let is_taken = debug_marks::has_sign(path, line, cx)
            || self.bookmarks.read(cx).at(path, line).is_some();
        (!is_taken).then_some(test)
    }

    /// The test whose sign is at this place of the window.
    fn test_under(&self, position: Point<Pixels>, cx: &App) -> Option<&Test> {
        let editor = self.editor.upgrade()?;
        let hit = editor.read(cx).hit_test(position)?;
        let InputHitArea::Gutter {
            column: Some(GutterColumn::Icons),
            ..
        } = hit.area
        else {
            return None;
        };
        self.test_at(&self.place.path(cx)?, hit.row? as u32 + 1, cx)
    }
}

impl LineDecorationProvider for Marks {
    fn has_gutter_icons(&self) -> bool {
        true
    }

    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let Some(signs) = self.0.upgrade() else {
            return Vec::new();
        };
        let signs = signs.read(cx);
        let Some(path) = signs.place.path(cx) else {
            return Vec::new();
        };
        let panel = signs.panel.read(cx);
        let shown = signs.tests.iter().filter(|test| {
            let is_near = rows.contains(&(test.line as usize - 1));
            is_near
                && signs.test_at(&path, test.line, cx).is_some()
                && !debug_marks::is_pointed(&path, test.line, cx)
        });
        let shown = shown.map(|test| {
            let is_pointed = signs.pointed == Some(test.line);
            let known = panel.sign_of(&path, &test.full_name(), cx);
            // Under the pointer it shows what a click does.
            let (name, color) = known
                .filter(|_| !is_pointed)
                .unwrap_or(("play", look(cx).accent));
            let sign = format!("icons/{name}.svg");
            LineDecoration::new(test.line as usize - 1).with_gutter_icon(sign, c(color))
        });
        shown.collect()
    }
}

fn point_at(signs: &Entity<TestSigns>, line: Option<u32>, cx: &mut App) {
    if signs.read(cx).pointed != line {
        cx.set_global(Pointed(line.is_some()));
        signs.update(cx, |signs, cx| {
            signs.pointed = line;
            cx.notify();
        });
    }
}

/// Puts an editor into this, so that the signs can be clicked.
pub fn around(editor_view: AnyElement, signs: &Entity<TestSigns>, cx: &App) -> AnyElement {
    let is_pointed = signs.read(cx).pointed.is_some();
    let (moved_over, clicked, left) = (signs.clone(), signs.clone(), signs.clone());
    div()
        .id("test-signs")
        .size_full()
        .child(editor_view)
        // Before the breakpoints get it, whose signs have the same column.
        .capture_any_mouse_down(move |event, _, cx| {
            let signs = clicked.read(cx);
            let test = signs.test_under(event.position, cx).cloned();
            let Some((test, path)) = test.zip(signs.place.path(cx)) else {
                return;
            };
            let event = match event.button {
                MouseButton::Left => TestsEvent::Run(path, Some(test)),
                MouseButton::Right => TestsEvent::Debug(path, test),
                _ => return,
            };
            let panel = signs.panel.clone();
            cx.stop_propagation();
            panel.update(cx, |_, cx| cx.emit(event));
        })
        .on_mouse_move(move |event, _, cx| {
            let signs = moved_over.read(cx);
            let line = signs.test_under(event.position, cx).map(|test| test.line);
            if line.is_some() {
                // A click here doesn't set a breakpoint.
                debug_marks::point_at_nothing(cx);
            }
            point_at(&moved_over, line, cx);
        })
        .on_hover(move |is_inside, _, cx| {
            if !is_inside {
                point_at(&left, None, cx);
            }
        })
        .when(is_pointed, |frame| {
            frame.tooltip(hint(t("Run this test. A right click debugs it.")))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_program_that_is_one_test_has_no_sign() {
        let path = Path::new("/p/tests/words.cpp");
        assert!(tests_in(path, "int main() { return 0; }").is_empty());
        let text = "#include <gtest/gtest.h>\n\nTEST(Words, Split) {}\nTEST(Words, Join) {}\n";
        let lines: Vec<_> = tests_in(path, text).iter().map(|it| it.line).collect();
        assert_eq!(lines, [3, 4]);
    }
}
