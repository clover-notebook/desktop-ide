//! Opening, saving and closing files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_github::links::is_for_app;
use clover_ides::Ide;
use clover_settings::commands::Command;
use clover_toolchain::language::Language;
use clover_words::{plural, t};
use clover_workspace::files::new_path;
use clover_workspace::search::{self, Query};
use clover_workspace::watch::Watch;
use clover_workspace::{files, save, text};
use gpui_kit::component::input::RopeExt;
use gpui_kit::{prelude::*, *};

use super::git::is_of_git;
use super::run::Goal;
use super::{MOST_FILES, Pane, Place, SETTLE, Side, Tab, Workbench};
use crate::ask::{self, Answer, ask, failed, tell};
use crate::bookmarks;
use crate::comparison::Before;
use crate::coverage;
use crate::debug_marks;
use crate::document::{Document, DocumentEvent, SaveError, Stores, same_place};
use crate::explorer::Explorer;
use crate::notebook::{self, cell_of, file_of};
use crate::pages::is_zip;
use crate::places;
use crate::preferences::{self, settings};
use crate::profiler;
use crate::setup;
use crate::snippets;
use crate::together::is_visit;

const C_START: &str =
    "#include <stdio.h>\n\nint main(void) {\n    printf(\"Hello!\\n\");\n    return 0;\n}\n";
const CPP_START: &str = "#include <iostream>\n\nint main() {\n    std::cout << \"Hello!\\n\";\n}\n";

impl Workbench {
    fn untitled_folder() -> PathBuf {
        places::data().join("untitled")
    }

