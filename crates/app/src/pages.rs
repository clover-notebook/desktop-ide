//! What files look like besides their text: a page, a tree or a table, which follow
//! the text in the editor, or the bytes on the disk.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clover_words::t;
use gpui_kit::component::Sizable;
use gpui_kit::component::input::{EditorState, Input, InputState};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};

use crate::bytes_page::{Behind, BytesPage};
use crate::look::{c, look, u};
use crate::markdown::Folders;
use crate::markdown_page::MarkdownPage;
use crate::pdf_page::PdfPage;
use crate::table_page::TablePage;
use crate::tree_page::TreePage;
use crate::widgets::row;

/// Long enough to not read a long text again after every key.
pub const PAUSE: Duration = Duration::from_millis(120);

/// What is seen of a file that has a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shown {
    Text,
    Both,
    #[default]
    Page,
    /// Every file has these. They are never kept for the next one.
    Bytes,
}

impl Shown {
    /// Whether something takes the place of the text.
    pub fn hides_text(self) -> bool {
        matches!(self, Self::Page | Self::Bytes)
    }
}

/// How each kind of file was seen last, for the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastShown {
    pub markdown: Shown,
    pub tree: Shown,
    pub table: Shown,
}

impl LastShown {
    pub fn of(&mut self, kind: Kind) -> &mut Shown {
        match kind {
            Kind::Markdown => &mut self.markdown,
            Kind::Tree => &mut self.tree,
            Kind::Table => &mut self.table,
        }
    }
}

pub enum PageEvent {
    /// A file on this computer, and the place in it.
    Open(PathBuf, Option<String>),
    /// A line and a column in the text, from 1.
    GoTo(u32, u32),
    /// Back to what is behind it.
    Leave,
    /// This ZIP file as a folder.
    Unpack,
}

pub fn is_zip(path: &Path) -> bool {
    let end = path.extension().and_then(OsStr::to_str);
    end.is_some_and(|end| end.eq_ignore_ascii_case("zip")) && path.is_file()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Markdown,
    Tree,
    Table,
}

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_ascii_lowercase();
        match extension.to_str()? {
            "md" | "markdown" => Some(Self::Markdown),
            "json" | "jsonc" => Some(Self::Tree),
            "csv" | "tsv" => Some(Self::Table),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Markdown => t("Preview"),
            Self::Tree => t("Tree"),
            Self::Table => t("Table"),
        }
    }
}

#[derive(Clone)]
pub enum Page {
    Markdown(Entity<MarkdownPage>),
    Tree(Entity<TreePage>),
    Table(Entity<TablePage>),
    Bytes(Entity<BytesPage>),
    Pdf(Entity<PdfPage>),
}

/// Calls `$do` with the page, whichever it is.
macro_rules! each {
    ($page:expr, $it:ident => $do:expr) => {
        match $page {
            Page::Markdown($it) => $do,
            Page::Tree($it) => $do,
            Page::Table($it) => $do,
            Page::Bytes($it) => $do,
            Page::Pdf($it) => $do,
        }
    };
}

impl Page {
    pub fn new(
        kind: Kind,
        editor: Entity<EditorState>,
        path: &Path,
        folders: Folders,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        match kind {
            Kind::Markdown => Self::Markdown(cx.new(|cx| MarkdownPage::new(editor, folders, cx))),
            Kind::Tree => Self::Tree(cx.new(|cx| TreePage::new(editor, path, window, cx))),
            Kind::Table => Self::Table(cx.new(|cx| TablePage::new(editor, window, cx))),
        }
    }

    pub fn bytes(path: &Path, behind: Behind, window: &mut Window, cx: &mut App) -> Self {
        Self::Bytes(cx.new(|cx| BytesPage::new(path, behind, window, cx)))
    }

    pub fn pdf(path: &Path, window: &mut Window, cx: &mut App) -> Self {
        Self::Pdf(cx.new(|cx| PdfPage::new(path, window, cx)))
    }

