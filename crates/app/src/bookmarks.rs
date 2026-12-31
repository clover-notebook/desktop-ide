//! Lines that someone wants to find again: their signs beside the code, their list in
//! the lower panel, and the way from one to the next.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_words::t;
use gpui_kit::base::input::{LineDecoration, LineDecorationProvider};
use gpui_kit::component::input::{EditorState, Rope, RopeExt};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};

use crate::anchors::{Anchored, Anchors, Moved, Place};
use crate::debug_marks;
use crate::look::{c, look, u};
use crate::notebook::cell_of;
use crate::widgets::{
    Reachable, column, hint, icon, icon_button, paragraph, row, text, with_arrows,
};

/// Longer lines are cut in the list anyway.
const MOST_LETTERS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmark {
    /// A cell has a path inside of its notebook.
    pub file: PathBuf,
    /// Counted from 1.
    pub line: u32,
    /// What someone wrote about it.
    pub note: String,
    /// The line itself. It shows in the list, and finds the place again in a file that
    /// changed while it was closed.
    pub code: String,
}

impl Anchored for Bookmark {
    fn place(&mut self) -> Place<'_> {
        Place {
            file: &mut self.file,
            line: &mut self.line,
        }
    }
}

pub enum BookmarksEvent {
    Open(PathBuf, u32),
    /// Someone wants to write about the one at this place.
    Note(PathBuf, u32),
    /// They have to be saved.
    Remember,
}

#[derive(Default)]
pub struct Bookmarks {
    pub all: Vec<Bookmark>,
    anchors: Anchors,
    /// Files whose lines were compared with the bookmarks since the start of the app.
    compared: HashSet<PathBuf>,
    /// The folder of the project. Only its bookmarks are listed.
    folder: Option<PathBuf>,
}

impl EventEmitter<BookmarksEvent> for Bookmarks {}

fn line_of(text: &Rope, line: u32) -> Option<String> {
    let row = line.checked_sub(1)? as usize;
    (row < text.lines_len()).then(|| {
        let line = text.slice_line(row).to_string();
        line.trim().chars().take(MOST_LETTERS).collect()
    })
}

/// The line with this code that is closest to where it was.
fn find_again(text: &Rope, code: &str, line: u32) -> Option<u32> {
    let lines = (1..).zip(0..text.lines_len()).map(|(line, _)| line);
    let same = lines.filter(|&other| line_of(text, other).as_deref() == Some(code));
    same.min_by_key(|other| other.abs_diff(line))
}

impl Bookmarks {
    pub fn new(all: Vec<Bookmark>) -> Self {
        Self {
            all,
            ..Self::default()
        }
    }

    pub fn show_folder(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.folder = folder;
        cx.notify();
    }

    pub fn at(&self, file: &Path, line: u32) -> Option<&Bookmark> {
        let mut all = self.all.iter();
        all.find(|known| known.line == line && known.file == file)
    }

    pub fn has_any(&self, file: &Path) -> bool {
        self.all.iter().any(|known| known.file == file)
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        // The cells of a notebook come in their order, not in that of the alphabet.
        self.all.sort_by_cached_key(|known| {
            let (file, cell) = match cell_of(&known.file) {
                Some((notebook, cell)) => (notebook.to_owned(), cell),
                None => (known.file.clone(), 0),
            };
            (file, cell, known.line)
        });
        cx.emit(BookmarksEvent::Remember);
        cx.notify();
    }

    pub fn remove(&mut self, file: &Path, line: u32, cx: &mut Context<Self>) {
        self.all
            .retain(|known| known.line != line || known.file != file);
        self.changed(cx);
    }

    /// Adds it, or replaces the one at its place.
    pub fn put(&mut self, bookmark: Bookmark, text: &Rope, cx: &mut Context<Self>) {
        self.all
            .retain(|known| known.line != bookmark.line || known.file != bookmark.file);
        let code = line_of(text, bookmark.line).unwrap_or_default();
        let file = bookmark.file.clone();
        self.all.push(Bookmark { code, ..bookmark });
        self.compared.insert(file.clone());
        self.anchors.follow(&mut self.all, &file, text);
        self.changed(cx);
    }

    /// Gives a bookmark this note. Says whether there is one at its place.
    pub fn write(&mut self, bookmark: &Bookmark, cx: &mut Context<Self>) -> bool {
        let same =
            |known: &&mut Bookmark| known.line == bookmark.line && known.file == bookmark.file;
        let Some(known) = self.all.iter_mut().find(same) else {
            return false;
        };
        known.note = bookmark.note.clone();
        self.changed(cx);
        true
    }

