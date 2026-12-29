//! What Vim asks of the window: files, tabs, places and the code tools.

use std::path::{Path, PathBuf};

use clover_settings::commands::Command;
use clover_vim::{Ask, Key};
use clover_words::t;
use gpui_kit::component::input::{EditorState, RopeExt};
use gpui_kit::component::{WindowExt, input};
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::look::{c, look, u};
use crate::preferences::{change, settings};
use crate::vim::{Composed, Status, VimKeys, read_key};
use crate::widgets::{row, text};

/// Vim sees each key before the shortcuts do, but only in an editor with code or text.
pub(super) fn listen(cx: &mut Context<Workbench>) -> Subscription {
    let this = cx.weak_entity();
    cx.intercept_keystrokes(move |event, window, cx| {
        let editor = &settings(cx).editor;
        if !editor.vim {
            return;
        }
        let Some(key) = read_key(&event.keystroke, editor.vim_ctrl) else {
            return;
        };
        let taken = this.update(cx, |this, cx| this.vim_key(key, window, cx));
        if taken.unwrap_or(false) {
            cx.stop_propagation();
        }
    })
}

impl Workbench {
    /// The editor that has the keyboard, if it is one of ours.
    fn vim_editor(&self, window: &Window, cx: &App) -> Option<Entity<EditorState>> {
        let editor = self.active_document()?.read(cx).editor_in_use(cx)?;
        let is_here = editor.read(cx).focus_handle(cx).is_focused(window);
        // Someone who writes Chinese, for example, chooses the characters first.
        (is_here && !editor.read(cx).is_composing()).then_some(editor)
    }

    pub(super) fn on_composed(
        &mut self,
        _: &Entity<VimKeys>,
        Composed(letters): &Composed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for letter in letters.chars() {
            self.vim_key(Key::Char(letter), window, cx);
        }
    }

