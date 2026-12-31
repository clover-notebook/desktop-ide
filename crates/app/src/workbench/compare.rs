//! Compares the open file with another text.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use clover_settings::commands::Command;
use clover_words::t;
use clover_workspace::history::History;
use clover_workspace::{files, save};
use gpui_kit::*;

use super::{Tab, Workbench};
use crate::ask::{failed, no_file_window, tell};
use crate::comparison::Before;
use crate::document::Stores;
use crate::folders_page::{FoldersEvent, FoldersPage};
use crate::palette::Mode;

impl Workbench {
    pub(super) fn run_compare_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        let Some(document) = document.filter(|document| document.read(cx).has_text()) else {
            return tell(t("Open a file with text first."), window, cx);
        };
        let read = document.read(cx);
        let path = read.path.clone();
        match command {
            Command::CompareFile => self.choose_other(path, window, cx),
            Command::CompareClipboard => {
                let copied = cx.read_from_clipboard().and_then(|item| item.text());
                let Some(text) = copied.filter(|text| !text.is_empty()) else {
                    return tell(t("Copy a text first."), window, cx);
                };
                let chosen = read.editor_in_use(cx).and_then(|editor| {
                    let editor = editor.read(cx);
                    let all = editor.text().to_string();
                    let chosen = all.get(editor.selected_range())?.to_owned();
                    // Nobody copies the file of a notebook, but the text of a cell.
                    let is_cell = read.notebook().is_some();
                    let whole = is_cell.then_some(all);
                    Some(chosen).filter(|chosen| !chosen.is_empty()).or(whole)
                });
                // Other programs may write line ends in their own way.
                let text = text.replace("\r\n", "\n");
                let before = Before::Clipboard { text, part: chosen };
                self.compare(&path, before, window, cx);
            }
            _ if read.untitled => tell(t("This file was never saved."), window, cx),
            _ => self.compare(&path, Before::Saved, window, cx),
        }
    }

    /// Asks which file to compare this one with.
    pub(super) fn choose_other(
        &mut self,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_palette(Mode::Compare(file), window, cx);
    }

    pub(super) fn compare_files(
        &mut self,
        one: &Path,
        other: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compare(other, Before::Other(one.to_owned()), window, cx);
    }

    pub(super) fn compare_elsewhere(
        &mut self,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(other) = paths.first() {
                        this.compare_files(&file, other, window, cx);
                    }
                }
                Ok(Err(error)) => no_file_window(&error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    pub(super) fn choose_other_folder(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(other) = paths.first() {
                        this.compare_folders(&folder, other, window, cx);
                    }
                }
                Ok(Err(error)) => no_file_window(&error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    pub(super) fn compare_folders(
        &mut self,
        one: &Path,
        other: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if one == other {
            return tell(t("That is the same folder."), window, cx);
        }
        let mut places = self.panes.iter().enumerate().flat_map(|(pane, tabs)| {
            let tabs = tabs.tabs.iter().enumerate();
            tabs.map(move |(tab, content)| (pane, tab, content))
        });
        let open = places.find_map(|(pane, tab, content)| match content {
            Tab::Folders(page) if page.read(cx).is_about(one, other) => {
                Some((pane, tab, page.clone()))
            }
            _ => None,
        });
        if let Some((pane, tab, page)) = open {
            page.update(cx, |page, cx| page.look(Duration::ZERO, cx));
            return self.activate(pane, tab, window, cx);
        }
        let page = cx.new(|cx| FoldersPage::new(one.to_owned(), other.to_owned(), cx));
        cx.subscribe_in(&page, window, Self::on_folders).detach();
        self.add_tab(Tab::Folders(page), window, cx);
    }

    fn on_folders(
        &mut self,
        page: &Entity<FoldersPage>,
        event: &FoldersEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FoldersEvent::Compare(one, other) => self.compare_files(one, other, window, cx),
            FoldersEvent::Open(path) => {
                self.open_file(path, window, cx);
            }
            FoldersEvent::Copy { from, to } => {
                let is_unsaved = |path: &Path| {
                    let document = self.document_at(path, cx);
                    document.is_some_and(|document| document.read(cx).dirty)
                };
                let name = to.file_name().unwrap_or_default().to_string_lossy();
                if is_unsaved(from) || is_unsaved(to) {
                    return tell(t!("Save {name} first.", name), window, cx);
                }
                let history = cx.global::<Stores>().history.clone();
                match copy_over(from, to, &history) {
                    Ok(()) => {
                        self.files_changed(window, cx);
                        page.update(cx, |page, cx| page.look(Duration::ZERO, cx));
                    }
                    Err(error) => {
                        failed(
                            t!("{name} can't be copied: {error}", name, error),
                            window,
                            cx,
                        );
                    }
                }
            }
        }
    }

    /// Other programs changed these files.
    pub(super) fn look_again_at(&self, paths: &[PathBuf], cx: &mut Context<Self>) {
        for comparison in self.comparisons() {
            let files = comparison.read(cx).files();
            if paths.iter().any(|path| files.contains(&path.as_path())) {
                comparison.update(cx, |comparison, cx| comparison.look_again(cx));
            }
        }
        for tab in self.panes.iter().flat_map(|pane| &pane.tabs) {
            match tab {
                Tab::Folders(page) => page.update(cx, |page, cx| page.look_again_at(paths, cx)),
                Tab::Garden(page) => page.update(cx, |page, cx| page.look_again_at(paths, cx)),
                _ => {}
            }
        }
    }
}

/// What was there before stays in the history of the file.
fn copy_over(from: &Path, to: &Path, history: &History) -> io::Result<()> {
    if !to.exists() {
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder)?;
        }
        return files::copy(from, to);
    }
    let bytes = fs::read(from)?;
    history.keep(to, &fs::read(to)?)?;
    save::write(to, &bytes).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_copied_file_keeps_what_was_there() {
        let root = tempfile::tempdir().unwrap();
        let history = History::new(root.path().join("history"));
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("one")).unwrap();
        fs::write(path("one/a.c"), "new\r\n").unwrap();
        copy_over(&path("one/a.c"), &path("two/deep/a.c"), &history).unwrap();
        assert_eq!(fs::read(path("two/deep/a.c")).unwrap(), b"new\r\n");
        fs::write(path("two/deep/a.c"), "old").unwrap();
        copy_over(&path("one/a.c"), &path("two/deep/a.c"), &history).unwrap();
        assert_eq!(fs::read(path("two/deep/a.c")).unwrap(), b"new\r\n");
        let kept = history.versions(&path("two/deep/a.c"));
        assert_eq!(kept[0].read().unwrap(), b"old");
    }
}