    /// Moves the bookmarks of an open file with its lines.
    pub fn follow(&mut self, file: &Path, text: &Rope, cx: &mut Context<Self>) {
        if !self.has_any(file) {
            return;
        }
        let mut any = self.anchors.follow(&mut self.all, file, text) == Moved::Marks;
        if self.compared.insert(file.to_owned()) {
            for bookmark in self.all.iter_mut().filter(|known| known.file == file) {
                let is_there = line_of(text, bookmark.line).as_deref() == Some(&bookmark.code);
                if !is_there && !bookmark.code.is_empty() {
                    let found = find_again(text, &bookmark.code, bookmark.line);
                    // A line that is gone leaves its bookmark as near as possible.
                    let last = text.lines_len().max(1) as u32;
                    bookmark.line = found.unwrap_or(bookmark.line).min(last);
                    any = true;
                }
            }
        }
        for bookmark in self.all.iter_mut().filter(|known| known.file == file) {
            let code = line_of(text, bookmark.line).unwrap_or_default();
            if code != bookmark.code {
                bookmark.code = code;
                any = true;
            }
        }
        if any {
            self.changed(cx);
        }
    }

    pub fn follow_cells(
        &mut self,
        notebook: &Path,
        view: EntityId,
        cells: Vec<(u64, String)>,
        cx: &mut Context<Self>,
    ) {
        if self
            .anchors
            .follow_cells(&mut self.all, notebook, view, cells)
        {
            self.changed(cx);
        }
    }

    pub fn moved(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        if self.anchors.moved(&mut self.all, from, to) {
            self.changed(cx);
        }
    }

    pub fn deleted(&mut self, path: &Path, cx: &mut Context<Self>) {
        let before = self.all.len();
        self.all.retain(|known| !known.file.starts_with(path));
        if self.all.len() != before {
            self.changed(cx);
        }
    }

    /// Those of this project, in the order of the list.
    fn listed(&self) -> impl Iterator<Item = &Bookmark> {
        self.all.iter().filter(|known| {
            let folder = self.folder.as_ref();
            folder.is_none_or(|folder| known.file.starts_with(folder))
        })
    }

    pub fn has_listed(&self) -> bool {
        self.listed().next().is_some()
    }

    /// The one after or before a place. After the last one comes the first.
    pub fn next(&self, from: Option<(&Path, u32)>, forward: bool) -> Option<&Bookmark> {
        let listed: Vec<_> = self.listed().collect();
        let count = listed.len();
        let Some((file, line)) = from else {
            return listed.first().copied();
        };
        if let Some(at) = listed
            .iter()
            .position(|known| known.file == file && known.line == line)
        {
            let step = if forward { 1 } else { count - 1 };
            return Some(listed[(at + step) % count]);
        }
        // Without one at the cursor, the nearest in this file comes first.
        let mut here = listed.iter().filter(|known| known.file == file);
        let near = match forward {
            true => here.find(|known| known.line > line),
            false => here.rfind(|known| known.line < line),
        };
        let other = || match forward {
            true => listed.iter().find(|known| known.file.as_path() > file),
            false => listed.iter().rfind(|known| known.file.as_path() < file),
        };
        let around = || match forward {
            true => listed.first(),
            false => listed.last(),
        };
        near.or_else(other).or_else(around).copied()
    }

    fn short_place(&self, bookmark: &Bookmark) -> String {
        let short = |path: &Path| {
            let folder = self.folder.as_ref();
            let inside = folder.and_then(|folder| path.strip_prefix(folder).ok());
            inside.unwrap_or(path).display().to_string()
        };
        match cell_of(&bookmark.file) {
            Some((notebook, cell)) => {
                t!(
                    "{short}, cell {cell}:{line}",
                    short = short(notebook),
                    cell = cell + 1,
                    line = bookmark.line
                )
            }
            None => format!("{}:{}", short(&bookmark.file), bookmark.line),
        }
    }
}

