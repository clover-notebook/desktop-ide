//! Snippets by a command or a key: inserting one, putting one around lines, making one.

use std::ops::Range;

use clover_settings::commands::Command;
use clover_snippets::Snippet;
use clover_snippets::body::{expand, from_code};
use clover_words::t;
use gpui_kit::component::input::{EditorState, Rope, RopeExt};
use gpui_kit::component::{WindowExt, input};
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::ask::tell;
use crate::document::Document;
use crate::palette::Mode;
use crate::preferences::settings;
use crate::snippet_form;
use crate::snippets;

/// Tab and Escape belong to a snippet while someone fills it in. Tab also takes a name
/// from the list of suggestions. Enter goes on with a comment.
pub(super) fn listen(cx: &mut Context<Workbench>) -> Subscription {
    let this = cx.weak_entity();
    let mut chose = false;
    cx.intercept_keystrokes(move |event, window, cx| {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let is_plain = !(modifiers.control || modifiers.alt || modifiers.platform);
        let key = keystroke.key.as_str();
        let had_chosen = std::mem::replace(&mut chose, is_plain && matches!(key, "up" | "down"));
        if !is_plain || !matches!(key, "tab" | "escape" | "enter") {
            return;
        }
        let forward = !modifiers.shift;
        let taken = this.update(cx, |this, cx| match key {
            "tab" => this.tab_in_snippet(forward, had_chosen, window, cx),
            "enter" => forward && this.enter_in_comment(window, cx),
            _ => this.leave_snippet(window, cx),
        });
        if taken.unwrap_or(false) {
            cx.stop_propagation();
        }
    })
}

/// The whole lines of a selection, without the space before the first one.
fn lines_of(text: &Rope, chosen: Range<usize>) -> Range<usize> {
    let first = text.offset_to_position(chosen.start).line as usize;
    let last = text.offset_to_position(chosen.end);
    // The cursor at the start of a line doesn't mean that line.
    let is_after = last.character == 0 && !chosen.is_empty();
    let last = (last.line as usize - usize::from(is_after)).max(first);
    let line = |row: usize| text.slice_line(row).to_string();
    let start = line(first);
    let start = text.line_start_offset(first) + (start.len() - start.trim_start().len());
    let end = text.line_start_offset(last) + line(last).trim_end().len();
    start..end.max(start)
}

impl Workbench {
    /// The editor of the open file that has the keyboard.
    pub(super) fn editor_with_keys(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(Entity<Document>, Entity<EditorState>)> {
        let document = self.active_document()?;
        let editor = document.read(cx).editor_in_use(cx)?;
        let has_keys = editor.read(cx).focus_handle(cx).is_focused(window);
        (has_keys && !editor.read(cx).is_composing()).then_some((document, editor))
    }

    fn tab_in_snippet(
        &mut self,
        forward: bool,
        had_chosen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if window.has_active_dialog(cx) {
            return false;
        }
        let Some((document, editor)) = self.editor_with_keys(window, cx) else {
            return false;
        };
        let is_listed = editor.read(cx).completion_menu_state().open;
        let is_command = settings(cx).editor.vim && !self.vim.read(cx).is_writing(&editor);
        // Someone who went to a line of the list wants that one.
        if forward && !is_command && !(is_listed && had_chosen) {
            let is_old = self.code.read(cx).is_old_c();
            let all = snippets::all(cx);
            let found = all
                .read(cx)
                .at_cursor(document.read(cx), editor.read(cx), is_old, cx);
            if let Some((snippet, start)) = found {
                let end = editor.read(cx).cursor();
                self.write_snippet(&document, &editor, &snippet, start..end, "", window, cx);
                return true;
            }
        }
        if !is_listed {
            return snippets::all(cx).update(cx, |snippets, cx| snippets.go(&editor, forward, cx));
        }
        // The list itself only knows Enter.
        if forward {
            let enter = input::Enter {
                secondary: false,
                shift: false,
            };
            window.dispatch_action(Box::new(enter), cx);
        }
        forward
    }

    fn leave_snippet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((_, editor)) = self.editor_with_keys(window, cx) else {
            return false;
        };
        if editor.read(cx).completion_menu_state().open {
            return false;
        }
        let was_there = snippets::all(cx).update(cx, |snippets, cx| snippets.end(cx));
        // For Vim, Escape also ends writing.
        was_there && !settings(cx).editor.vim
    }

