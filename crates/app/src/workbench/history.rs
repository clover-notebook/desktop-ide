//! Earlier versions of files: the panel, comparing, and going back.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use clover_words::t;
use clover_workspace::files::new_path;
use clover_workspace::history::{Gone, History, Version};
use clover_workspace::text;
use gpui_kit::{prelude::*, *};

use super::{Side, Tab, Workbench};
use crate::ask::{failed, tell};
use crate::comparison::{Before, Comparison, ComparisonEvent};
use crate::document::Stores;
use crate::history_panel::{HistoryEvent, HistoryPanel, Subject, clock, day};
use crate::palette::Mode;

impl Workbench {
    /// Keeps the panel about the file in front. Runs after every change here.
    pub(super) fn follow_history(&mut self, cx: &mut Context<Self>) {
        if self.side != Some(Side::History) {
            return;
        }
        let subject = match self.active_tab() {
            Some(Tab::Document(document)) => {
                let document = document.read(cx);
                Subject {
                    file: (!document.untitled && document.editor().is_some())
                        .then(|| document.path.clone()),
                    dirty: document.dirty,
                    compared: None,
                }
            }
            Some(Tab::Comparison(comparison)) => {
                let comparison = comparison.read(cx);
                let version = comparison.before.version();
                let document = self.document_at(&comparison.file, cx);
                Subject {
                    file: Some(comparison.file.clone()),
                    dirty: document.is_some_and(|document| document.read(cx).dirty),
                    compared: version.map(|version| version.when),
                }
            }
            Some(
                Tab::Settings(_)
                | Tab::Folders(_)
                | Tab::Garden(_)
                | Tab::Commits(_)
                | Tab::Libraries(_)
                | Tab::Library(_)
                | Tab::Topics(_)
                | Tab::Assembly(_)
                | Tab::CodeMap(_)
                | Tab::Blocks(_)
                | Tab::Drawing(_)
                | Tab::Merge(_)
                | Tab::Topic(_),
            )
            | None => Subject::default(),
        };
        self.history.update(cx, |panel, cx| panel.show(subject, cx));
    }

    pub(super) fn comparisons(&self) -> Vec<Entity<Comparison>> {
        let tabs = self.panes.iter().flat_map(|pane| &pane.tabs);
        tabs.filter_map(|tab| match tab {
            Tab::Comparison(comparison) => Some(comparison.clone()),
            _ => None,
        })
        .collect()
    }

    /// A file was opened, closed or got another name.
    pub(super) fn follow_in_comparisons(&self, file: &Path, cx: &mut Context<Self>) {
        for comparison in self.comparisons() {
            if comparison.read(cx).files().contains(&file) {
                let documents = self.documents();
                comparison.update(cx, |comparison, cx| comparison.follow(&documents, cx));
            }
        }
    }