    /// Nothing for bytes, which every file has, and for a PDF, which has no text.
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Self::Markdown(_) => Some(Kind::Markdown),
            Self::Tree(_) => Some(Kind::Tree),
            Self::Table(_) => Some(Kind::Table),
            Self::Bytes(_) | Self::Pdf(_) => None,
        }
    }

    /// The file has another name now.
    pub fn moved(&self, path: &Path, folder: Option<PathBuf>, cx: &mut App) {
        match self {
            Self::Markdown(page) => page.update(cx, |page, _| page.folders.here = folder),
            Self::Tree(page) => page.update(cx, |page, cx| page.moved(path, cx)),
            Self::Table(_) => {}
            Self::Bytes(page) => page.update(cx, |page, cx| page.moved(path, cx)),
            Self::Pdf(page) => page.update(cx, |page, _| page.moved(path)),
        }
    }

    /// The file on the disk may have changed.
    pub fn refresh(&self, cx: &mut App) {
        match self {
            Self::Bytes(page) => page.update(cx, |page, cx| page.refresh(cx)),
            Self::Pdf(page) => page.update(cx, |page, cx| page.refresh(cx)),
            Self::Markdown(_) | Self::Tree(_) | Self::Table(_) => {}
        }
    }

    pub fn view(&self) -> AnyElement {
        each!(self, page => page.clone().into_any_element())
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        each!(self, page => page.focus_handle(cx))
    }

    pub fn subscribe<T: 'static>(
        &self,
        cx: &mut Context<T>,
        mut on: impl FnMut(&mut T, &PageEvent, &mut Context<T>) + 'static,
    ) -> Subscription {
        each!(self, page => cx.subscribe(page, move |this, _, event, cx| on(this, event, cx)))
    }

    /// Whether the text is seen too.
    pub fn set_beside(&self, is_beside: bool, cx: &mut App) {
        if let Self::Markdown(page) = self {
            page.update(cx, |page, _| page.is_beside = is_beside);
        }
    }

    /// Before only the text is seen.
    pub fn leave(&self, cx: &mut App) {
        if let Self::Markdown(page) = self {
            page.update(cx, |page, cx| page.leave(cx));
        }
    }

    pub fn go_to_heading(&self, name: String, cx: &mut App) -> bool {
        let Self::Markdown(page) = self else {
            return false;
        };
        page.update(cx, |page, cx| page.go_to_heading(name, cx));
        true
    }

    /// Goes to the field that searches in the page. Returns false without one.
    pub fn find(&self, window: &mut Window, cx: &mut App) -> bool {
        let field = match self {
            Self::Markdown(_) => return false,
            Self::Tree(page) => page.read(cx).field(),
            Self::Table(page) => page.read(cx).field(),
            Self::Bytes(page) => page.read(cx).finder(),
            Self::Pdf(page) => page.read(cx).finder(),
        };
        focus(&field, window, cx);
        true
    }

    /// Goes to the field for a place in the file. Returns false without one.
    pub fn find_place(&self, window: &mut Window, cx: &mut App) -> bool {
        let field = match self {
            Self::Bytes(page) => page.read(cx).goer(),
            Self::Pdf(page) => page.read(cx).goer(),
            Self::Markdown(_) | Self::Tree(_) | Self::Table(_) => return false,
        };
        focus(&field, window, cx);
        true
    }
}

fn focus(field: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    field.update(cx, |field, cx| {
        field.focus(window, cx);
        field.select_all(window, cx);
    });
}

/// The line above a tree, a table or bytes.
pub fn bar(cx: &App) -> Div {
    row()
        .h(u(38.))
        .flex_none()
        .px(u(12.))
        .gap(u(8.))
        .overflow_hidden()
        .border_b_1()
        .border_color(c(look(cx).edge))
}

pub fn finder(field: &Entity<InputState>) -> Div {
    div()
        .w(u(200.))
        .min_w(u(90.))
        .child(Input::new(field).small().cleanable(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn knows_what_has_a_page() {
        let kind = |name: &str| Kind::of(Path::new(name));
        assert_eq!(kind("a/Read me.MD"), Some(Kind::Markdown));
        assert_eq!(kind("tasks.jsonc"), Some(Kind::Tree));
        assert_eq!(kind("Results.CSV"), Some(Kind::Table));
        assert_eq!(kind("csv"), None);
        assert_eq!(kind("notes.ccnb"), None);
    }
}
