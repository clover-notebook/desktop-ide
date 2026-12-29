//! Finds out everything about code that someone wants to move to another file.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use clover_language::lsp_types::Uri;
use clover_language::refactor::moving::{self, File, Files, Moving};
use clover_language::{clangd, outline};
use clover_project::includes::Graph;
use clover_toolchain::language::is_header;
use clover_words::t;
use clover_workspace::text;
use gpui_kit::*;

use super::{Asked, Code};
use crate::code::cells::Sheets;
use crate::document::language_name;

/// The project as it is in the editors and on the disk.
struct Texts {
    open: HashMap<PathBuf, String>,
    folder: Option<PathBuf>,
    sheets: Sheets,
}

impl Files for Texts {
    fn path(&self, uri: &Uri) -> Result<PathBuf, String> {
        if !self.sheets.is_file(uri) {
            return Err(
                t("This is used in a notebook, where moving code doesn't work yet.").into(),
            );
        }
        clangd::path(uri).ok_or_else(|| t("A file has a strange name.").into())
    }

    fn text(&self, path: &Path) -> Option<String> {
        self.open.get(path).cloned().or_else(|| read(path))
    }

    fn is_ours(&self, path: &Path) -> bool {
        match &self.folder {
            Some(folder) => path.starts_with(folder),
            None => self.open.contains_key(path),
        }
    }
}

/// Code that can move, with the texts of the files that use it.
pub struct Found {
    pub moving: Moving,
    pub texts: HashMap<PathBuf, String>,
}

fn read(path: &Path) -> Option<String> {
    Some(text::decode(&std::fs::read(path).ok()?)?.source)
}

pub fn file(path: &Path, text: String) -> File {
    File {
        is_header: is_header(path),
        is_cpp: language_name(path, &text) == "cpp",
        path: path.to_owned(),
        text,
    }
}

impl Code {
    /// Reads what a selection of an open file reaches. `open` has the texts in the editors.
    pub fn moving(
        &mut self,
        asked: Asked,
        (path, selection): (PathBuf, Range<usize>),
        open: HashMap<PathBuf, String>,
        folder: Option<PathBuf>,
        (graph, include_folders): (Task<Graph>, Vec<PathBuf>),
        cx: &mut Context<Self>,
    ) -> Task<Result<Found, String>> {
        let names = self.names_in(&path, cx);
        let signs = self.outer_signs.clone();
        cx.spawn(async move |_, _| {
            let names = names.ok_or(t("clangd isn't ready yet."))?.await?;
            let mut names: Vec<_> = names.into_iter().map(|(_, name)| name).collect();
            let from = file(&path, open.get(&path).cloned().unwrap_or_default());
            outline::add_macros(&mut names, &from.text);
            let mut moving = Moving {
                pieces: moving::pieces(&from.text, &names),
                from,
                graph: graph.await,
                include_folders,
                ..Moving::default()
            };
            moving.choose(&selection);
            if moving.chosen.is_empty() {
                return Err(t(
                    "Put the cursor in a function, type or macro first, or select several.",
                )
                .into());
            }
            let files = Texts {
                sheets: asked.sheets.clone(),
                open,
                folder,
            };
            moving
                .read(&asked.server, &signs, &asked.uri, &files)
                .await?;
            let mut texts = HashMap::new();
            for used in moving.uses.values().flatten() {
                if !texts.contains_key(&used.path)
                    && let Some(text) = files.text(&used.path)
                {
                    texts.insert(used.path.clone(), text);
                }
            }
            Ok(Found { moving, texts })
        })
    }
}
