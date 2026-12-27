//! Earlier versions of files: the panel, comparing, and going back.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use clover_workspace::history::Version;
use clover_workspace::text;
use gpui_kit::{prelude::*, *};

use super::{Side, Tab, Workbench};
use crate::ask::{failed, tell};
use crate::comparison::Comparison;
use crate::document::Stores;
use crate::history_panel::{HistoryEvent, Subject, clock, day};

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
                let document = self.document_at(&comparison.file, cx);
                Subject {
                    file: Some(comparison.file.clone()),
                    dirty: document.is_some_and(|document| document.read(cx).dirty),
                    compared: Some(comparison.version.when),
                }
            }
            Some(Tab::Settings(_)) | None => Subject::default(),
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
            if comparison.read(cx).file == file {
                let document = self.document_at(file, cx);
                comparison.update(cx, |comparison, cx| {
                    comparison.follow(document.as_ref(), cx);
                });
            }
        }
    }

    pub(super) fn on_history<T>(
        &mut self,
        _: &Entity<T>,
        event: &HistoryEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            HistoryEvent::Compare(file, version) => self.compare(file, version, window, cx),
            HistoryEvent::GoBack(file, version) => self.go_back_to(file, version, window, cx),
            HistoryEvent::Copy(file, version) => {
                if let Some(source) = read(version, window, cx) {
                    let extension = file.extension().unwrap_or_default().to_string_lossy();
                    self.new_untitled(&extension, &source, window, cx);
                }
            }
            HistoryEvent::ShowFile(file) => {
                self.open_file(file, window, cx);
            }
        }
    }

    /// Each file has one tab for this, so that looking through its versions
    /// doesn't leave a tab for each.
    fn compare(
        &mut self,
        file: &Path,
        version: &Version,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (pane, tabs) in self.panes.iter().enumerate() {
            for (tab, content) in tabs.tabs.iter().enumerate() {
                if let Tab::Comparison(comparison) = content
                    && comparison.read(cx).file == file
                {
                    comparison.update(cx, |comparison, cx| {
                        comparison.set_version(version.clone(), cx);
                    });
                    return self.activate(pane, tab, window, cx);
                }
            }
        }
        let comparison = cx.new(|_| Comparison::new(file.to_owned(), version.clone()));
        let document = self.document_at(file, cx);
        comparison.update(cx, |comparison, cx| {
            comparison.follow(document.as_ref(), cx);
        });
        cx.subscribe_in(&comparison, window, Self::on_history)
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
            let message = format!(
                "Nothing was changed, because your text now can't be kept in the history: {error}"
            );
            return failed(message, window, cx);
        }
        document.update(cx, |document, cx| document.set_text(source, window, cx));
        self.history.update(cx, |panel, cx| panel.refresh(cx));
        let (day, time) = (day(version.when), clock(version.when));
        tell(
            format!("Version from {day}, {time}. Undo brings your newer text back."),
            window,
            cx,
        );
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
            if let Some(new) = new_path(&comparison.read(cx).file, from, to) {
                comparison.update(cx, |comparison, cx| comparison.moved(new, cx));
            }
        }
    }
}

/// Where a file is after it or a folder around it moved.
pub(super) fn new_path(file: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = file.strip_prefix(from).ok()?;
    // Joining nothing would add a slash at the end.
    Some(if rest.as_os_str().is_empty() {
        to.to_owned()
    } else {
        to.join(rest)
    })
}

fn read(version: &Version, window: &mut Window, cx: &mut App) -> Option<String> {
    let read = version.read().map_err(|error| error.to_string());
    let text = read.and_then(|bytes| text::decode(&bytes).ok_or("it is not text".into()));
    match text {
        Ok(text) => Some(text.source),
        Err(error) => {
            failed(format!("This version can't be read: {error}"), window, cx);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn follows_moved_files() {
        let new = |file: &str, from: &str, to: &str| {
            new_path(Path::new(file), Path::new(from), Path::new(to))
        };
        assert_eq!(new("/a/b.c", "/a/b.c", "/a/c.c"), Some("/a/c.c".into()));
        assert_eq!(new("/a/b/c.c", "/a/b", "/d"), Some("/d/c.c".into()));
        assert_eq!(new("/a/bc.c", "/a/b", "/d"), None);
    }
}
