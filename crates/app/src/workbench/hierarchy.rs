//! Starts the trees of calls, types and includes.

use std::path::PathBuf;
use std::rc::Rc;

use clover_cells::file::is_notebook;
use clover_language::lsp_types::Position;
use clover_project::includes::Graph;
use clover_words::t;
use gpui_kit::*;

use super::{Panel, Workbench};
use crate::ask::{failed, tell};
use crate::code::hierarchy::{function, function_at, type_, type_at};
use crate::hierarchy::{Asker, Direction, Found, Hierarchy, HierarchyEvent, Subject, Target};
use crate::notebook::{cell_of, with_cells};
use crate::preferences::settings;
use crate::type_layout::TypeLayout;

impl Workbench {
    pub(super) fn show_calls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((asked, name)) = self.at_cursor(window, cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let item = function_at(&asked.server, asked.place()).await;
            let found = item.map(|item| item.map(|item| function(item, &asked.sheets)));
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(Some(found)) => this.show_hierarchy(Subject::Calls, found, None, cx),
                Ok(None) => tell(t!("“{name}” is no function.", name), window, cx),
                Err(error) => failed(
                    t!("“{name}” can't be looked up: {error}", name, error),
                    window,
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(super) fn show_types(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((asked, name)) = self.at_cursor(window, cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let item = type_at(&asked).await;
            let found = item.map(|item| item.map(|item| type_(item, &asked.sheets)));
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(Some(found)) => this.show_hierarchy(Subject::Types, found, None, cx),
                Ok(None) => tell(t!("“{name}” is no class or structure.", name), window, cx),
                Err(error) => failed(
                    t!("“{name}” can't be looked up: {error}", name, error),
                    window,
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(super) fn show_includes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let document = document.read(cx);
        let path = match document.notebook() {
            Some(view) => {
                let name = view.read(cx).name_of_chosen().unwrap_or_default();
                document.path.join(name)
            }
            None if matches!(document.language, "c" | "cpp") => document.path.clone(),
            None => return tell(t("Only files with C and C++ include others."), window, cx),
        };
        let folders = self.include_folders(cx);
        let graph = self.includes(folders, cx);
        cx.spawn(async move |this, cx| {
            let graph = graph.await;
            let _ = this.update(cx, |this, cx| {
                let found = file(path, 0);
                this.show_hierarchy(Subject::Includes, found, Some(graph), cx);
            });
        })
        .detach();
    }

    /// Where the options of the project look for headers.
    pub(super) fn include_folders(&self, cx: &App) -> Vec<PathBuf> {
        let user = &settings(cx).build.options;
        let options = match &self.folder {
            Some(folder) => {
                let project = clover_project::load(folder).unwrap_or_default();
                project.options(folder, user)
            }
            None => user.clone(),
        };
        options.include_folders.iter().map(Into::into).collect()
    }

    /// Which files of the project include which others, as they are in the editors.
    pub(super) fn includes(&self, folders: Vec<PathBuf>, cx: &App) -> Task<Graph> {
        let mut open = self.open_texts(cx);
        let mut files = self.files.to_vec();
        // A file from elsewhere can be open too.
        files.extend(open.keys().map(|path| match cell_of(path) {
            Some((notebook, _)) => notebook.to_owned(),
            None => path.clone(),
        }));
        files.sort();
        files.dedup();
        cx.background_executor().spawn(async move {
            let files = with_cells(&files, &mut open);
            let texts = files.into_iter().filter_map(|path| {
                let is_code = clover_toolchain::language::of_source(&path).is_some()
                    || clover_toolchain::language::is_header(&path);
                if !is_code {
                    return None;
                }
                let text = open.remove(&path);
                let text = text.or_else(|| {
                    let bytes = std::fs::read(&path).ok()?;
                    Some(clover_workspace::text::decode(&bytes)?.source)
                })?;
                Some((path, text))
            });
            Graph::new(&texts.collect::<Vec<_>>(), &folders, is_notebook)
        })
    }

    fn show_hierarchy(
        &mut self,
        subject: Subject,
        root: Found,
        graph: Option<Graph>,
        cx: &mut Context<Self>,
    ) {
        let asker: Asker = match graph {
            Some(graph) => Rc::new(move |target, direction, _| {
                Task::ready(Ok(related_files(&graph, target, direction)))
            }),
            None => {
                let code = self.code.downgrade();
                Rc::new(move |target, direction, cx| {
                    let answer = code.update(cx, |code, cx| code.related(target, direction, cx));
                    answer.unwrap_or_else(|_| Task::ready(Ok(Vec::new())))
                })
            }
        };
        let folder = self.folder.clone();
        self.hierarchy.update(cx, |hierarchy, cx| {
            hierarchy.start(subject, root, folder, asker, cx);
        });
        self.show_panel(Panel::Hierarchy, cx);
    }

    /// They were about another folder.
    pub(super) fn forget_answers(&mut self, cx: &mut Context<Self>) {
        self.uses = None;
        self.hierarchy.update(cx, Hierarchy::clear);
        self.asking_layout = None;
        self.type_layout.update(cx, TypeLayout::clear);
        if matches!(
            self.panel,
            Some(Panel::Uses | Panel::Hierarchy | Panel::TypeLayout)
        ) {
            self.panel = None;
        }
    }

    pub(super) fn on_hierarchy(
        &mut self,
        _: &Entity<Hierarchy>,
        event: &HierarchyEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let HierarchyEvent::Open(path, place) = event;
        self.show_place(path, *place, window, cx);
    }
}

fn file(path: PathBuf, line: u32) -> Found {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Found {
        name: name.into_owned(),
        kind: None,
        place: Some((path.clone(), Position::new(line, 0))),
        times: 1,
        target: Some(Target::File(path)),
    }
}

fn related_files(graph: &Graph, target: &Target, direction: Direction) -> Vec<Found> {
    let Target::File(path) = target else {
        return Vec::new();
    };
    if direction == Direction::Up {
        let others = graph.who_includes(path).into_iter();
        return others
            .map(|(path, line)| file(path.to_owned(), line))
            .collect();
    }
    let included = graph.of(path).iter().map(|included| match &included.path {
        Some(path) => file(path.clone(), 0),
        None => Found {
            name: included.name.clone(),
            kind: None,
            place: None,
            times: 1,
            target: None,
        },
    });
    included.collect()
}