    fn vim_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.vim_editor(window, cx) else {
            return false;
        };
        if window.has_active_dialog(cx) {
            return false;
        }
        let down = match key {
            Key::Char('j') | Key::Down => Some(true),
            Key::Char('k') | Key::Up => Some(false),
            _ => None,
        };
        let document = self.active_document();
        let notebook = document.and_then(|document| document.read(cx).notebook().cloned());
        if let (Some(down), Some(notebook)) = (down, notebook)
            && self.vim.read(cx).is_idle(&editor)
            && notebook.update(cx, |notebook, cx| notebook.leave_at_edge(down, window, cx))
        {
            return true;
        }
        if key == Key::Escape {
            self.hints.update(cx, |hints, cx| hints.hide(cx));
        }
        self.vim_go_on(Some(key), window, cx)
    }

    /// One key, or the rest of a macro.
    fn vim_go_on(
        &mut self,
        mut key: Option<Key>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut is_taken = false;
        loop {
            let Some(editor) = self.vim_editor(window, cx) else {
                return is_taken;
            };
            let sign = self
                .active_document()
                .map_or("//", |document| document.read(cx).comment_sign());
            let done = self.vim.update(cx, |vim, cx| {
                vim.press(key.take(), &editor, sign, window, cx)
            });
            is_taken |= done.is_taken;
            if let Some(ask) = done.ask {
                self.vim_ask(ask, &editor, window, cx);
                if done.has_more {
                    // Undo, for example, only happens after this.
                    cx.defer_in(window, |this, window, cx| {
                        this.vim_go_on(None, window, cx);
                    });
                }
                return is_taken;
            }
            if !done.has_more {
                return is_taken;
            }
        }
    }

    fn vim_ask(
        &mut self,
        ask: Ask,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = match ask {
            Ask::Undo(times) => {
                for _ in 0..times {
                    self.pass_to_editor(Box::new(input::Undo), window, cx);
                }
                return;
            }
            Ask::Redo(times) => {
                for _ in 0..times {
                    self.pass_to_editor(Box::new(input::Redo), window, cx);
                }
                return;
            }
            Ask::Save => Command::Save,
            Ask::SaveAll => Command::SaveAll,
            Ask::Close { is_forced: false } => Command::CloseTab,
            Ask::Close { is_forced: true } => {
                if let Some(document) = self.active_document() {
                    document.update(cx, |document, cx| document.discard(cx));
                    self.remove_document(&document, window, cx);
                }
                return;
            }
            Ask::SaveAndClose => {
                if let Some(document) = self.active_document() {
                    self.save_and_close(document, window, cx);
                }
                return;
            }
            // Unsaved text comes back with the next start, so nothing is lost.
            Ask::CloseAll { .. } => Command::Quit,
            Ask::SaveAndCloseAll => {
                let saved = self.save_all(cx);
                cx.spawn_in(window, async move |this, cx| {
                    if saved.await {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.run_command(Command::Quit, window, cx);
                        });
                    }
                })
                .detach();
                return;
            }
            Ask::Open(path) => return self.vim_open(&path, window, cx),
            Ask::OpenNamed => {
                let line = {
                    let editor = editor.read(cx);
                    let row = editor.cursor_position().line as usize;
                    editor.text().slice_line(row).to_string()
                };
                return match included(&line) {
                    Some(name) => self.vim_open(&name, window, cx),
                    None => self.go_to_definition(crate::code::Origin::Definition, window, cx),
                };
            }
            Ask::NextTab => Command::NextTab,
            Ask::PreviousTab => Command::PreviousTab,
            Ask::Tab(number) => {
                let last = self.panes[self.pane].tabs.len().saturating_sub(1);
                let tab = number.saturating_sub(1).min(last);
                return self.activate(self.pane, tab, window, cx);
            }
            Ask::SplitRight | Ask::SplitDown => Command::SplitEditor,
            Ask::Side(side) => {
                let pane = match side {
                    'h' | 'k' => 0,
                    'l' | 'j' => self.panes.len() - 1,
                    _ => (self.pane + 1) % self.panes.len(),
                };
                let tab = self.panes[pane].active;
                return self.activate(pane, tab, window, cx);
            }
            Ask::Definition | Ask::Declaration => Command::GoToDefinition,
            Ask::References => Command::FindReferences,
            Ask::Rename => Command::Rename,
            Ask::Explain => return self.explain_name(window, cx),
            Ask::Format(first, last) => {
                let part = {
                    let editor = editor.read(cx);
                    let text = editor.text();
                    text.line_start_offset(first)
                        ..text.line_start_offset(last) + text.line_len(last)
                };
                let Some(document) = self.active_document() else {
                    return;
                };
                let formatted = self.format(&document, Some(part), window, cx);
                cx.spawn_in(window, async move |this, cx| {
                    if let Err(why) = formatted.await {
                        let words = t!("The code wasn't formatted. {why}", why);
                        let _ = this.update(cx, |this, cx| this.vim_say(words, cx));
                    }
                })
                .detach();
                return;
            }
            Ask::Fold(letter) => return editor.update(cx, |editor, cx| fold(editor, letter, cx)),
            Ask::Complete => Command::Complete,
            Ask::Back => Command::Back,
            Ask::Forward => Command::Forward,
            Ask::NextProblem { is_back } => return self.next_problem(is_back, window, cx),
            Ask::NextChange { is_back: false } => Command::NextChange,
            Ask::NextChange { is_back: true } => Command::PreviousChange,
            Ask::Set(option) => {
                let is_known = set(&option, cx);
                if !is_known {
                    self.vim_say(t!("This option isn't known: {option}", option), cx);
                }
                return;
            }
            Ask::ClearHighlight => return,
        };
        self.run_command(command, window, cx);
    }

    pub(super) fn vim_say(&mut self, words: String, cx: &mut Context<Self>) {
        self.vim.update(cx, |vim, cx| vim.say(words, cx));
    }

    /// A file by its path from the open one or from the folder, or by the end of its
    /// path, as in `#include`.
    fn vim_open(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.active_document();
        let here = here.and_then(|document| Some(document.read(cx).path.parent()?.to_owned()));
        match find_file(name, here.as_deref(), self.folder.as_deref(), &self.files) {
            Some(path) => self.open_path(&path, window, cx),
            None => self.vim_say(t!("There is no file {name}", name), cx),
        }
    }

    /// The left end of the status bar, while Vim is on.
    pub(super) fn vim_status(&self, cx: &App) -> Option<Status> {
        if !settings(cx).editor.vim {
            return None;
        }
        let editor = self.active_document()?.read(cx).editor_in_use(cx)?;
        Some(self.vim.read(cx).status(&editor))
    }

    pub(super) fn render_vim_status(&self, status: &Status, cx: &App) -> AnyElement {
        let look = look(cx).clone();
        let color = match status.mode {
            "NORMAL" => look.muted,
            "INSERT" => look.accent,
            _ => look.warn,
        };
        let line = |words: String, color| text(words, 12.5, color).font(look.code_font.clone());
        let typed = status.typed.clone();
        row()
            .id("vim")
            .gap(u(10.))
            .child(text(status.mode, 11., color).font_weight(FontWeight::BOLD))
            .children(
                status
                    .recording
                    .map(|name| line(format!("@{name}"), look.bad)),
            )
            .when(!typed.is_empty(), |view| {
                view.child(
                    row()
                        .child(line(typed, look.fg))
                        .when(status.is_asking, |view| {
                            view.child(div().w(px(1.5)).h(u(14.)).bg(c(look.accent)))
                        }),
                )
            })
            .children(
                status
                    .message
                    .clone()
                    .map(|words| text(words, 12., look.fg)),
            )
            .into_any_element()
    }

    /// In focus mode there is no status bar, but nobody types a command blindly.
    pub(super) fn render_vim_line(&self, cx: &App) -> Option<AnyElement> {
        let status = self.vim_status(cx)?;
        if !status.is_asking && status.message.is_none() {
            return None;
        }
        let look = look(cx);
        let bar = row()
            .h(u(27.))
            .flex_none()
            .px(u(14.))
            .bg(c(look.bar))
            .border_t_1()
            .border_color(c(look.edge));
        Some(
            bar.child(self.render_vim_status(&status, cx))
                .into_any_element(),
        )
    }
}

