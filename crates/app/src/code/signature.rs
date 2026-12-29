//! Finds everywhere a function is declared and called, to give it other parameters.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clover_language::lsp_types::{
    ReferenceContext, ReferenceParams, TextDocumentIdentifier, TextEdit, WorkspaceEdit, request,
};
use clover_language::refactor::signature::{self, Kind, Parameter, Signature, Site};
use clover_language::refactor::{ReadTree, ReadTreeParams};
use clover_language::{clangd, convert, format};
use clover_words::t;
use clover_workspace::text;
use gpui_kit::*;

use super::{Asked, Code};
use crate::document::language_name;

/// A function and all places that name it.
pub struct Function {
    pub name: String,
    pub before: Signature,
    files: Vec<File>,
}

struct File {
    path: PathBuf,
    text: String,
    sites: Vec<Site>,
    is_cpp: bool,
}

/// What a change of the parameters comes to.
pub struct Changed {
    pub edit: WorkspaceEdit,
    /// Calls whose value for a parameter that is gone also did something.
    pub losses: usize,
}

impl Function {
    pub fn is_called(&self) -> bool {
        let mut sites = self.files.iter().flat_map(|file| &file.sites);
        sites.any(|site| site.kind == Kind::Call)
    }

    pub fn change(&self, new: &[Parameter]) -> Result<Changed, String> {
        let mut edits = Vec::new();
        let mut losses = 0;
        for file in &self.files {
            let File { path, text, .. } = file;
            let after = signature::change(text, &file.sites, &self.before, new, file.is_cpp)?;
            losses += signature::losses(text, &file.sites, &self.before, new);
            if after != *text
                && let Some(uri) = clangd::uri(path)
            {
                edits.push((uri, vec![format::difference(text, &after)]));
            }
        }
        let edit = WorkspaceEdit::new(edits.into_iter().collect());
        Ok(Changed { edit, losses })
    }

    /// Every place that was found, also those that stay as they are.
    pub fn seen(&self) -> WorkspaceEdit {
        let files = self.files.iter().filter_map(|file| {
            let lines = convert::Lines::new(&file.text);
            let names = file.sites.iter().map(|site| {
                let place = |at| lines.position(at);
                let range = clover_language::lsp_types::Range::new(
                    place(site.name.start),
                    place(site.name.end),
                );
                TextEdit::new(range, self.name.clone())
            });
            Some((clangd::uri(&file.path)?, names.collect()))
        });
        WorkspaceEdit::new(files.collect())
    }

    /// Whether the open files are still the ones that this was read from.
    pub fn is_current(&self, open: &std::collections::HashMap<PathBuf, String>) -> bool {
        let mut files = self.files.iter();
        files.all(|file| open.get(&file.path).is_none_or(|text| *text == file.text))
    }
}

fn read(path: &Path) -> Option<String> {
    Some(text::decode(&std::fs::read(path).ok()?)?.source)
}

impl Code {
    /// Reads the function at a place. Only files that `is_ours` says yes to may change.
    pub fn function(
        &mut self,
        asked: Asked,
        name: String,
        is_ours: impl Fn(&Path) -> bool + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<Function, String>> {
        let answer = asked
            .server
            .request::<request::References>(ReferenceParams {
                text_document_position: asked.place(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
                context: ReferenceContext {
                    include_declaration: true,
                },
            });
        cx.spawn(async move |this, cx| {
            let found = answer.get().await.map_err(|error| error.to_string())?;
            let mut places: BTreeMap<PathBuf, Vec<_>> = BTreeMap::new();
            for place in found.unwrap_or_default() {
                if !asked.sheets.is_file(&place.uri) {
                    return Err(t!(
                        "“{name}” is used in a notebook, where this doesn't work yet.",
                        name
                    ));
                }
                let path = clangd::path(&place.uri).ok_or(t("A file has a strange name."))?;
                if !is_ours(&path) {
                    return Err(t!(
                        "“{name}” belongs to {path}, which isn't part of this project.",
                        name,
                        path = path.display()
                    ));
                }
                places.entry(path).or_default().push(place.range);
            }
            let mut files = Vec::new();
            for (path, mut ranges) in places {
                ranges.sort_by_key(|range| range.start);
                ranges.dedup();
                let uri = clangd::uri(&path).ok_or(t("A file has a strange name."))?;
                let (text, for_now) = this
                    .update(cx, |code, _| {
                        let open = code.open.get(&path).map(|open| open.sent.to_string());
                        (open.or_else(|| read(&path)), code.show_for_now(&uri))
                    })
                    .map_err(|_| t("The window was closed."))?;
                let text =
                    text.ok_or_else(|| t!("{path} can't be read.", path = path.display()))?;
                // All at once, because clangd answers them from the same reading.
                let trees = ranges.into_iter().map(|range| {
                    let tree = asked.server.request::<ReadTree>(ReadTreeParams {
                        text_document: TextDocumentIdentifier::new(uri.clone()),
                        range,
                    });
                    (range, tree)
                });
                let trees: Vec<_> = trees.collect();
                let mut sites = Ok(Vec::new());
                for (range, tree) in trees {
                    let tree = tree.get().await.ok().flatten();
                    if let Ok(known) = &mut sites {
                        match site(&path, &text, &name, range, tree) {
                            Ok(site) => known.push(site),
                            Err(why) => sites = Err(why),
                        }
                    }
                }
                if for_now {
                    let _ = this.update(cx, |code, _| code.let_go(&path));
                }
                files.push(File {
                    is_cpp: language_name(&path, &text) == "cpp",
                    path,
                    sites: sites?,
                    text,
                });
            }
            let before = before(&files).ok_or_else(|| {
                t!(
                    "“{name}” isn't a function that this project declares.",
                    name
                )
            })?;
            Ok(Function {
                name,
                before,
                files,
            })
        })
    }
}

fn site(
    path: &Path,
    text: &str,
    name: &str,
    range: clover_language::lsp_types::Range,
    tree: Option<clover_language::refactor::Node>,
) -> Result<Site, String> {
    let lines = convert::Lines::new(text);
    let bytes = lines.offset(range.start)..lines.offset(range.end);
    let place = path.file_name().unwrap_or_default().display();
    let line = range.start.line + 1;
    if text.get(bytes.clone()) != Some(name) {
        return Err(t!(
            "A macro uses “{name}” in {place}, line {line}, so its parameters can't change.",
            name,
            place,
            line
        ));
    }
    let tree = tree.ok_or_else(|| {
        t!(
            "It isn't clear how {place} uses “{name}” in line {line}, so nothing was changed.",
            place,
            name,
            line
        )
    })?;
    signature::site(text, bytes, &tree)
        .map_err(|why| t!("{why} ({place}, line {line}).", why, place, line))
}

/// The definition has the names that the function uses, and any declaration the values
/// that calls can leave out.
fn before(files: &[File]) -> Option<Signature> {
    let declared = |kind: Kind| {
        files.iter().flat_map(move |file| {
            let sites = file.sites.iter().filter(move |site| site.kind == kind);
            sites.filter_map(|site| signature::read(&file.text, site.name.end))
        })
    };
    let all = declared(Kind::Definition).chain(declared(Kind::Declaration));
    let mut all: Vec<_> = all.collect();
    if all.is_empty() {
        return None;
    }
    let mut first = all.remove(0);
    for other in all {
        let defaults = first.defaults.iter_mut().zip(other.defaults);
        for (own, other) in defaults.filter(|(own, _)| own.is_none()) {
            *own = other;
        }
    }
    Some(first)
}
