//! Which files the window that prints with a design offers.

use std::path::{Path, PathBuf};

use clover_cells::file::is_notebook;
use clover_toolchain::language;
use clover_words::t;
use gpui_kit::*;

use super::Workbench;
use super::testing::is_of_others;
use crate::ask::tell;
use crate::places;
use crate::print_form::{self, Around, Choice};

fn is_code(path: &Path) -> bool {
    language::of_source(path).is_some() || language::is_header(path) || is_notebook(path)
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Workbench {
    pub(super) fn print_with_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let documents = self.documents();
        let documents = documents.iter().map(|document| document.read(cx));
        let texts = documents.filter(|document| document.has_text());
        let texts: Vec<_> = texts
            .map(|document| (document.path.clone(), document.source(cx)))
            .collect();
        let mut tabs: Vec<_> = texts.iter().map(|(path, _)| path.clone()).collect();
        // A file can be open on both sides.
        let mut seen = std::collections::HashSet::new();
        tabs.retain(|path| seen.insert(path.clone()));

        let active = self.active_document().map(|it| it.read(cx).path.clone());
        let active = active.filter(|path| tabs.contains(path));
        let root = self.folder.clone();
        let project = root.as_deref().map(name_of).unwrap_or_default();
        let own: Vec<PathBuf> = root
            .iter()
            .flat_map(|root| self.files.iter().filter(|path| !is_of_others(path, root)))
            .cloned()
            .collect();
        let code: Vec<_> = own.iter().filter(|path| is_code(path)).cloned().collect();

        let folder = active.as_deref().and_then(Path::parent).or(root.as_deref());
        let folder = folder.map_or_else(places::home, Path::to_path_buf);
        let mut choices: Vec<Choice> = Vec::new();
        let mut offer = |label, title: String, files: Vec<PathBuf>| {
            let is_new = choices.iter().all(|choice| choice.files != files);
            if !files.is_empty() && is_new {
                choices.push(Choice {
                    label,
                    title,
                    files,
                });
            }
        };
        if let Some(path) = active {
            offer(t("This file"), name_of(&path), vec![path]);
        }
        let of_tabs = match project.as_str() {
            "" => t("Open files").to_owned(),
            project => project.to_owned(),
        };
        offer(t("Open tabs"), of_tabs, tabs);
        offer(t("Code of the project"), project.clone(), code);
        offer(t("All files"), project, own);
        if choices.is_empty() {
            return tell(t("Open a file or a folder first."), window, cx);
        }
        let around = Around {
            choices,
            open: texts.into_iter().collect(),
            root,
            folder,
        };
        print_form::open(around, window, cx);
    }
}