    #[expect(clippy::too_many_arguments)]
    pub(super) fn write_snippet(
        &mut self,
        document: &Entity<Document>,
        editor: &Entity<EditorState>,
        snippet: &Snippet,
        range: Range<usize>,
        selection: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = editor.read(cx).text().clone();
        let wants_copied = snippets::want_copied(std::slice::from_ref(snippet));
        let mut around = snippets::around(document.read(cx), &text, range.start, wants_copied, cx);
        around.selection = selection.to_owned();
        let expansion = expand(&snippet.body, &around);
        snippets::all(cx).update(cx, |snippets, cx| {
            snippets.insert(editor, range, &expansion, window, cx);
        });
    }

    pub(super) fn run_snippet_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        let found = document.and_then(|document| {
            let editor = document.read(cx).editor_in_use(cx)?;
            Some((document, editor))
        });
        let Some((document, editor)) = found else {
            return tell(t("Open a file with text first."), window, cx);
        };
        let has_selection = !editor.read(cx).selected_range().is_empty();
        if command == Command::NewSnippet {
            let read = editor.read(cx);
            let code = read.text().slice(read.selected_range()).to_string();
            let step = snippets::step(document.read(cx).tabs_of(read.text(), cx));
            let language = snippets::language_of(document.read(cx), cx);
            let new = Snippet {
                body: from_code(&code, &step),
                languages: vec![language.to_owned()],
                ..Snippet::default()
            };
            return snippet_form::open(new, None, window, cx);
        }
        let is_around = command == Command::Surround;
        let is_old = self.code.read(cx).is_old_c();
        let mut list = snippets::all(cx)
            .read(cx)
            .for_document(document.read(cx), is_old, cx);
        list.retain(|snippet| match is_around {
            true => snippet.surrounds(),
            false => has_selection || !snippet.surrounds(),
        });
        if list.is_empty() {
            let advice = match is_around {
                true => t(
                    "There is nothing to put around text in this kind of file. Your own snippets can, with $TM_SELECTED_TEXT.",
                ),
                false => t(
                    "There are no snippets for this kind of file. You can add your own in the settings.",
                ),
            };
            return tell(advice, window, cx);
        }
        self.open_palette(Mode::Snippets(list, is_around), window, cx);
    }

    /// Someone chose it in the list.
    pub(super) fn use_snippet(
        &mut self,
        snippet: &Snippet,
        is_around: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.active_document() else {
            return;
        };
        let Some(editor) = document.read(cx).editor_in_use(cx) else {
            return;
        };
        let read = editor.read(cx);
        let chosen = read.selected_range();
        let range = match is_around {
            true => lines_of(read.text(), chosen),
            false => chosen,
        };
        let selection = read.text().slice(range.clone()).to_string();
        self.write_snippet(&document, &editor, snippet, range, &selection, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn takes_whole_lines() {
        let source = "{\n    a();\n    b();  \n}\n";
        let text = Rope::from(source);
        let of = |start: usize, end: usize| &source[lines_of(&text, start..end)];
        assert_eq!(of(7, 7), "a();");
        assert_eq!(of(7, 14), "a();\n    b();");
        // From the start of a line to the start of another one.
        assert_eq!(of(2, 11), "a();");
        assert_eq!(of(2, 22), "a();\n    b();");
        assert_eq!(of(source.len(), source.len()), "");
    }
}
