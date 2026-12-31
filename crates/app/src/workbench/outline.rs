//! The names in a file and in the project: the panel, and going to one of them.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use clover_language::clangd;
use clover_language::lsp_types::{Position, SymbolInformation};
use clover_language::outline::{Kind, Name, add_macros, kind_of};
use clover_markdown::{HeadingNames, headings};
use clover_words::t;
use gpui_kit::component::input::RopeExt;
use gpui_kit::{prelude::*, *};

use super::{Side, Workbench};
use crate::code::{LARGEST, Status};
use crate::document::Document;
use crate::notebook::cell_of;
use crate::outline::{Outline, OutlineEvent, Symbol};
use crate::pages::Shown;
use crate::palette::Scope;

/// After the last letter that someone typed.
const PAUSE: Duration = Duration::from_millis(350);
/// Of the names in the project, only so many are shown.
const MOST_FOUND: usize = 200;

/// What the panel is about.
#[derive(Default)]
pub(super) struct Outlined {
    /// Nothing if it has to be asked again.
    file: Option<PathBuf>,
    asking: Option<Task<()>>,
}

type Found = Result<Vec<Symbol>, String>;

impl Workbench {
    /// Keeps the panel about the file in front. Runs after every change here.
    pub(super) fn follow_outline(&mut self, cx: &mut Context<Self>) {
        if self.side != Some(Side::Outline) {
            return;
        }
        let Some(document) = self.active_document() else {
            if self.outlined.file.take().is_some() {
                self.outlined.asking = None;
                self.outline
                    .update(cx, |outline, cx| outline.show_nothing(cx));
            }
            return;
        };
        let path = document.read(cx).path.clone();
        if self.outlined.file.as_ref() != Some(&path) {
            self.outlined.file = Some(path);
            self.outline.update(cx, |outline, cx| outline.look(cx));
            self.ask_outline(document.clone(), Duration::ZERO, cx);
        }
        let cursor = cursor_of(&document, cx);
        self.outline
            .update(cx, |outline, cx| outline.follow(cursor, cx));
    }

    /// The text of a file is different, or what clangd knows about it.
    pub(super) fn outline_changed(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.outlined.file.as_deref() != Some(path) {
            return;
        }
        let document = self.active_document();
        let document = document.filter(|document| document.read(cx).path == path);
        match document.filter(|_| self.side == Some(Side::Outline)) {
            Some(document) => self.ask_outline(document, PAUSE, cx),
            None => self.outlined.file = None,
        }
    }