    pub(super) fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // These can be a folder, files, or a link. Desktops of Linux may write a file as an
        // address.
        let mut link = None;
        let mut asked = Vec::new();
        for given in std::env::args_os().skip(1) {
            let words = given.to_str();
            if let Some(words) = words.filter(|words| is_for_app(words)) {
                link = Some(words.to_owned());
                continue;
            }
            let path = words.and_then(super::path_of);
            asked.extend(std::path::absolute(path.unwrap_or_else(|| given.into())).ok());
        }
        let side = (!self.session.is_side_closed).then_some(self.session.side);
        let reopen = settings(cx).files.reopen;
        let mut opens_project = false;
        if let [path] = &mut asked[..]
            && let Some(folder) = self.project_to_open(path)
        {
            *path = folder;
            opens_project = true;
        }
        let folder = match asked.iter().find(|path| path.is_dir()) {
            Some(folder) => Some(folder.clone()),
            // A link shows something else, so nothing of the last time comes before it.
            None if link.is_some() || !asked.is_empty() => None,
            None => self
                .session
                .folder
                .clone()
                .filter(|folder| reopen && folder.is_dir()),
        };
        match folder {
            Some(folder) => self.open_folder(&folder, window, cx),
            None if asked.is_empty() && link.is_none() && reopen => self.reopen_tabs(window, cx),
            None => {}
        }
        // Of a project that is opened for the first time, the files are the best start.
        self.side = if opens_project {
            Some(Side::Files)
        } else {
            side
        };
        // Text that was never saved comes back whatever the settings say.
        for unsaved in cx.global::<Stores>().recovery.all() {
            if unsaved.path.starts_with(Self::untitled_folder()) {
                self.pane = 0;
                let document = Document::untitled(unsaved.path, &unsaved.text, window, cx);
                self.add_document(document, window, cx);
            } else if unsaved.path.is_file() {
                self.open_file(&unsaved.path, window, cx);
            } else {
                // Its file is gone, so the text goes on as a new one.
                let extension = unsaved
                    .path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy();
                self.new_untitled(&extension, &unsaved.text, window, cx);
                if let Some(document) = self.active_document() {
                    document.read(cx).keep_now(cx);
                    let _ = cx.global::<Stores>().recovery.forget(&unsaved.path);
                }
            }
        }
        for path in asked.into_iter().filter(|path| !path.is_dir()) {
            if path.is_file() {
                self.open_file(&path, window, cx);
            } else {
                let message = t!("There is no file or folder {path}.", path = path.display());
                window.defer(cx, |window, cx| failed(message, window, cx));
            }
        }
        self.update_start_page(cx);
        if let Some(link) = link {
            // Its question needs the window, which is still being made.
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                this.update(cx, |this, cx| {
                    this.open_link_from_outside(&link, window, cx);
                });
            });
        }
    }

    fn reopen_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.folder.clone().unwrap_or_default();
        let Some(open) = self.session.tabs.get(&key).cloned() else {
            return;
        };
        // New files come back from the recovery folder, not from what was
        // written there to build them.
        let is_here = |path: &PathBuf| !path.starts_with(Self::untitled_folder()) && path.is_file();
        self.pinned = open.pinned.iter().cloned().collect();
        let is_first = |path: &&PathBuf| !open.beside.contains(path) || open.twice.contains(path);
        // Before the files, so that they come in front of it. It has none to read yet.
        if open.code_map.is_some() && !open.is_map_beside {
            self.show_code_map(window, cx);
        }
        let first = open.files.iter().filter(|path| is_here(path));
        for path in first.filter(is_first) {
            self.open_file(path, window, cx);
        }
        for path in open.beside.iter().filter(|path| is_here(path)) {
            self.open_beside(path, window, cx);
        }
        if open.code_map.is_some() && open.is_map_beside {
            if self.panes.len() == 1 && !self.panes[0].tabs.is_empty() {
                self.panes.push(Pane::default());
            }
            self.pane = self.panes.len() - 1;
            self.show_code_map(window, cx);
        }
        // The one where someone worked comes last, and gets the keyboard.
        let is_beside = |path: &PathBuf| open.beside.contains(path);
        let works_beside = open.active.as_ref().is_some_and(is_beside)
            && (open.other.as_ref())
                .is_some_and(|other| !is_beside(other) || open.twice.contains(other));
        let last = self.panes.len() - 1;
        let (here, there) = if works_beside { (last, 0) } else { (0, last) };
        for (pane, path) in [(there, open.other.clone()), (here, open.active.clone())] {
            if let Some(path) = path.filter(is_here) {
                self.pane = pane;
                self.open_file(&path, window, cx);
            }
        }
        if open.shows_assembly {
            self.show_assembly(window, cx);
        }
        if open.code_map == Some(true) {
            self.show_code_map(window, cx);
        }
    }

    pub(super) fn update_start_page(&self, cx: &mut Context<Self>) {
        let exists = |paths: &[PathBuf]| {
            paths
                .iter()
                .filter(|path| path.exists())
                .cloned()
                .collect::<Vec<_>>()
        };
        let folders = exists(&self.session.recent_folders);
        let files = exists(&self.session.recent_files);
        let newer = self.newer();
        self.start_page.update(cx, |page, cx| {
            (page.folders, page.files) = (folders, files);
            page.newer = newer;
            cx.notify();
        });
    }

    pub(super) fn open_folder(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_folder(Some(path), window, cx);
        self.close_all(window, cx);
        self.folder = Some(path.to_owned());
        (self.files, self.files_read) = (Arc::default(), 0);
        self.forget_answers(cx);
        self.deeper = Default::default();
        self.show_bookmarks_of_folder(cx);
        self.read_snippets(cx);
        self.set_up_code(cx);
        if !is_visit(path) {
            self.session.opened_folder(path);
        }
        self.explorer.update(cx, |explorer, cx| {
            explorer.set_root(Some(path.to_owned()), cx);
        });
        self.side = Some(Side::Files);
        self.watch_folder(path, window, cx);
        self.list_files(cx);
        if settings(cx).files.reopen {
            self.reopen_tabs(window, cx);
        }
        self.save_session(cx);
        self.update_start_page(cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    pub(super) fn close_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_folder(None, window, cx);
        self.close_all(window, cx);
        self.folder = None;
        self.session.folder = None;
        (self.watch, self.watching) = (None, None);
        (self.files, self.files_read) = (Arc::default(), 0);
        self.forget_answers(cx);
        self.deeper = Default::default();
        self.read_snippets(cx);
        self.show_bookmarks_of_folder(cx);
        self.set_up_code(cx);
        self.explorer
            .update(cx, |explorer, cx| explorer.set_root(None, cx));
        self.save_session(cx);
        self.update_start_page(cx);
        cx.notify();
    }

    /// Remembers the tabs for the next time and saves what isn't saved. New
    /// files without a name stay open.
    fn close_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_session(cx);
        let mut kept = Vec::new();
        for document in self.documents() {
            if document.read(cx).untitled {
                kept.push(Tab::Document(document));
            } else {
                document.read(cx).keep_now(cx);
            }
        }
        self.panes = vec![Pane {
            tabs: kept,
            ..Pane::default()
        }];
        self.pane = 0;
        self.back.clear();
        self.forward.clear();
        window.focus(&self.focus, cx);
    }

    pub(super) fn list_files(&mut self, cx: &mut Context<Self>) {
        self.read_files(cx).detach();
    }

    /// Ends once the new list is there.
    pub(super) fn read_files(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let Some(folder) = self.folder.clone() else {
            return Task::ready(());
        };
        self.files_asked += 1;
        let asked = self.files_asked;
        let work = cx
            .background_executor()
            .spawn(async move { (files::all(&folder, MOST_FILES), folder) });
        cx.spawn(async move |this, cx| {
            let (files, folder) = work.await;
            let _ = this.update(cx, |this, cx| {
                // An older answer can come after a newer one.
                if this.folder.as_ref() == Some(&folder) && asked > this.files_read {
                    (this.files, this.files_read) = (Arc::new(files), asked);
                    this.set_up_code(cx);
                    cx.notify();
                }
            });
        })
    }

    fn read_snippets(&self, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        snippets::all(cx).update(cx, |all, cx| all.read_project(folder, cx));
    }

    fn watch_folder(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let (sender, changes) = async_channel::unbounded();
        let watch = Watch::start(folder, move |paths| {
            let _ = sender.try_send(paths);
        });
        self.watch = match watch {
            Ok(watch) => Some(watch),
            Err(error) => {
                tell(
                    t!(
                        "Changes by other programs won't show by themselves: {error}",
                        error
                    ),
                    window,
                    cx,
                );
                None
            }
        };
        self.watching = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(mut paths) = changes.recv().await {
                cx.background_executor().timer(SETTLE).await;
                while let Ok(more) = changes.try_recv() {
                    paths.extend(more);
                }
                let done = this.update_in(cx, |this, window, cx| {
                    this.git_changed(&paths, cx);
                    paths.retain(|path| !is_of_git(path));
                    if paths.is_empty() {
                        return;
                    }
                    this.files_changed(window, cx);
                    this.sync.update(cx, |sync, cx| sync.soon(cx));
                    this.look_again_at(&paths, cx);
                    this.changed_together(&paths, window, cx);
                    if paths.iter().any(|path| snippets::is_of_project(path)) {
                        this.read_snippets(cx);
                    }
                    this.builder
                        .update(cx, |builder, cx| builder.changed(&paths, cx));
                    this.code
                        .update(cx, |code, cx| code.changed_on_disk(paths, cx));
                });
                if done.is_err() {
                    break;
                }
            }
        }));
    }

    pub(super) fn files_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list_files(cx);
        self.explorer.update(cx, Explorer::refresh);
        self.refresh_documents(window, cx);
    }

    pub(super) fn refresh_documents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for document in self.documents() {
            let fine = document.update(cx, |document, cx| document.refresh(window, cx));
            if !fine {
                self.ask_about_change(document, window, cx);
            }
        }
    }

    /// Both this app and another program changed a file.
    fn ask_about_change(
        &mut self,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::WindowExt;
        if window.has_active_dialog(cx) {
            return;
        }
        let name = document.read(cx).name();
        let this = cx.entity();
        let answer = |words: &'static str,
                      act: fn(&mut Self, _, &mut Window, &mut Context<Self>)| {
            let (this, document) = (this.clone(), document.clone());
            Answer::new(words, move |window, cx| {
                this.update(cx, |this, cx| act(this, document.clone(), window, cx));
            })
        };
        ask(
            t!("{name} also changed outside", name),
            t(
                "Another program changed this file while it had unsaved changes here. A version that you replace stays in the history of the file. If you ignore it, your changes aren't saved until you choose. Saving asks again.",
            ),
            vec![
                answer(t("Ignore for now"), Self::ignore_other_version),
                answer(t("Use the other version"), Self::take_other_version),
                answer(t("Keep mine"), Self::keep_my_version),
                answer(t("See the conflict"), Self::see_both_versions).main(),
            ],
            window,
            cx,
        );
    }

    fn ignore_other_version(
        &mut self,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        document.update(cx, |document, cx| document.ignore_other(cx));
        self.ask_about_others(window, cx);
    }

    /// Shows the version of the other program beside the text here, with the choice.
    fn see_both_versions(
        &mut self,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        document.update(cx, |document, cx| document.ignore_other(cx));
        let path = document.read(cx).path.clone();
        self.compare(&path, Before::Saved, window, cx);
    }

    pub(super) fn take_other_version(
        &mut self,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kept = document.update(cx, |document, cx| {
            let mine = document.bytes(cx);
            let history = &cx.global::<Stores>().history;
            history.keep(&document.path, &mine)?;
            document.reload(window, cx);
            Ok(())
        });
        self.after_choice(kept, &document, window, cx);
    }

    pub(super) fn keep_my_version(
        &mut self,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = document.read(cx).path.clone();
        let kept = match std::fs::read(&path) {
            Ok(theirs) => cx.global::<Stores>().history.keep(&path, &theirs),
            // Without a file, there is nothing to lose.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
        if kept.is_err() {
            return self.after_choice(kept, &document, window, cx);
        }
        let saved = document.update(cx, |document, cx| document.save(true, cx));
        cx.spawn_in(window, async move |this, cx| {
            if saved.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.after_choice(Ok(()), &document, window, cx);
                });
            }
        })
        .detach();
    }

    /// Without a copy in the history, nothing was replaced.
    fn after_choice(
        &mut self,
        kept: std::io::Result<()>,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = document.read(cx).name();
        if let Err(error) = kept {
            document.update(cx, |document, cx| document.ignore_other(cx));
            let words = t!(
                "Nothing was changed, because {name} can't be kept in the history: {error}",
                name,
                error
            );
            return failed(words, window, cx);
        }
        self.history.update(cx, |history, cx| history.refresh(cx));
        self.close_choice(&document.read(cx).path.clone(), window, cx);
        self.ask_about_others(window, cx);
    }

    /// Other files can wait for the same question.
    fn ask_about_others(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |this, window, cx| {
            this.refresh_documents(window, cx);
        });
    }

    /// Opens a file or goes to its tab.
    pub(super) fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if path.is_dir() {
            self.open_folder(path, window, cx);
        } else if is_zip(path) {
            self.open_zip(path, window, cx);
        } else if let Some(folder) = self.project_to_open(path) {
            self.open_folder(&folder, window, cx);
        } else {
            self.open_file(path, window, cx);
        }
    }

    /// The folder to open for a project file of Code::Blocks or Visual Studio. One of the
    /// folder that is open already is wanted as a text.
    fn project_to_open(&self, path: &Path) -> Option<PathBuf> {
        let is_open = (self.folder.as_ref()).is_some_and(|folder| path.starts_with(folder));
        let folder = Ide::folder_of(path).filter(|_| !is_open && path.is_file())?;
        Some(folder.to_owned())
    }

    pub(super) fn open_file(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Document>> {
        let mut places = self.places_of_documents();
        places.retain(|(_, _, document)| document.read(cx).path == path);
        // A file that is seen twice is also in the pane where someone works.
        let here = places.iter().find(|(pane, _, _)| *pane == self.pane);
        if let Some((pane, tab, document)) = here.or(places.first()).cloned() {
            self.activate(pane, tab, window, cx);
            return Some(document);
        }
        match Document::open(path, window, cx) {
            Ok(document) => {
                let folder = self.folder.as_ref();
                let is_own = folder.is_some_and(|folder| path.starts_with(folder));
                if !is_own && places::is_of_tools(path) {
                    document.update(cx, |document, cx| document.lock(true, cx));
                }
                if !is_visit(path) {
                    self.session.opened_file(path);
                }
                self.add_document(document.clone(), window, cx);
                if document.read(cx).is_outdated() {
                    // The window may still be opening.
                    cx.defer_in(window, |this, window, cx| {
                        this.refresh_documents(window, cx)
                    });
                }
                Some(document)
            }
            Err(error) => {
                let name = self.short_path(path);
                failed(
                    t!("{name} can't be opened: {error}", name, error),
                    window,
                    cx,
                );
                None
            }
        }
    }

    pub(super) fn places_of_documents(&self) -> Vec<(usize, usize, Entity<Document>)> {
        let mut found = Vec::new();
        for (pane, tabs) in self.panes.iter().enumerate() {
            for (tab, content) in tabs.tabs.iter().enumerate() {
                if let Tab::Document(document) = content {
                    found.push((pane, tab, document.clone()));
                }
            }
        }
        found
    }

    pub(super) fn add_document(
        &mut self,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(&document, window, Self::on_document)
            .detach();
        cx.observe(&document, |_, _, cx| cx.notify()).detach();
        self.code.update(cx, |code, cx| code.follow(&document, cx));
        if let Some(editor) = document.read(cx).editor().cloned() {
            self.hints
                .update(cx, |hints, cx| hints.follow(&editor, &document, window, cx));
            snippets::all(cx).update(cx, |all, cx| all.follow(&editor, cx));
        }
        self.follow_breakpoints(&document, cx);
        self.follow_changes(&document, window, cx);
        self.show_as_before(&document, window, cx);
        let path = document.read(cx).path.clone();
        let opened = document.clone();
        self.add_tab(Tab::Document(document), window, cx);
        self.follow_in_comparisons(&path, cx);
        self.follow_in_merge_pages(&path, cx);
        self.opened_together(&opened, window, cx);
    }

    pub(super) fn add_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[self.pane];
        let pinned = pane.tabs.iter().filter(|tab| self.is_pinned(tab, cx));
        let pinned = if self.is_pinned(&tab, cx) {
            0
        } else {
            pinned.count()
        };
        let pane = &mut self.panes[self.pane];
        let at = if pane.tabs.is_empty() {
            0
        } else {
            pane.active + 1
        };
        let at = at.max(pinned).min(pane.tabs.len());
        pane.tabs.insert(at, tab);
        self.activate(self.pane, at, window, cx);
    }

    pub(super) fn activate(
        &mut self,
        pane: usize,
        tab: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pane = pane;
        self.panes[pane].active = tab;
        self.panes[pane].scroll.scroll_to_item(tab);
        if let Some(document) = self.active_document() {
            let path = document.read(cx).path.clone();
            self.explorer
                .update(cx, |explorer, cx| explorer.reveal(&path, cx));
        }
        self.focus_editor(window, cx);
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn on_document(
        &mut self,
        document: &Entity<Document>,
        event: &DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DocumentEvent::Changed => {
                let path = document.read(cx).path.clone();
                if !document.read(cx).is_code_changed(cx) {
                    // New results of a notebook say nothing about its code.
                } else if self.code.read(cx).problems(&path, cx).is_some() {
                    // clangd says from now on what is wrong in this file or its cells.
                    self.runner.problems.retain(|problem| {
                        problem.file != path && problem.file.parent() != Some(&path)
                    });
                } else {
                    self.runner.mark_outdated(&path);
                }
                self.code.update(cx, |code, cx| code.changed(&path, cx));
                self.outline_changed(&path, cx);
                self.todos_changed(cx);
                self.code_map_changed(cx);
                self.refresh_blocks(None, window, cx);
                self.layout_changed(cx);
                self.assembly_changed(cx);
                self.move_breakpoints(document, cx);
                self.share_document(document, cx);
            }
            DocumentEvent::Run(which) => {
                self.run_cells(document, *which, Goal::Run, window, cx);
            }
            DocumentEvent::Debug(which) => {
                self.debugger
                    .update(cx, |debugger, _| debugger.forget_cursor());
                self.run_cells(document, *which, Goal::Debug, window, cx);
            }
            DocumentEvent::CellEditor(cell, editor) => {
                self.together
                    .update(cx, |together, _| together.is_moved = true);
                if let Some(view) = document.read(cx).notebook() {
                    let place = debug_marks::Place::of_cell(view.downgrade(), *cell);
                    coverage::follow(&self.covered, editor, place.clone(), cx);
                    profiler::follow(&self.measured, editor, place.clone(), cx);
                    debug_marks::follow(&self.debugger, editor, place.clone(), cx);
                    bookmarks::follow(&self.bookmarks, editor, place, cx);
                }
                self.code.update(cx, |code, cx| {
                    code.help(editor, document, Some(*cell), true, cx);
                });
                self.hints.update(cx, |hints, cx| {
                    hints.follow(editor, document, window, cx);
                });
                snippets::all(cx).update(cx, |all, cx| all.follow(editor, cx));
            }
            DocumentEvent::Open(path, place) => {
                self.follow_link(path, place.as_deref(), window, cx);
            }
            DocumentEvent::Unpack => {
                let path = document.read(cx).path.clone();
                self.open_zip(&path, window, cx);
            }
            DocumentEvent::GoTo(line, column) => {
                let (line, column) = (*line, *column);
                document.update(cx, |document, cx| document.go_to(line, column, window, cx));
                self.focus_editor(window, cx);
            }
            DocumentEvent::Say(words) => tell(words.clone(), window, cx),
            DocumentEvent::KeepFailed(error) => ask::not_kept(error, window, cx),
            DocumentEvent::Saved => {
                let path = document.read(cx).path.clone();
                self.code.update(cx, |code, cx| code.saved(&path, cx));
                self.look_deeper_again(&path, window, cx);
                self.builder.update(cx, |builder, cx| {
                    builder.changed(std::slice::from_ref(&path), cx)
                });
                self.history.update(cx, |history, cx| history.refresh(cx));
                self.sync.update(cx, |sync, cx| sync.soon(cx));
                if path.file_name().is_some_and(|name| name == ".editorconfig") {
                    cx.defer_in(window, |this, window, cx| {
                        for document in this.views() {
                            document.update(cx, |document, cx| document.apply_settings(window, cx));
                        }
                    });
                }
                if path == snippets::path() {
                    snippets::all(cx).update(cx, |all, cx| all.read_again(cx));
                }
                if document.read(cx).path == preferences::path() {
                    cx.defer_in(window, |_, window, cx| {
                        for problem in preferences::reload(cx) {
                            failed(t!("Your settings file: {problem}", problem), window, cx);
                        }
                    });
                }
            }
            DocumentEvent::SaveFailed(SaveError::Untitled) => {}
            DocumentEvent::SaveFailed(SaveError::ChangedOutside) => {
                self.ask_about_change(document.clone(), window, cx);
            }
            DocumentEvent::SaveFailed(SaveError::Failed(error)) => {
                let name = document.read(cx).name();
                failed(
                    t!(
                        "{name} can't be saved: {error}. Your text is safe in the app. Try “Save as”.",
                        name,
                        error
                    ),
                    window,
                    cx,
                );
            }
        }
    }

    pub(super) fn new_program(&mut self, cpp: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (extension, start) = if cpp {
            ("cpp", CPP_START)
        } else {
            ("c", C_START)
        };
        self.new_untitled(extension, start, window, cx);
        if !settings(cx).build.setup_done {
            let language = if cpp { Language::Cpp } else { Language::C };
            setup::open(language, window, cx);
        }
    }

    pub(super) fn open_tutorial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys = |command| preferences::shortcut(command, cx).unwrap_or_default();
        let text = crate::tutorial::program(
            clover_words::language(),
            &[
                ("{run}", &keys(Command::Run)),
                ("{stop}", &keys(Command::Stop)),
                ("{checked}", &keys(Command::RunChecked)),
                ("{search}", &keys(Command::Palette)),
            ],
        );
        self.new_untitled("c", &text, window, cx);
    }

    pub(super) fn open_notebook_tutorial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys = |command| preferences::shortcut(command, cx).unwrap_or_default();
        let notebook = clover_cells::tutorial::notebook(
            clover_words::language(),
            &[
                ("{cell}", &keys(Command::RunCell)),
                ("{run}", &keys(Command::Run)),
                ("{save}", &keys(Command::Save)),
            ],
        );
        self.new_untitled("ccnb", &notebook.write(), window, cx);
    }

    pub(super) fn new_untitled(
        &mut self,
        extension: &str,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let taken: Vec<PathBuf> = self
            .documents()
            .iter()
            .map(|document| document.read(cx).path.with_extension(""))
            .collect();
        let path = (1..)
            .map(|number| Self::untitled_folder().join(format!("Untitled-{number}")))
            .find(|path| !taken.contains(path))
            .expect("numbers don't end");
        let path = path.with_extension(extension);
        let document = Document::untitled(path, source, window, cx);
        self.add_document(document, window, cx);
    }

    /// Saves as the user asked for it, so it also tidies up.
    pub(super) fn save(
        &mut self,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if settings(cx).editor.format_on_save && self.can_format(document, cx) {
            let document = document.clone();
            let formatted = self.format(&document, None, window, cx);
            cx.spawn_in(window, async move |this, cx| {
                // Work is saved also when its layout stays as it is.
                let _ = formatted.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.save_as_it_is(&document, window, cx);
                });
            })
            .detach();
        } else {
            self.save_as_it_is(document, window, cx);
        }
    }

    fn save_as_it_is(
        &mut self,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if document.read(cx).untitled {
            self.save_as(document.clone(), false, window, cx);
        } else {
            document.update(cx, |document, cx| {
                document.tidy(window, cx);
                document.save(false, cx).detach();
            });
            self.run_after_save(document, window, cx);
        }
    }

    /// Asks for a place. With `close`, the tab closes once it is saved.
    pub(super) fn save_as(
        &mut self,
        document: Entity<Document>,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let read = document.read(cx);
        let folder = match read.path.parent() {
            Some(folder) if !read.untitled => folder.to_owned(),
            _ => self.folder.clone().unwrap_or_else(places::home),
        };
        let answer = cx.prompt_for_new_path(&folder, Some(&read.name()));
        let before = read.path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let path = match answer.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |_, window, cx| {
                        ask::no_file_window(&error, window, cx);
                    });
                    return;
                }
                _ => return,
            };
            let saved = document.update_in(cx, |document, window, cx| {
                document.save_as(path.clone(), window, cx)
            });
            let Ok(saved) = saved else { return };
            let saved = saved.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if saved {
                    this.settle_second_views(window, cx);
                    this.session.opened_file(&path);
                    this.files_changed(window, cx);
                    this.debugger.update(cx, |debugger, cx| {
                        debugger.moved(&before, &path, cx);
                    });
                    this.bookmarks.update(cx, |bookmarks, cx| {
                        bookmarks.moved(&before, &path, cx);
                    });
                    this.covered
                        .update(cx, |covered, cx| covered.renamed(&before, &path, cx));
                    this.measured
                        .update(cx, |measured, cx| measured.renamed(&before, &path, cx));
                    if close {
                        this.remove_document(&document, window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Saves every file that has a name. The answer is whether all worked.
    pub(super) fn save_all(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        let mut saves = Vec::new();
        for document in self.documents() {
            if !document.read(cx).untitled {
                saves.push(document.update(cx, |document, cx| document.save(false, cx)));
            }
        }
        cx.spawn(async move |_, _| {
            let mut fine = true;
            for save in saves {
                fine &= save.await;
            }
            fine
        })
    }

    pub(super) fn close_tab(
        &mut self,
        pane: usize,
        tab: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(content) = self.panes.get(pane).and_then(|pane| pane.tabs.get(tab)) else {
            return;
        };
        let Some(document) = content.document().cloned() else {
            return self.remove_tab(pane, tab, window, cx);
        };
        let read = document.read(cx);
        if !read.dirty || self.is_seen_twice(&document, cx) {
            return self.remove_tab(pane, tab, window, cx);
        }
        let saves_itself = settings(cx).files.auto_save != clover_settings::settings::AutoSave::Off;
        // The others have the text already, so leaving it out here would only confuse.
        let is_shared = self.is_shared(&read.path, cx);
        if (saves_itself || is_shared) && !read.untitled {
            let saved = document.update(cx, |document, cx| document.save(false, cx));
            cx.spawn_in(window, async move |this, cx| {
                if saved.await {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.remove_document(&document, window, cx);
                    });
                }
            })
            .detach();
            return;
        }
        self.activate(pane, tab, window, cx);
        let name = document.read(cx).name();
        let this = cx.entity();
        let (dropped, saved, other) = (document.clone(), document, this.clone());
        ask(
            t!("Save {name}?", name),
            t("Its changes are lost if you don't save them."),
            vec![
                Answer::close(t("Cancel")),
                Answer::new(t("Don't save"), move |window, cx| {
                    dropped.update(cx, |document, cx| document.discard(cx));
                    this.update(cx, |this, cx| this.remove_document(&dropped, window, cx));
                }),
                Answer::new(t("Save"), move |window, cx| {
                    let saved = saved.clone();
                    other.update(cx, |this, cx| this.save_and_close(saved, window, cx));
                })
                .main(),
            ],
            window,
            cx,
        );
    }

    pub(super) fn save_and_close(
        &mut self,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if document.read(cx).untitled {
            return self.save_as(document, true, window, cx);
        }
        let saved = document.update(cx, |document, cx| {
            document.tidy(window, cx);
            document.save(false, cx)
        });
        cx.spawn_in(window, async move |this, cx| {
            if saved.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.remove_document(&document, window, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn remove_document(
        &mut self,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self
            .places_of_documents()
            .into_iter()
            .find(|place| place.2 == *document);
        if let Some((pane, tab, _)) = place {
            self.remove_tab(pane, tab, window, cx);
        }
    }

    pub(super) fn remove_tab(
        &mut self,
        pane: usize,
        tab: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = &mut self.panes[pane];
        let removed = tabs.tabs.remove(tab);
        if let Tab::Document(document) = &removed {
            let document = document.read(cx);
            if !document.untitled {
                self.closed.push(document.path.clone());
            }
        }
        if tabs.active > tab || tabs.active >= tabs.tabs.len() {
            tabs.active = tabs.active.saturating_sub(1);
        }
        if tabs.tabs.is_empty() && self.panes.len() > 1 {
            self.panes.remove(pane);
            self.pane = 0;
        }
        if let Tab::Topic(page) = &removed {
            self.topic_closed(page, cx);
        }
        self.settle_second_views(window, cx);
        self.focus_editor(window, cx);
        self.save_session(cx);
        self.update_start_page(cx);
        cx.notify();
    }

    pub(super) fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(path) = self.closed.pop() {
            if path.is_file() {
                self.open_file(&path, window, cx);
                return;
            }
        }
    }

    pub(super) fn moved(
        &mut self,
        from: &Path,
        to: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_history(from, to, cx);
        self.follow_in_project(from, to, window, cx);
        self.repair_names(from, to, window, cx);
        self.moved_together(from, to, cx);
        self.follow_moved(from, to, window, cx);
    }

    /// Everything of the window that belongs to a file goes on with its new name.
    pub(super) fn follow_moved(
        &mut self,
        from: &Path,
        to: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.debugger
            .update(cx, |debugger, cx| debugger.moved(from, to, cx));
        self.bookmarks
            .update(cx, |bookmarks, cx| bookmarks.moved(from, to, cx));
        self.covered
            .update(cx, |covered, cx| covered.renamed(from, to, cx));
        self.measured
            .update(cx, |measured, cx| measured.renamed(from, to, cx));
        self.deeper.renamed(from, to);
        let pinned = std::mem::take(&mut self.pinned).into_iter();
        let renamed = pinned.map(|path| new_path(&path, from, to).unwrap_or(path));
        self.pinned = renamed.collect();
        let stores = cx.global::<Stores>().clone();
        for document in self.documents() {
            document.update(cx, |document, cx| {
                let Some(path) = new_path(&document.path, from, to) else {
                    return;
                };
                let _ = stores.recovery.forget(&document.path);
                document.moved(path, window, cx);
            });
            self.code.update(cx, |code, cx| code.follow(&document, cx));
            self.follow_breakpoints(&document, cx);
            self.follow_changes(&document, window, cx);
        }
        self.settle_second_views(window, cx);
        self.files_changed(window, cx);
    }

    pub(super) fn deleted(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let (second, first): (Vec<_>, Vec<_>) = self
            .views()
            .into_iter()
            .partition(|document| document.read(cx).beside.is_some());
        for document in second.into_iter().chain(first) {
            if document.read(cx).path.starts_with(path) {
                document.update(cx, |document, cx| document.discard(cx));
                self.remove_document(&document, window, cx);
            }
        }
        self.debugger
            .update(cx, |debugger, cx| debugger.deleted(path, cx));
        self.bookmarks
            .update(cx, |bookmarks, cx| bookmarks.deleted(path, cx));
        self.deeper.deleted(path);
        self.deleted_together(path, cx);
        self.list_files(cx);
    }

    /// The cursor's place now, before it jumps elsewhere.
    pub(super) fn remember_place(&mut self, cx: &App) {
        if let Some(place) = self.place(cx)
            && self.back.last() != Some(&place)
        {
            self.back.push(place);
            self.forward.clear();
        }
    }

    /// The file or the cell with the cursor, its line and its column, as compilers count.
    pub(super) fn exact_place(&self, cx: &App) -> Option<(PathBuf, u32, u32)> {
        let document = self.active_document()?.read(cx);
        let path = match document.notebook() {
            Some(view) => document.path.join(view.read(cx).name_of_chosen()?),
            None => document.path.clone(),
        };
        let editor = document.editor_in_use(cx)?.read(cx);
        let line = editor.cursor_position().line;
        let start = editor.text().line_start_offset(line as usize);
        Some((path, line + 1, (editor.cursor() - start) as u32 + 1))
    }

    pub(super) fn place(&self, cx: &App) -> Option<Place> {
        let document = self.active_document()?;
        let document = document.read(cx);
        let editor = document.editor()?.read(cx);
        let line = editor.cursor_position().line;
        let start = editor.text().line_start_offset(line as usize);
        Some(Place {
            path: document.path.clone(),
            line: line + 1,
            column: (editor.cursor() - start) as u32 + 1,
        })
    }

    pub(super) fn travel(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.place(cx);
        let from = if back {
            &mut self.back
        } else {
            &mut self.forward
        };
        let Some(place) = from.pop() else { return };
        let to = if back {
            &mut self.forward
        } else {
            &mut self.back
        };
        to.extend(now);
        if let Some(document) = self.open_file(&place.path, window, cx) {
            document.update(cx, |document, cx| {
                // A page is still where it was.
                if !document.shown().hides_text() {
                    document.go_to(place.line, place.column, window, cx);
                }
            });
        }
    }

    /// Changes open files in their editors, where it can be undone, and others on
    /// the disk, with the version before in their history.
    pub(super) fn replace_in_files(
        &mut self,
        query: &Query,
        replacement: &str,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(expression) = query.compile() else {
            return;
        };
        let files: BTreeSet<_> = paths.iter().map(|path| file_of(path)).collect();
        let files = plural(files.len(), "{count} file", "{count} files", &[]);
        let title = t!("Replace in {files}?", files);
        let (query, replacement) = (query.clone(), replacement.to_owned());
        let this = cx.entity();
        let act = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                let new = |_: &Path, text: &str| {
                    Some(search::replace(
                        &expression,
                        text,
                        &replacement,
                        query.pattern,
                    ))
                };
                let failures = this.change_files(&paths, new, window, cx);
                if failures.is_empty() {
                    tell(t!("Replaced in {files}", files), window, cx);
                } else {
                    failed(
                        t!(
                            "These files didn't change. {names}",
                            names = failures.join(", ")
                        ),
                        window,
                        cx,
                    );
                }
                this.search.update(cx, |search, cx| search.search(cx));
            });
        };
        ask(
            title,
            t(
                "Open files can be undone in the editor. The earlier versions of all files stay in their history.",
            ),
            vec![
                Answer::close(t("Cancel")),
                Answer::new(t("Replace all"), act).main(),
            ],
            window,
            cx,
        );
    }

    /// Gives files new text: in the editor when they are open, so that it can be
    /// undone, or else on the disk, with the text before in their history. The answer
    /// is what went wrong.
    pub(super) fn change_files(
        &mut self,
        paths: &[PathBuf],
        new: impl Fn(&Path, &str) -> Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<String> {
        let stores = cx.global::<Stores>().clone();
        let (mut failures, mut closed) = (Vec::new(), Vec::new());
        let mut notebooks: BTreeMap<&Path, Vec<PathBuf>> = BTreeMap::new();
        for path in paths {
            if let Some((notebook, cell)) = cell_of(path) {
                let document = self.document_at(notebook, cx);
                let view = document.and_then(|document| document.read(cx).notebook().cloned());
                let Some(view) = view else {
                    let cells: &mut Vec<PathBuf> = notebooks.entry(notebook).or_default();
                    cells.push(path.clone());
                    continue;
                };
                view.update(cx, |view, cx| {
                    let text = view.texts(cx).into_iter().nth(cell);
                    if let Some(text) = text.and_then(|(_, text)| new(path, &text)) {
                        view.set_text(cell, text, same_place, window, cx);
                    }
                });
                continue;
            }
            if let Some(document) = self.document_at(path, cx) {
                document.update(cx, |document, cx| {
                    if let Some(text) = new(path, &document.source(cx)) {
                        document.set_text(text, window, cx);
                    }
                });
                continue;
            }
            closed.push(path.clone());
            if let Err(error) = change_on_disk(&stores, path, |text| Ok(new(path, text))) {
                failures.push(format!("{}: {error}", self.short_path(path)));
            }
        }
        for (path, cells) in notebooks {
            let new = |text: &str| notebook::change(path, text, &cells, &new);
            if let Err(error) = change_on_disk(&stores, path, new) {
                failures.push(format!("{}: {error}", self.short_path(path)));
            }
        }
        self.code
            .update(cx, |code, cx| code.changed_on_disk(closed, cx));
        failures
    }
}

/// Gives a closed file new text, with the one before in its history.
fn change_on_disk(
    stores: &Stores,
    path: &Path,
    new: impl Fn(&str) -> Result<Option<String>, String>,
) -> std::io::Result<()> {
    let bytes = std::fs::read(path)?;
    let Some(read) = text::decode(&bytes) else {
        return Ok(());
    };
    let Some(text) = new(&read.source).map_err(std::io::Error::other)? else {
        return Ok(());
    };
    stores.history.keep(path, &bytes)?;
    let after = text::encode(&text, &read.format);
    save::write(path, &after)?;
    stores.history.record(path, &after)
}
