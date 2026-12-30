//! Inputs that a program is tried with, and what it has to print for them.

use std::fs;
use std::path::{Path, PathBuf};

use clover_tests::{Test, find, inputs};
use clover_toolchain::language;
use clover_words::t;
use clover_workspace::{files, save};
use gpui_kit::*;

use super::Workbench;
use crate::ask::{failed, tell};
use crate::document::Stores;
use crate::input_form::{self, NewInput};

fn has_main(path: &Path) -> bool {
    fs::read(path).is_ok_and(|text| find::has_main(&String::from_utf8_lossy(&text)))
}

impl Workbench {
    /// For the program in front, or for the one that Run starts.
    pub(super) fn new_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_document().and_then(|document| {
            let document = document.read(cx);
            let is_source = !document.untitled && language::of_source(&document.path).is_some();
            is_source.then(|| document.path.clone())
        });
        let source = active.filter(|path| has_main(path)).or_else(|| {
            let target = self.chosen_program(cx).ok().flatten()?;
            let main = match &target.built_as {
                Some(name) => self.main_of(name, cx)?,
                None => target.main,
            };
            has_main(&main).then_some(main)
        });
        match source {
            Some(source) => self.ask_for_input(&source, window, cx),
            None => tell(
                t(
                    "Open the saved source file with main first. Its inputs go in a folder beside it.",
                ),
                window,
                cx,
            ),
        }
    }

    pub(super) fn ask_for_input(
        &mut self,
        source: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let folder = inputs::folder_of(source);
        let program = self.short_path(source);
        let done = move |new: NewInput, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.make_input(new, window, cx));
        };
        input_form::open(folder, program, done, window, cx);
    }

    fn make_input(&mut self, new: NewInput, window: &mut Window, cx: &mut Context<Self>) {
        for (path, text) in new.files() {
            if let Err(error) = files::create_file(&path, &text) {
                let name = self.short_path(&path);
                let words = t!("{name} can't be made: {error}", name, error);
                return failed(words, window, cx);
            }
        }
        self.files_changed(window, cx);
        self.try_input(new.folder, new.name, window, cx);
    }

    /// Writes what the program printed as what it has to print.
    pub(super) fn accept_output(
        &mut self,
        folder: &Path,
        test: &Test,
        printed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path: PathBuf = inputs::output_of(folder, &test.name);
        if let Ok(before) = fs::read(&path)
            && let Err(error) = cx.global::<Stores>().history.keep(&path, &before)
        {
            let name = self.short_path(&path);
            let words = t!("{name} can't be saved: {error}", name, error);
            return failed(words, window, cx);
        }
        if let Err(error) = save::write(&path, printed.as_bytes()) {
            let name = self.short_path(&path);
            let words = t!("{name} can't be saved: {error}", name, error);
            return failed(words, window, cx);
        }
        self.files_changed(window, cx);
        self.try_input(folder.to_owned(), test.name.clone(), window, cx);
    }
}