/// The name in an `#include` line.
fn included(line: &str) -> Option<String> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start();
    let rest = rest.strip_prefix("include")?.trim_start();
    let end = match rest.chars().next()? {
        '"' => '"',
        '<' => '>',
        _ => return None,
    };
    let name = &rest[1..];
    Some(name[..name.find(end)?].to_owned())
}

fn find_file(
    name: &str,
    here: Option<&Path>,
    folder: Option<&Path>,
    files: &[PathBuf],
) -> Option<PathBuf> {
    let beside = [here, folder].into_iter().flatten();
    let beside = beside
        .map(|start| start.join(name))
        .find(|path| path.is_file());
    beside.or_else(|| files.iter().find(|path| path.ends_with(name)).cloned())
}

fn fold(editor: &mut EditorState, letter: char, cx: &mut Context<EditorState>) {
    match letter {
        'M' => return editor.fold_all(cx),
        'R' => return editor.unfold_all(cx),
        _ => {}
    }
    let line = editor.cursor_position().line as usize;
    let around = editor.fold_candidates().iter();
    // The smallest one that has this line.
    let around = around
        .filter(|part| part.start_line <= line && line <= part.end_line)
        .min_by_key(|part| part.end_line - part.start_line);
    let Some(start) = around.map(|part| part.start_line) else {
        return;
    };
    let is_folded = editor.display_map().is_folded_at(start);
    let folds = match letter {
        'c' => true,
        'o' => false,
        _ => !is_folded,
    };
    if folds {
        // The cursor can't stay in a line that nobody sees.
        let at = editor.text().line_start_offset(start);
        editor.set_selected_range(at..at, cx);
    }
    editor.set_folded(start, folds, cx);
}

/// `:set` with an option that the settings have too.
fn set(option: &str, cx: &mut App) -> bool {
    let (name, is_on) = match option.strip_prefix("no") {
        Some(name) => (name, false),
        None => (option, true),
    };
    match name {
        "wrap" => change(cx, |values| values.editor.wrap = is_on),
        "number" | "nu" => change(cx, |values| values.editor.line_numbers = is_on),
        "list" => change(cx, |values| values.editor.show_spaces = is_on),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn reads_the_name_of_a_header() {
        assert_eq!(
            included("  # include <a/b.h> // x").as_deref(),
            Some("a/b.h")
        );
        assert_eq!(included("#include \"é.h\"").as_deref(), Some("é.h"));
        assert_eq!(included("#include NAME"), None);
        assert_eq!(included("int include;"), None);
    }
}