    pub(super) fn on_history(
        &mut self,
        _: &Entity<HistoryPanel>,
        event: &HistoryEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            HistoryEvent::Compare(file, version) => {
                self.compare(file, Before::Version(version.clone()), window, cx);
            }
            HistoryEvent::GoBack(file, version) => self.go_back_to(file, version, window, cx),
            HistoryEvent::Copy(file, version) => self.copy_version(file, version, window, cx),
            HistoryEvent::ShowFile(file) => {
                self.open_file(file, window, cx);
            }
        }
    }

    fn on_comparison(
        &mut self,
        _: &Entity<Comparison>,
        event: &ComparisonEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComparisonEvent::GoBack(file, version) => self.go_back_to(file, version, window, cx),
            ComparisonEvent::Copy(file, version) => self.copy_version(file, version, window, cx),
            ComparisonEvent::ShowFile(file) => {
                self.open_file(file, window, cx);
            }
            ComparisonEvent::UndoAll(file) => self.undo_file(file, window, cx),
            ComparisonEvent::TakeOther(file) => {
                if let Some(document) = self.document_at(file, cx) {
                    self.take_other_version(document, window, cx);
                }
            }
            ComparisonEvent::KeepMine(file) => {
                if let Some(document) = self.document_at(file, cx) {
                    self.keep_my_version(document, window, cx);
                }
            }
            ComparisonEvent::Swap(file, other) => {
                let Some(Tab::Comparison(comparison)) = self.active_tab() else {
                    return;
                };
                let documents = self.documents();
                comparison.clone().update(cx, |comparison, cx| {
                    comparison.show(other.clone(), Before::Other(file.clone()));
                    comparison.follow(&documents, cx);
                    cx.notify();
                });
            }
        }
    }

    /// Someone chose between both texts of a file, so its text is what they need now.
    pub(super) fn close_choice(
        &mut self,
        file: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_it = |tab: &Tab| match tab {
            Tab::Comparison(comparison) => {
                let comparison = comparison.read(cx);
                comparison.file == file && matches!(comparison.before, Before::Saved)
            }
            _ => false,
        };
        let mut panes = self.panes.iter().enumerate();
        let place = panes.find_map(|(pane, tabs)| Some((pane, tabs.tabs.iter().position(is_it)?)));
        if let Some((pane, tab)) = place {
            self.remove_tab(pane, tab, window, cx);
            self.open_file(file, window, cx);
        }
    }

    fn copy_version(
        &mut self,
        file: &Path,
        version: &Version,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(source) = read(version, window, cx) {
            let extension = file.extension().unwrap_or_default().to_string_lossy();
            self.new_untitled(&extension, &source, window, cx);
        }
    }

    /// Looking through the versions of a file, or through all changes since the
    /// last commit, doesn't leave a tab for each.
    pub(super) fn compare(
        &mut self,
        file: &Path,
        before: Before,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let documents = self.documents();
        for (pane, tabs) in self.panes.iter().enumerate() {
            for (tab, content) in tabs.tabs.iter().enumerate() {
                let Tab::Comparison(comparison) = content else {
                    continue;
                };
                let other = comparison.read(cx);
                let fits = match (&other.before, &before) {
                    (Before::Committed { .. }, Before::Committed { .. })
                    | (Before::Commit { .. }, Before::Commit { .. }) => true,
                    (Before::Version(_), Before::Version(_))
                    | (Before::Clipboard { .. }, Before::Clipboard { .. })
                    | (Before::Saved, Before::Saved)
                    | (Before::Printed(_), Before::Printed(_)) => other.file == file,
                    (Before::Other(one), Before::Other(new)) => other.file == file && one == new,
                    _ => false,
                };
                if fits {
                    comparison.update(cx, |comparison, cx| {
                        comparison.show(file.to_owned(), before);
                        comparison.follow(&documents, cx);
                        cx.notify();
                    });
                    return self.activate(pane, tab, window, cx);
                }
            }
        }
        let comparison = cx.new(|_| Comparison::new(file.to_owned(), before));
        comparison.update(cx, |comparison, cx| comparison.follow(&documents, cx));
        cx.subscribe_in(&comparison, window, Self::on_comparison)
            .detach();
        self.add_tab(Tab::Comparison(comparison), window, cx);
    }

    /// Puts an earlier text into the editor, where it can be undone. What was
    /// there before becomes a version too.
    fn go_back_to(
        &mut self,
        file: &Path,
        version: &Version,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = read(version, window, cx) else {
            return;
        };
        let Some(document) = self.open_file(file, window, cx) else {
            return;
        };
        let before = document.read(cx).bytes(cx);
        if document.read(cx).editor().is_none() {
            return;
        }
        if let Err(error) = cx.global::<Stores>().history.keep(file, &before) {
            let message = t!(
                "Nothing was changed, because your text now can't be kept in the history: {error}",
                error
            );
            return failed(message, window, cx);
        }
        document.update(cx, |document, cx| document.set_text(source, window, cx));
        self.history.update(cx, |panel, cx| panel.refresh(cx));
        let (day, time) = (day(version.when), clock(version.when));
        tell(
            t!(
                "Version from {day}, {time}. Undo brings your newer text back.",
                day,
                time
            ),
            window,
            cx,
        );
    }

    pub(super) fn choose_deleted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let history = cx.global::<Stores>().history.clone();
        let project = folder.clone();
        let gone = cx
            .background_executor()
            .spawn(async move { history.gone(&project) });
        cx.spawn_in(window, async move |this, cx| {
            let gone = gone.await;
            let _ = this.update_in(cx, |this, window, cx| match gone.is_empty() {
                false => this.open_palette(Mode::Gone(gone, folder), window, cx),
                true => tell(
                    t("No deleted files are known here. The history has those that you saved or deleted in Clover Notebook."),
                    window,
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(super) fn bring_back(&mut self, gone: &Gone, window: &mut Window, cx: &mut Context<Self>) {
        let name = gone.file.file_name().unwrap_or_default().to_string_lossy();
        if let Err(error) = History::bring_back(gone) {
            let message = t!("“{name}” can't be brought back: {error}", name, error);
            return failed(message, window, cx);
        }
        self.explorer
            .update(cx, |explorer, cx| explorer.refresh(cx));
        self.open_file(&gone.file, window, cx);
        let (day, time) = (day(gone.version.when), clock(gone.version.when));
        let message = t!(
            "“{name}” is back. Version from {day}, {time}.",
            name,
            day,
            time
        );
        tell(message, window, cx);
    }

    /// Files keep their versions when they or their folder get another name, also
    /// when they aren't open.
    pub(super) fn move_history(&self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let history = cx.global::<Stores>().history.clone();
        let mut files: HashSet<PathBuf> = self.files.iter().cloned().collect();
        files.extend(
            self.documents()
                .iter()
                .map(|open| open.read(cx).path.clone()),
        );
        files.insert(from.to_owned());
        for file in files {
            if let Some(new) = new_path(&file, from, to)
                && let Err(error) = history.renamed(&file, &new)
            {
                eprintln!("The history of {} stays behind: {error}", file.display());
            }
        }
        for comparison in self.comparisons() {
            comparison.update(cx, |comparison, cx| {
                comparison.moved(|file| new_path(file, from, to), cx);
            });
        }
    }
}

fn read(version: &Version, window: &mut Window, cx: &mut App) -> Option<String> {
    let read = version.read().map_err(|error| error.to_string());
    let text = read.and_then(|bytes| text::decode(&bytes).ok_or(t("it is not text").into()));
    match text {
        Ok(text) => Some(text.source),
        Err(error) => {
            failed(t!("This version can't be read: {error}", error), window, cx);
            None
        }
    }
}
