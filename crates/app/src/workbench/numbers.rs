//! Counts the lines of the open project and shows them.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use clover_project::numbers::{Kind, Lines, Numbers};
use clover_project::todos::Comments;
use clover_words::t;
use clover_workspace::text;
use gpui_kit::*;

use super::Workbench;
use super::testing::is_of_others;
use crate::ask::tell;
use crate::notebook::{cell_of, with_cells};
use crate::numbers_form;

/// More text than this isn't written by hand.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

impl Workbench {
    pub(super) fn show_numbers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (mut files, mut open) = self.files_and_texts(cx);
        let root = self.folder.clone();
        let inside = root.clone();
        let work = cx.background_executor().spawn(async move {
            files.retain(|path| match &inside {
                Some(root) => path.starts_with(root) && !is_of_others(path, root),
                None => true,
            });
            let mut all: BTreeMap<PathBuf, (Kind, Lines)> = BTreeMap::new();
            for path in with_cells(&files, &mut open) {
                let (file, kind) = match cell_of(&path) {
                    Some((notebook, _)) => (notebook.to_owned(), Some(Kind::Notebooks)),
                    None => (path.clone(), Kind::of(&path)),
                };
                let Some(kind) = kind else { continue };
                let source = match open.remove(&path) {
                    Some(source) => source,
                    None => match read(&path) {
                        Some(source) => source,
                        None => continue,
                    },
                };
                let lines = Lines::of(&source, Comments::of(&path));
                all.entry(file)
                    .or_insert((kind, Lines::default()))
                    .1
                    .add(lines);
            }
            let files = all.into_iter();
            Numbers::of(
                files
                    .map(|(path, (kind, lines))| (path, kind, lines))
                    .collect(),
            )
        });
        let this = cx.weak_entity();
        cx.spawn_in(window, async move |_, cx| {
            let numbers = work.await;
            let _ = cx.update(|window, cx| {
                if numbers.files.is_empty() {
                    let words = t("There is no code in this folder yet.");
                    return tell(words, window, cx);
                }
                let open = move |path: &std::path::Path, window: &mut Window, cx: &mut App| {
                    let _ = this.update(cx, |this, cx| {
                        this.open_file(path, window, cx);
                    });
                };
                numbers_form::open(numbers, root, open, window, cx);
            });
        })
        .detach();
    }
}

fn read(path: &std::path::Path) -> Option<String> {
    let about = fs::metadata(path).ok()?;
    let source = (about.len() <= MOST_BYTES).then(|| fs::read(path).ok())??;
    text::decode(&source).map(|text| text.source)
}