    fn ask_outline(&mut self, document: Entity<Document>, pause: Duration, cx: &mut Context<Self>) {
        self.outlined.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let Ok(names) = this.update(cx, |this, cx| this.names_in(&document, cx)) else {
                return;
            };
            let found = names.await;
            let _ = this.update(cx, |this, cx| {
                this.outline
                    .update(cx, |outline, cx| outline.show(found, cx));
            });
        }));
    }

    /// The names in a file or in all cells of a notebook, in their order.
    fn names_in(&self, document: &Entity<Document>, cx: &mut Context<Self>) -> Task<Found> {
        let (path, language, cells) = {
            let document = document.read(cx);
            let cells = document.notebook().map(|view| view.read(cx).texts(cx));
            (document.path.clone(), document.language, cells)
        };
        let texts = match (language, &cells) {
            (_, Some(cells)) => cells
                .iter()
                .map(|(name, text)| (path.join(name), text.clone()))
                .collect(),
            ("markdown" | "c" | "cpp", None) => {
                vec![(path.clone(), document.read(cx).source(cx))]
            }
            _ => Vec::new(),
        };
        let is_code = matches!(language, "c" | "cpp") || cells.is_some();
        if texts.is_empty() {
            let words = t("Outlines are for C, C++, notebooks and Markdown.");
            return Task::ready(Err(words.to_owned()));
        }
        let asked = is_code.then(|| self.code.update(cx, |code, cx| code.names_in(&path, cx)));
        let status = self.code.read(cx).status.clone();
        let is_notebook = cells.is_some();
        cx.background_executor().spawn(async move {
            let code = match asked.flatten() {
                Some(asked) => asked.await?,
                // The headings of a notebook are there without clangd.
                None if is_notebook || !is_code => Vec::new(),
                None if texts.iter().any(|(_, text)| text.len() > LARGEST) => {
                    let words = t("This file is too long for clangd, so completion and this list don't work here.");
                    return Err(words.to_owned());
                }
                None => return Err(why_unknown(&status).to_owned()),
            };
            Ok(put_together(code, &texts, !is_code))
        })
    }

    pub(super) fn on_outline(
        &mut self,
        _: &Entity<Outline>,
        event: &OutlineEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            OutlineEvent::Open(path, place) => self.show_symbol(path, *place, window, cx),
            OutlineEvent::Try(path, place) => {
                self.show_symbol(path, *place, window, cx);
                self.try_function(window, cx);
            }
        }
    }

    pub(super) fn show_symbol(
        &mut self,
        path: &Path,
        place: Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Notes and pages stay as people read them.
        if let Some((notebook, cell)) = cell_of(path)
            && path.extension().is_some_and(|ending| ending == "md")
        {
            self.remember_place(cx);
            let document = self.open_file(notebook, window, cx);
            let view = document.and_then(|document| document.read(cx).notebook().cloned());
            if let Some(view) = view {
                view.update(cx, |view, cx| view.go_to(cell, cx));
            }
            return;
        }
        let document = self.active_document();
        let document = document.filter(|document| document.read(cx).path == path);
        if let Some(document) = document
            && document.read(cx).shown() == Shown::Page
            && let Some(page) = document.read(cx).page().cloned()
        {
            let name = name_of_heading(&document.read(cx).source(cx), place.line);
            if name.is_some_and(|name| page.go_to_heading(name, cx)) {
                return;
            }
        }
        self.show_place(path, place, window, cx);
    }

    /// For the search over everything.
    pub(super) fn finder(&self, cx: &mut Context<Self>) -> crate::palette::Finder {
        let this = cx.weak_entity();
        Rc::new(move |scope, cx| {
            let this = this.clone();
            // The search can be asking while the window is still busy opening it.
            cx.spawn(async move |cx| {
                let found = this.update(cx, |this, cx| match scope {
                    Scope::File => {
                        let document = this.active_document();
                        let found = document.map(|document| this.names_in(&document, cx));
                        let found = found.unwrap_or(Task::ready(Ok(Vec::new())));
                        cx.background_executor()
                            .spawn(async move { found.await.unwrap_or_default() })
                    }
                    Scope::Project(query) => this.names_in_project(query, cx),
                });
                match found {
                    Ok(found) => found.await,
                    Err(_) => Vec::new(),
                }
            })
        })
    }

    fn names_in_project(&self, query: String, cx: &mut Context<Self>) -> Task<Vec<Symbol>> {
        let asked = self.code.read(cx).names_in_project(query);
        let Some((answer, sheets)) = asked else {
            return Task::ready(Vec::new());
        };
        let root = self.folder.clone();
        let open: Vec<_> = self
            .documents()
            .iter()
            .map(|document| document.read(cx).path.clone())
            .collect();
        cx.background_executor().spawn(async move {
            let found = answer.get().await.ok().flatten().unwrap_or_default();
            let own = found.into_iter().filter_map(|mut found| {
                found.location = sheets.location(found.location)?;
                let path = clangd::path(&found.location.uri)?;
                let is_own = root.as_ref().is_some_and(|root| path.starts_with(root))
                    || open.iter().any(|open| path.starts_with(open));
                is_own.then(|| symbol_from(found, path, root.as_deref()))
            });
            own.take(MOST_FOUND).collect()
        })
    }
}

fn symbol_from(found: SymbolInformation, path: PathBuf, root: Option<&Path>) -> Symbol {
    let place = found.location.range.start;
    let file = root.and_then(|root| path.strip_prefix(root).ok());
    let file = file.unwrap_or(&path).to_string_lossy().replace('\\', "/");
    let around = found.container_name.filter(|name| !name.is_empty());
    let detail = match around {
        Some(around) => format!("{around}  {file}:{}", place.line + 1),
        None => format!("{file}:{}", place.line + 1),
    };
    Symbol {
        name: found.name,
        detail,
        kind: kind_of(found.kind),
        depth: 0,
        place,
        end: None,
        path,
    }
}

