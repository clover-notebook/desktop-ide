//! Writing the usual functions of the class, structure or enum at the cursor.

use clover_members::Written;
use clover_toolchain::language;
use clover_words::t;
use gpui_kit::component::input::{EditorState, RopeExt};
use gpui_kit::*;

use super::Workbench;
use crate::ask::tell;
use crate::document::{replace_text, same_place};
use crate::members_form::{self, Around};
use crate::preferences::settings;

/// Longer files take too long to look for the type at the cursor.
const MOST: usize = 2 * 1024 * 1024;

fn put(
    editor: &Entity<EditorState>,
    before: &str,
    written: &Written,
    window: &mut Window,
    cx: &mut App,
) {
    if *editor.read(cx).text() != *before {
        return tell(t("The code changed meanwhile. Ask again."), window, cx);
    }
    replace_text(editor, written.apply(before), same_place, window, cx);
    editor.update(cx, |editor, cx| {
        let place = editor.text().offset_to_position(written.start());
        editor.set_cursor_position(place, window, cx);
        editor.focus(window, cx);
    });
}

impl Workbench {
    pub(super) fn write_members(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.active_document().and_then(|document| {
            let editor = document.read(cx).editor_in_use(cx)?;
            Some((document, editor))
        });
        let Some((document, editor)) = found else {
            return tell(t("Open a file with code first."), window, cx);
        };
        let text = editor.read(cx).text().to_string();
        let cursor = editor.read(cx).cursor();
        if text.len() > MOST {
            return tell(t("This file is too long for this."), window, cx);
        }
        let read = document.read(cx);
        let notebook = read.notebook().map(|view| view.read(cx));
        let is_cpp = match notebook {
            Some(view) => view.is_cpp(),
            None => read.language == "cpp",
        };
        let is_in_main = notebook.is_some_and(|view| view.is_in_main(&editor));
        if is_in_main && !is_cpp {
            return tell(
                t(
                    "In C, functions can't be in this kind of cell. Move the structure to a cell outside of main first.",
                ),
                window,
                cx,
            );
        }
        let mut it = match clover_members::read(&text, cursor, is_cpp) {
            Ok(it) => it,
            Err(problem) => return tell(problem, window, cx),
        };
        if is_in_main && it.is_enum() {
            return tell(
                t("Functions can't be inside of functions. Move the enum out of it first."),
                window,
                cx,
            );
        }
        it.is_local |= is_in_main;
        let options = self.code.read(cx).options();
        let options = options.unwrap_or(&settings(cx).build.options);
        let (c, cpp) = (options.c_standard.id(), options.cpp_standard.id());
        let around = Around {
            is_modern: ["20", "23", "26"].iter().any(|year| cpp.ends_with(year)),
            is_old: c.ends_with("90"),
            is_header: notebook.is_none() && language::is_header(&read.path),
            indent: match read.tabs_of(editor.read(cx).text(), cx) {
                tabs if tabs.hard_tabs => "\t".to_owned(),
                tabs => " ".repeat(tabs.tab_size),
            },
        };
        let can_any = clover_members::Choice::ALL
            .iter()
            .any(|it_can| it.can(*it_can));
        if !can_any {
            return tell(t("It already has all of these functions."), window, cx);
        }
        let done = move |written: Written, window: &mut Window, cx: &mut App| {
            put(&editor, &text, &written, window, cx);
        };
        members_form::open(it, around, done, window, cx);
    }
}
