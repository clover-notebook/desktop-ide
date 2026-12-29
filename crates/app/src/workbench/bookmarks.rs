//! Sets bookmarks and goes to them.

use clover_language::lsp_types::Position;
use clover_settings::commands::Command;
use clover_words::{msg, t};
use gpui_kit::*;

use super::{Panel, Workbench};
use crate::ask::{ask_words, tell};
use crate::bookmarks::{Bookmark, Bookmarks, BookmarksEvent};
use crate::document::Document;

impl Workbench {
    pub(super) fn run_bookmark_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::Bookmarks => self.show_panel(Panel::Bookmarks, cx),
            Command::ToggleBookmark => {
                let Some((bookmark, is_new)) = self.bookmark_here(cx) else {
                    return tell(t(NOWHERE), window, cx);
                };
                if is_new {
                    self.put_bookmark(bookmark, cx);
                } else {
                    self.bookmarks.update(cx, |bookmarks, cx| {
                        bookmarks.remove(&bookmark.file, bookmark.line, cx);
                    });
                }
            }
            Command::NoteBookmark => match self.bookmark_here(cx) {
                Some((bookmark, _)) => self.ask_note(bookmark, window, cx),
                None => tell(t(NOWHERE), window, cx),
            },
            _ => {
                let here = self.bookmark_here(cx).map(|(bookmark, _)| bookmark);
                let here = here.as_ref().map(|here| (here.file.as_path(), here.line));
                let bookmarks = self.bookmarks.read(cx);
                let next = bookmarks.next(here, command == Command::NextBookmark);
                match next.map(|next| (next.file.clone(), next.line)) {
                    Some((file, line)) => {
                        self.show_place(&file, Position::new(line - 1, 0), window, cx);
                    }
                    None => tell(t("There are no bookmarks yet."), window, cx),
                }
            }
        }
    }

    /// The bookmark at the cursor, or a new one for it.
    fn bookmark_here(&self, cx: &App) -> Option<(Bookmark, bool)> {
        let document = self.active_document()?;
        let document = document.read(cx);
        if document.untitled {
            return None;
        }
        let file = match document.notebook() {
            Some(view) => view.read(cx).path_of_chosen()?,
            None => document.path.clone(),
        };
        let line = document.editor_in_use(cx)?.read(cx).cursor_position().line + 1;
        let known = self.bookmarks.read(cx).at(&file, line).cloned();
        let is_new = known.is_none();
        let new = || Bookmark {
            file,
            line,
            ..Bookmark::default()
        };
        Some((known.unwrap_or_else(new), is_new))
    }

    fn put_bookmark(&mut self, bookmark: Bookmark, cx: &mut Context<Self>) {
        let document = self.active_document();
        let editor = document.and_then(|document| document.read(cx).editor_in_use(cx));
        let Some(text) = editor.map(|editor| editor.read(cx).text().clone()) else {
            return;
        };
        self.bookmarks
            .update(cx, |bookmarks, cx| bookmarks.put(bookmark, &text, cx));
    }

    fn ask_note(&self, bookmark: Bookmark, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        ask_words(
            t("Bookmark with a note"),
            t("The note shows in the list of bookmarks."),
            bookmark.note.clone(),
            t("Save"),
            move |note, _, cx| {
                let bookmark = Bookmark {
                    note: note.trim().to_owned(),
                    ..bookmark.clone()
                };
                let _ = this.update(cx, |this, cx| {
                    let known = this
                        .bookmarks
                        .update(cx, |all, cx| all.write(&bookmark, cx));
                    if !known {
                        this.put_bookmark(bookmark, cx);
                    }
                });
            },
            window,
            cx,
        );
    }

    /// Moves the bookmarks of an open document with its lines and cells.
    pub(super) fn move_bookmarks(&self, document: &Entity<Document>, cx: &mut Context<Self>) {
        let document = document.read(cx);
        if document.untitled {
            return;
        }
        let path = document.path.clone();
        if let Some(view) = document.notebook().cloned() {
            let names = view.read(cx).names();
            return self.bookmarks.update(cx, |bookmarks, cx| {
                let paths: Vec<_> = names.iter().map(|(_, name)| path.join(name)).collect();
                bookmarks.follow_cells(&path, view.entity_id(), names, cx);
                for (index, path) in paths.iter().enumerate() {
                    if bookmarks.has_any(path)
                        && let Some(text) = view.read(cx).cell_text(index, cx)
                    {
                        bookmarks.follow(path, &text, cx);
                    }
                }
            });
        }
        let Some(editor) = document.editor() else {
            return;
        };
        let text = editor.read(cx).text().clone();
        self.bookmarks
            .update(cx, |bookmarks, cx| bookmarks.follow(&path, &text, cx));
    }

    pub(super) fn show_bookmarks_of_folder(&self, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        self.debugger.update(cx, |debugger, cx| {
            debugger.project = folder.clone();
            cx.notify();
        });
        self.bookmarks
            .update(cx, |bookmarks, cx| bookmarks.show_folder(folder, cx));
    }

    pub(super) fn on_bookmarks(
        &mut self,
        bookmarks: &Entity<Bookmarks>,
        event: &BookmarksEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            BookmarksEvent::Open(file, line) => {
                self.show_place(file, Position::new(line - 1, 0), window, cx);
            }
            BookmarksEvent::Note(file, line) => {
                if let Some(bookmark) = bookmarks.read(cx).at(file, *line).cloned() {
                    self.ask_note(bookmark, window, cx);
                }
            }
            BookmarksEvent::Remember => {
                self.session.bookmarks = bookmarks.read(cx).all.clone();
                self.save_session(cx);
            }
        }
    }
}

const NOWHERE: &str = msg("Put the cursor in a line of a saved file or of a cell with code first.");