fn why_unknown(status: &Status) -> &'static str {
    match status {
        Status::Missing => t("This needs clangd, which isn't on this computer."),
        Status::Stopped => t("clangd stopped, so nobody can tell what is in this file."),
        // It says so once it has.
        _ => t("Reading the file"),
    }
}

/// What links call the heading in this line, from 0.
fn name_of_heading(source: &str, line: u32) -> Option<String> {
    let mut names = HeadingNames::default();
    let mut named = headings(source)
        .into_iter()
        .map(|heading| (heading.line, names.name(&heading.text)));
    named.find_map(|(at, name)| (at == line as usize + 1).then_some(name))
}

/// The file or the cell with the cursor, and its place.
fn cursor_of(document: &Entity<Document>, cx: &App) -> Option<(PathBuf, Position)> {
    let document = document.read(cx);
    if document.shown() == Shown::Page {
        return None;
    }
    let editor = document.editor_in_use(cx);
    let place = editor.map(|editor| {
        let editor = editor.read(cx);
        editor.text().offset_to_position(editor.cursor())
    });
    let Some(view) = document.notebook() else {
        return Some((document.path.clone(), place?));
    };
    let name = view.read(cx).name_of_chosen()?;
    // Notes that someone reads have no cursor.
    Some((document.path.join(name), place.unwrap_or_default()))
}

/// Puts the headings of texts between the names of code. Below a heading, everything is
/// inside of it. `texts` are the cells in their order, or one file.
fn put_together(
    code: Vec<(PathBuf, Name)>,
    texts: &[(PathBuf, String)],
    is_markdown: bool,
) -> Vec<Symbol> {
    let mut parts: Vec<Vec<Symbol>> = vec![Vec::new(); texts.len()];
    let mut names: Vec<Vec<Name>> = vec![Vec::new(); texts.len()];
    for (path, name) in code {
        if let Some(part) = texts.iter().position(|(other, _)| *other == path) {
            names[part].push(name);
        }
    }
    let mut largest = u8::MAX;
    for (((path, text), part), mut names) in texts.iter().zip(&mut parts).zip(names) {
        if !is_markdown && path.extension().is_none_or(|ending| ending != "md") {
            add_macros(&mut names, text);
            part.extend(names.into_iter().map(|name| Symbol {
                name: name.name,
                detail: name.detail,
                kind: name.kind,
                depth: name.depth,
                path: path.clone(),
                place: name.place.start,
                end: Some(name.range.end.line),
            }));
            continue;
        }
        for heading in headings(text) {
            largest = largest.min(heading.level);
            part.push(Symbol {
                name: heading.text,
                detail: String::new(),
                kind: Kind::Heading,
                depth: heading.level.into(),
                path: path.clone(),
                place: Position::new(heading.line as u32 - 1, 0),
                end: None,
            });
        }
    }
    let mut inside = 0;
    let mut symbols: Vec<_> = parts.into_iter().flatten().collect();
    for symbol in &mut symbols {
        if symbol.kind == Kind::Heading {
            symbol.depth -= usize::from(largest);
            inside = symbol.depth + 1;
        } else {
            symbol.depth += inside;
        }
    }
    symbols
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use clover_language::lsp_types::Range;

    use super::*;

    #[test]
    fn puts_the_names_of_cells_below_headings() {
        let notebook = Path::new("notes.ccnb");
        let texts = [
            ("cell-1.md", "## Ships\n\n### Small\n"),
            ("cell-2.c", "int area(void);"),
            ("cell-3.md", "## Sea"),
        ];
        let texts = texts.map(|(name, text)| (notebook.join(name), text.to_owned()));
        let area = Name {
            name: "area".to_owned(),
            is_unnamed: false,
            detail: "int ()".to_owned(),
            kind: Kind::Function,
            depth: 0,
            place: Range::default(),
            range: Range::default(),
        };
        let code = vec![(notebook.join("cell-2.c"), area)];
        let symbols = put_together(code, &texts, false);
        let found: Vec<_> = symbols
            .iter()
            .map(|symbol| (symbol.name.as_str(), symbol.depth))
            .collect();
        assert_eq!(found, [("Ships", 0), ("Small", 1), ("area", 2), ("Sea", 0)]);
    }
}
