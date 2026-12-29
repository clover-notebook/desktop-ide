//! Opens code as blocks, keeps them in step with the text and gives it their changes.

use std::ops::Range;
use std::path::{Path, PathBuf};

use clover_cells::file::Kind;
use clover_settings::commands::Command;
use clover_toolchain::diagnostics::Severity;
use clover_toolchain::language::{self, Language};
use clover_words::{msg, t};
use gpui_kit::component::WindowExt;
use gpui_kit::*;

use super::{Tab, Workbench};
use crate::ask::{failed, tell};
use crate::blocks::{BlocksEvent, BlocksPage, Source};
use crate::document::{Document, tabs};

/// The text that is shown as blocks. A cell keeps its number when it moves.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) file: PathBuf,
    cell: Option<u64>,
}

impl Workbench {
    fn blocks(&self) -> Option<Entity<BlocksPage>> {
        let mut tabs = self.panes.iter().flat_map(|pane| &pane.tabs);
        tabs.find_map(|tab| match tab {
            Tab::Blocks(page) => Some(page.clone()),
            _ => None,
        })
    }

    pub(super) fn show_blocks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const NONE: &str = msg("Open a C or C++ file, or a notebook at a cell with code, first.");
        let Some(document) = self.active_document() else {
            return tell(t(NONE), window, cx);
        };
        let shown = {
            let document = document.read(cx);
            let file = document.path.clone();
            match document.notebook() {
                Some(notebook) => {
                    let cell = notebook.read(cx).chosen_code();
                    cell.map(|cell| Shown {
                        file,
                        cell: Some(cell),
                    })
                }
                None => document
                    .path_of_code()
                    .is_some()
                    .then_some(Shown { file, cell: None }),
            }
        };
        let Some(shown) = shown else {
            return tell(t(NONE), window, cx);
        };
        let editor = document.read(cx).editor_in_use(cx);
        let cursor = editor.map(|editor| editor.read(cx).cursor());
        self.shown_as_blocks = Some(shown);
        let page = match self.blocks() {
            Some(page) => {
                let place = self.panes.iter().enumerate().find_map(|(pane, tabs)| {
                    let mut tabs = tabs.tabs.iter();
                    let tab = tabs.position(|tab| matches!(tab, Tab::Blocks(_)))?;
                    Some((pane, tab))
                });
                if let Some((pane, tab)) = place {
                    self.activate(pane, tab, window, cx);
                }
                page
            }
            None => {
                let page = cx.new(BlocksPage::new);
                cx.subscribe_in(&page, window, Self::on_blocks).detach();
                self.add_tab(Tab::Blocks(page.clone()), window, cx);
                page
            }
        };
        self.refresh_blocks(Some(cursor.unwrap_or(0)), window, cx);
        window.focus(&page.focus_handle(cx), cx);
    }

    /// The document that has the text, and the path of the text itself.
    fn place_of_blocks(&self, cx: &App) -> Option<(Entity<Document>, PathBuf)> {
        let shown = self.shown_as_blocks.as_ref()?;
        let document = self.document_at(&shown.file, cx)?;
        let path = match (shown.cell, document.read(cx).notebook()) {
            (Some(cell), Some(notebook)) => notebook.read(cx).path_of_code(cell)?,
            (None, None) => shown.file.clone(),
            _ => return None,
        };
        Some((document, path))
    }

    /// The document behind the blocks, while they are in front.
    pub(super) fn document_of_blocks(&self, cx: &App) -> Option<Entity<Document>> {
        let is_in_front = matches!(self.active_tab(), Some(Tab::Blocks(_)));
        let (document, _) = self.place_of_blocks(cx).filter(|_| is_in_front)?;
        Some(document)
    }

    /// Commands that mean something else, or the same, while the blocks are in front.
    pub(super) fn run_in_blocks(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Tab::Blocks(page)) = self.active_tab() else {
            return false;
        };
        if command == Command::Save {
            if let Some(document) = self.document_of_blocks(cx) {
                self.save(&document, window, cx);
            }
            return true;
        }
        let page = page.clone();
        !window.has_focused_input(cx) && page.update(cx, |page, cx| page.run(command, window, cx))
    }

    /// Runs after a text changed or was closed.
    pub(super) fn refresh_blocks(
        &mut self,
        at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.blocks() else { return };
        let Some((document, path)) = self.place_of_blocks(cx) else {
            return page.update(cx, |page, cx| page.leave(cx));
        };
        let source = {
            let document = document.read(cx);
            let name = |path: &Path| {
                let name = path.file_name().unwrap_or_default();
                name.to_string_lossy().into_owned()
            };
            match document.notebook() {
                Some(notebook) => {
                    let notebook = notebook.read(cx);
                    let cell = self.shown_as_blocks.as_ref().and_then(|shown| shown.cell);
                    let index = cell.and_then(|cell| notebook.index_of(cell)).unwrap_or(0);
                    let Some((kind, text)) = notebook.sources(cx).into_iter().nth(index) else {
                        return;
                    };
                    Source {
                        key: format!("{} {cell:?}", document.path.display()),
                        title: t!(
                            "{name}, cell {index}",
                            name = name(&document.path),
                            index = index + 1
                        ),
                        is_cpp: notebook.is_cpp(),
                        has_steps: kind == Kind::Code,
                        unit: unit(&text, &document.path, cx),
                        text,
                    }
                }
                None => {
                    let text = document.source(cx);
                    let language = language::of_source(&path);
                    let language = language.unwrap_or_else(|| language::of_header(&path, &text));
                    Source {
                        key: path.display().to_string(),
                        title: name(&path),
                        is_cpp: language == Language::Cpp,
                        has_steps: false,
                        unit: unit(&text, &document.path, cx),
                        text,
                    }
                }
            }
        };
        page.update(cx, |page, cx| page.show(source, at, window, cx));
        self.mark_blocks(cx);
    }

    /// Runs after every change here.
    pub(super) fn mark_blocks(&mut self, cx: &mut Context<Self>) {
        let is_seen = self.panes.iter().any(|pane| {
            let tab = pane.tabs.get(pane.active);
            matches!(tab, Some(Tab::Blocks(_)))
        });
        let Some((page, (_, path))) = self
            .blocks()
            .filter(|_| is_seen)
            .zip(self.place_of_blocks(cx))
        else {
            return;
        };
        let problems = self.problems(cx).into_iter();
        let problems = problems.filter(|it| it.file == path && it.line > 0);
        let problems = problems.filter(|it| it.severity != Severity::Note);
        let problems: Vec<_> = problems
            .map(|it| {
                let is_error = it.severity == Severity::Error;
                (it.line as usize, is_error, it.message)
            })
            .collect();
        page.update(cx, |page, cx| page.set_problems(problems, cx));
    }

    fn on_blocks(
        &mut self,
        page: &Entity<BlocksPage>,
        event: &BlocksEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, path)) = self.place_of_blocks(cx) else {
            return tell(
                t("The text of these blocks isn't open anymore."),
                window,
                cx,
            );
        };
        match event {
            BlocksEvent::Change(before, after) => {
                // The text wins if it isn't what the blocks were made from.
                let new = |_: &Path, text: &str| (text == before).then(|| after.clone());
                let failures = self.change_files(&[path], new, window, cx);
                if let Some(failure) = failures.first() {
                    failed(failure.clone(), window, cx);
                }
                self.refresh_blocks(None, window, cx);
            }
            BlocksEvent::Rename(place, name) => {
                let Some((asked, old)) = self.ask_at(&path, *place, cx) else {
                    let words = t(
                        "Names can't be changed yet, because the code is still being read. Try again in a moment.",
                    );
                    return page.update(cx, |page, cx| page.tell(words.to_owned(), cx));
                };
                self.rename_to(asked, old, name.clone(), window, cx);
            }
            BlocksEvent::Parameters(place) => {
                if let Some((asked, name)) = self.ask_at(&path, *place, cx) {
                    self.change_parameters_of(asked, name, window, cx);
                }
            }
            BlocksEvent::Open(range) => self.show_text_of_blocks(&path, range.clone(), window, cx),
        }
    }

    fn show_text_of_blocks(
        &mut self,
        path: &Path,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_range(path, range, window, cx);
    }
}

fn unit(text: &str, path: &Path, cx: &App) -> String {
    let tabs = tabs(text, path, cx);
    match tabs.hard_tabs {
        true => "\t".to_owned(),
        false => " ".repeat(tabs.tab_size),
    }
}