impl Render for Bookmarks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let mut list = column().id("bookmarks").size_full().overflow_y_scroll();
        let mut is_empty = true;
        for (index, bookmark) in self.listed().enumerate() {
            is_empty = false;
            let place = self.short_place(bookmark);
            let (file, line) = (bookmark.file.clone(), bookmark.line);
            let (noted, removed) = (file.clone(), file.clone());
            let code = match bookmark.code.is_empty() {
                true => t("Empty line").to_owned(),
                false => bookmark.code.clone(),
            };
            let note = (!bookmark.note.is_empty())
                .then(|| text(bookmark.note.clone(), 12.5, look.fg).flex_none());
            let buttons = row()
                .flex_none()
                .gap(u(2.))
                .invisible()
                .group_hover("bookmark", Styled::visible)
                .child(
                    icon_button(("note", index), "pencil", t("Write a note"), cx).on_click(
                        cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(BookmarksEvent::Note(noted.clone(), line));
                        }),
                    ),
                )
                .child(
                    icon_button(("remove", index), "x", t("Remove the bookmark"), cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove(&removed, line, cx);
                        }),
                    ),
                );
            list = list.child(
                row()
                    .id(("bookmark", index))
                    .role(Role::Button)
                    .aria_label(format!("{code}, {place}"))
                    .reachable(cx)
                    .group("bookmark")
                    .flex_none()
                    .w_full()
                    .h(u(28.))
                    .px(u(16.))
                    .gap(u(10.))
                    .hover(move |style| style.bg(hover))
                    .tooltip(hint(place.clone()))
                    .child(icon("bookmark", 13., look.accent))
                    .children(note)
                    .child(
                        text(code, 12.5, look.soft)
                            .font(look.code_font.clone())
                            .min_w_0()
                            .truncate(),
                    )
                    .child(text(place, 12., look.hint).flex_none())
                    .child(div().flex_1())
                    .child(buttons)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(BookmarksEvent::Open(file.clone(), line));
                    })),
            );
        }
        if is_empty {
            let words = t(
                "No bookmarks yet. Put the cursor in a line and choose Go > Bookmarks > Bookmark.",
            );
            list = list.child(paragraph(words, 12.5, look.muted).px(u(16.)));
        }
        with_arrows(list.py(u(6.)), cx)
    }
}

struct Marks {
    bookmarks: Entity<Bookmarks>,
    place: debug_marks::Place,
}

/// Shows the signs in this editor from now on.
pub fn follow(
    bookmarks: &Entity<Bookmarks>,
    editor: &Entity<EditorState>,
    place: debug_marks::Place,
    cx: &mut App,
) {
    let marks = Rc::new(Marks {
        bookmarks: bookmarks.clone(),
        place,
    });
    editor.update(cx, |editor, cx| {
        editor.create_line_decorations_collection(marks, cx);
    });
}

impl LineDecorationProvider for Marks {
    fn has_gutter_icons(&self) -> bool {
        true
    }

    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let Some(path) = &self.place.path(cx) else {
            return Vec::new();
        };
        let color = c(look(cx).accent);
        let all = self.bookmarks.read(cx).all.iter();
        let shown =
            all.filter(|known| known.file == *path && rows.contains(&(known.line as usize - 1)));
        shown
            .map(|bookmark| {
                let mark = LineDecoration::new(bookmark.line as usize - 1);
                // A breakpoint has the same place, and what it does matters more.
                if debug_marks::has_sign(path, bookmark.line, cx) {
                    mark.with_background(color.opacity(0.1))
                } else {
                    mark.with_gutter_icon("marks/bookmark.svg", color)
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn bookmark(file: &str, line: u32, code: &str) -> Bookmark {
        Bookmark {
            file: file.into(),
            line,
            code: code.into(),
            ..Bookmark::default()
        }
    }

    #[test]
    fn goes_from_one_to_the_next() {
        let mut all = Bookmarks::new(vec![
            bookmark("/a/one.c", 3, ""),
            bookmark("/a/one.c", 9, ""),
            bookmark("/a/two.c", 1, ""),
            bookmark("/b/other.c", 1, ""),
        ]);
        all.folder = Some("/a".into());
        let go = |file: &str, line, forward| {
            let next = all.next(Some((Path::new(file), line)), forward).unwrap();
            (next.file.to_str().unwrap().to_owned(), next.line)
        };
        assert_eq!(go("/a/one.c", 3, true), ("/a/one.c".into(), 9));
        assert_eq!(go("/a/one.c", 5, true), ("/a/one.c".into(), 9));
        assert_eq!(go("/a/one.c", 5, false), ("/a/one.c".into(), 3));
        assert_eq!(go("/a/one.c", 9, true), ("/a/two.c".into(), 1));
        assert_eq!(go("/a/two.c", 1, true), ("/a/one.c".into(), 3));
        assert_eq!(go("/a/one.c", 3, false), ("/a/two.c".into(), 1));
        assert_eq!(go("/a/more.c", 7, true), ("/a/one.c".into(), 3));
        assert_eq!(all.next(None, true).unwrap().line, 3);
        assert_eq!(Bookmarks::default().next(None, true), None);
    }

    #[test]
    fn finds_a_line_again() {
        let text = Rope::from("int a;\n}\nint b;\n    }\n");
        assert_eq!(find_again(&text, "int b;", 1), Some(3));
        assert_eq!(find_again(&text, "}", 5), Some(4));
        assert_eq!(find_again(&text, "}", 1), Some(2));
        assert_eq!(find_again(&text, "int c;", 1), None);
        assert_eq!(line_of(&text, 0), None);
        assert_eq!(line_of(&text, 4).as_deref(), Some("}"));
    }
}
