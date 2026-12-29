//! Compares the open file with another text.

use std::path::{Path, PathBuf};

use clover_settings::commands::Command;
use clover_words::t;
use gpui_kit::*;

use super::Workbench;
use crate::ask::{no_file_window, tell};
use crate::comparison::Before;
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

    /// Other programs changed these files.
    pub(super) fn look_again_at(&self, paths: &[PathBuf], cx: &mut Context<Self>) {
        for comparison in self.comparisons() {
            let files = comparison.read(cx).files();
            if paths.iter().any(|path| files.contains(&path.as_path())) {
                comparison.update(cx, |comparison, cx| comparison.look_again(cx));
            }
        }
    }
}
