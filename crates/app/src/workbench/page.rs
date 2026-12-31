//! Files that people can see as a page, a tree or a table, edit as text, or both, and
//! the bytes of any file.

use std::path::Path;

use clover_settings::commands::{Command, Group};
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::{prelude::*, *};

use crate::ask::{failed, tell};
use crate::document::Document;
use crate::look::{c, look, u};
use crate::pages::{Kind, Shown};
use crate::preferences;
use crate::sides::Sides;
use crate::widgets::{Reachable, hint, hint_of, icon, row};

use super::Workbench;

impl Workbench {
    /// A new tab opens in the way that was chosen last.
    pub(super) fn show_as_before(
        &mut self,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let read = document.read(cx);
        let Some(kind) = read.kind_of_page() else {
            return;
        };
        // There is nothing to read in an empty file, only to write. Whoever opens
        // the file of the settings wants to change it, because they have a page.
        let is_new = read.untitled || read.source(cx).trim().is_empty();
        if is_new || read.path == preferences::path() {
            return;
        }
        let (shown, folder) = (*self.session.shown.of(kind), self.folder.clone());
        document.update(cx, |document, cx| document.show(shown, folder, window, cx));
    }

    pub(super) fn shows(&self, shown: Shown, cx: &App) -> bool {
        self.active_document()
            .is_some_and(|document| document.read(cx).shown() == shown)
    }

    /// The same command again goes back to the text.
    pub(super) fn toggle_page(
        &mut self,
        shown: Shown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = if self.shows(shown, cx) {
            Shown::Text
        } else {
            shown
        };
        self.show_page(shown, window, cx);
    }

    pub(super) fn show_page(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.active_document();
        let kind = document
            .as_ref()
            .and_then(|document| document.read(cx).kind_of_page());
        let (Some(document), Some(kind)) = (document, kind) else {
            let words = t("Only Markdown, JSON and CSV files have a preview.");
            return tell(words, window, cx);
        };
        let folder = self.folder.clone();
        document.update(cx, |document, cx| document.show(shown, folder, window, cx));
        *self.session.shown.of(kind) = shown;
        self.save_session(cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// The bytes of the file on the disk, and back.
    pub(super) fn toggle_bytes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return tell(t("Open a file first."), window, cx);
        };
        if document.read(cx).untitled {
            return tell(t("Save the file first. It has no bytes yet."), window, cx);
        }
        let is_shown = document.read(cx).shown() == Shown::Bytes;
        let shown = if is_shown { Shown::Text } else { Shown::Bytes };
        document.update(cx, |document, cx| document.show(shown, None, window, cx));
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// Commands that change or search the text show it first. The editor only takes
    /// them once it is drawn. Returns true if the command waits for that.
    pub(super) fn leave_page_for(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let document = self.active_document();
        let Some(document) = document.filter(|document| document.read(cx).shown().hides_text())
        else {
            return false;
        };
        let page = document.read(cx).page().cloned();
        if command == Command::GoToLine {
            return page.is_some_and(|page| page.find_place(window, cx));
        }
        let needs_text = matches!(command.group(), Group::Edit | Group::Selection)
            && !matches!(command, Command::FindInFiles | Command::ToggleVim);
        if !needs_text || window.has_focused_input(cx) {
            return false;
        }
        if command == Command::Find && page.is_some_and(|page| page.find(window, cx)) {
            return true;
        }
        // A program or a picture has no text that it could show.
        if !document.read(cx).has_text() {
            return false;
        }
        document.update(cx, |document, cx| document.show_text(cx));
        self.focus_editor(window, cx);
        cx.on_next_frame(window, move |this, window, cx| {
            this.run_command(command, window, cx);
        });
        cx.notify();
        true
    }

    /// Opens the file of a link. `place` is a heading, or a line such as `L12`.
    pub(super) fn follow_link(
        &mut self,
        path: &Path,
        place: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !path.is_file() {
            let name = self.short_path(path);
            let words = if path.is_dir() {
                t!("{name} is a folder. You find it in the side panel.", name)
            } else {
                t!("The link leads to {name}, which doesn't exist.", name)
            };
            return failed(words, window, cx);
        }
        self.remember_place(cx);
        let Some(document) = self.open_file(path, window, cx) else {
            return;
        };
        let Some(place) = place else { return };
        document.update(cx, |document, cx| {
            let page = document.page().cloned();
            if page.is_some_and(|page| page.go_to_heading(place.to_owned(), cx)) {
                return;
            }
            if let Some(line) = line_of(place) {
                document.go_to(line, 1, window, cx);
            }
        });
    }
}

/// The line in `L12` or `L12-L20`, as links on GitHub write it.
fn line_of(place: &str) -> Option<u32> {
    let line = place.strip_prefix('L')?;
    let end = line.find(|letter: char| !letter.is_ascii_digit());
    line[..end.unwrap_or(line.len())].parse().ok()
}

/// The three buttons beside the path of a file that has a page.
pub(super) fn page_switch(
    pane: usize,
    kind: Kind,
    shown: Shown,
    cx: &Context<Workbench>,
) -> impl IntoElement + use<> {
    let look = look(cx);
    let button = |to: Shown, name, words: &str, command| {
        let is_on = to == shown;
        let color = if is_on { look.fg } else { look.muted };
        let hover = c(look.hover);
        row()
            .id((name, pane))
            .justify_center()
            .w(u(26.))
            .h(u(20.))
            .rounded(u(5.))
            .when(is_on, |button| button.bg(c(look.hover)))
            .hover(move |style| style.bg(hover))
            .role(Role::Button)
            .reachable(cx)
            .aria_label(words.to_owned())
            .child(icon(name, 13., color))
            .tooltip(hint(hint_of(words, command, cx)))
            .on_click(cx.listener(move |this, _, window, cx| this.show_page(to, window, cx)))
    };
    row()
        .flex_none()
        .pe(u(12.))
        .gap(u(2.))
        .child(button(Shown::Text, "pencil", t("Text"), None))
        .child(button(
            Shown::Both,
            "columns-2",
            &t!("{name} beside the text", name = kind.name()),
            Some(Command::ShowBoth),
        ))
        .child(button(
            Shown::Page,
            "eye",
            kind.name(),
            Some(Command::ShowPage),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn reads_the_line_of_a_link() {
        assert_eq!(line_of("L12"), Some(12));
        assert_eq!(line_of("L12-L20"), Some(12));
        assert_eq!(line_of("first-steps"), None);
        assert_eq!(line_of("L"), None);
    }
}
