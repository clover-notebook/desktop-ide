//! Comments for Doxygen: Enter goes on with them, and a command starts one.

use std::path::Path;

use clover_comments::template::{self, Style};
use clover_map::Map;
use clover_snippets::Snippet;
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::RopeExt;
use gpui_kit::*;

use super::Workbench;
use super::code_map::source;
use crate::ask::tell;
use crate::preferences::settings;

/// Longer files take too long to look for the function at the cursor.
const MOST: usize = 2 * 1024 * 1024;

fn is_code(language: &str) -> bool {
    matches!(language, "c" | "cpp")
}

/// Where the function starts that the cursor is in or on, at the start of its line.
fn start_of_function(path: &Path, text: &str, cursor: usize) -> Option<usize> {
    let line_of = |at: usize| text[..at].rfind('\n').map_or(0, |at| at + 1);
    let map = Map::read(vec![source(path.to_owned(), text.to_owned())]);
    let found = map.at(0, cursor).and_then(|symbol| {
        let places = [symbol, map.card_of(symbol)].map(|it| map.symbols[it].place);
        let mut lines = places.into_iter().flatten().filter(|it| it.source == 0);
        lines.find_map(|place| {
            let start = line_of(place.start);
            template::read(&text[start..]).map(|_| start)
        })
    });
    let mut start = found.unwrap_or_else(|| line_of(cursor));
    template::read(&text[start..])?;
    // What belongs to it and stands above.
    while start > 0 {
        let above = line_of(start - 1);
        let line = text[above..start].trim_start();
        if !line.starts_with("template") && !line.starts_with("[[") {
            break;
        }
        start = above;
    }
    Some(start)
}

impl Workbench {
    /// Whether Enter did something here instead of a new line.
    pub(super) fn enter_in_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if window.has_active_dialog(cx) {
            return false;
        }
        let Some((document, editor)) = self.editor_with_keys(window, cx) else {
            return false;
        };
        let read = editor.read(cx);
        let is_command = settings(cx).editor.vim && !self.vim.read(cx).is_writing(&editor);
        let is_listed = read.completion_menu_state().open || read.code_action_menu_state().open;
        if is_command || is_listed || !read.selected_range().is_empty() {
            return false;
        }
        let is_code = is_code(document.read(cx).language)
            || document
                .read(cx)
                .notebook()
                .is_some_and(|view| view.read(cx).is_in_code(&editor));
        let (text, cursor) = (read.text().clone(), read.cursor());
        let row = text.offset_to_position(cursor).line as usize;
        // Every Enter comes here, so the whole text is only read where it matters.
        let line = text.slice_line(row).to_string();
        if !is_code || !line.trim_start().starts_with(['/', '*']) {
            return false;
        }
        let Some((range, body)) = template::on_enter(&text.to_string(), cursor) else {
            return false;
        };
        let snippet = Snippet {
            body,
            ..Snippet::default()
        };
        self.write_snippet(&document, &editor, &snippet, range, "", window, cx);
        true
    }

    /// Puts an empty comment above the function at the cursor.
    pub(super) fn document_function(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.active_document().and_then(|document| {
            let editor = document.read(cx).editor_in_use(cx)?;
            Some((document, editor))
        });
        let Some((document, editor)) = found else {
            return tell(t("Open a file with code first."), window, cx);
        };
        let (rope, cursor) = (editor.read(cx).text().clone(), editor.read(cx).cursor());
        let text = rope.to_string();
        let start = (text.len() <= MOST)
            .then(|| start_of_function(&document.read(cx).path, &text, cursor))
            .flatten();
        let Some(start) = start else {
            return tell(t("Put the cursor in a function first."), window, cx);
        };
        let above = text[..start].trim_end().lines().next_back().unwrap_or("");
        let is_beside = text[..start].trim_end_matches([' ', '\t']).ends_with('\n')
            && !text[..start].ends_with("\n\n");
        if is_beside && (above.ends_with("*/") || above.trim_start().starts_with("//")) {
            return tell(t("This function already has a comment."), window, cx);
        }
        let line = text[start..].split('\n').next().unwrap_or_default();
        let first = start + (line.len() - line.trim_start().len());
        // `template` belongs to what the comment says too.
        let Some(function) = template::read(&text[first..]) else {
            return tell(
                t("This function isn't clear enough to describe it."),
                window,
                cx,
            );
        };
        let snippet = Snippet {
            body: format!("{}\n", template::snippet(&function, Style::of(&text))),
            ..Snippet::default()
        };
        editor.update(cx, |editor, cx| editor.focus(window, cx));
        self.write_snippet(&document, &editor, &snippet, first..first, "", window, cx);
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn finds_the_start_of_the_function() {
        let text = "int a;\n\nstatic int add(int a)\n{\n    return a;\n}\n\ntemplate <typename T>\nT half(T a) { return a / 2; }\nint out(void);\n";
        let at = |word: &str| {
            let start = start_of_function(Path::new("a.cpp"), text, text.find(word).unwrap());
            start.map(|start| text[start..].lines().next().unwrap())
        };
        assert_eq!(at("return a;"), Some("static int add(int a)"));
        assert_eq!(at("add"), Some("static int add(int a)"));
        assert_eq!(at("a / 2"), Some("template <typename T>"));
        assert_eq!(at("out"), Some("int out(void);"));
        assert_eq!(at("int a;"), None);
    }
}
