//! Finds everywhere a function is declared and called, to give it other parameters.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use clover_language::lsp_types::{
    Range, ReferenceContext, ReferenceParams, TextDocumentIdentifier, TextEdit, WorkspaceEdit,
    request,
};
use clover_language::refactor::signature::{self, Kind, Parameter, Signature, Site};
use clover_language::refactor::{ReadTree, ReadTreeParams};
use clover_language::{clangd, convert, format};
use clover_words::t;
use clover_workspace::text;
use gpui_kit::*;

use super::{Asked, Code, Sheet, Sheets};
use crate::document::language_name;

/// A function and all places that name it.
pub struct Function {
    pub name: String,
    pub before: Signature,
    files: Vec<File>,
    /// Turns places in the programs of notebooks into places in their cells.
    sheets: Sheets,
}

struct File {
    path: PathBuf,
    /// For a notebook, of which `text` is the whole program and `path` its name.
    sheet: Option<Sheet>,
    text: String,
    sites: Vec<Site>,
    is_cpp: bool,
}

/// What a change of the parameters comes to.
pub struct Changed {
    pub new: Vec<Parameter>,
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
            let mut changes = Vec::new();
            for sites in file.parts() {
                let after = signature::change(text, &sites, &self.before, new, file.is_cpp)?;
                losses += signature::losses(text, &sites, &self.before, new);
                if after != *text {
                    changes.push(format::difference(text, &after));
                }
            }
            if let Some(uri) = clangd::uri(path).filter(|_| !changes.is_empty()) {
                edits.push((uri, changes));
            }
        }
        let edit = WorkspaceEdit::new(edits.into_iter().collect());
        let edit = self.sheets.edit(edit, None);
        Ok(Changed {
            new: new.to_vec(),
            edit: edit.ok_or(t("More than the text of the cells would change."))?,
            losses,
        })
    }

    /// Every place that was found, also those that stay as they are.
    pub fn seen(&self) -> Option<WorkspaceEdit> {
        let files = self.files.iter().filter_map(|file| {
            let lines = convert::Lines::new(&file.text);
            let names = file.sites.iter().map(|site| {
                let place = |at| lines.position(at);
                let range = Range::new(place(site.name.start), place(site.name.end));
                TextEdit::new(range, self.name.clone())
            });
            Some((clangd::uri(&file.path)?, names.collect()))
        });
        self.sheets.edit(WorkspaceEdit::new(files.collect()), None)
    }

    /// Whether the open files are still the ones that this was read from.
    pub fn is_current(&self, open: &HashMap<PathBuf, String>) -> bool {
        let mut files = self.files.iter();
        files.all(|file| match &file.sheet {
            // A notebook that was closed or has fewer cells can't change like this.
            Some(sheet) => sheet
                .texts()
                .all(|(cell, text)| open.get(&cell).is_some_and(|now| *now == text)),
            None => open.get(&file.path).is_none_or(|text| *text == file.text),
        })
    }
}

impl File {
    /// The places that one change of the text can reach: all, or those of one cell.
    fn parts(&self) -> Vec<Vec<Site>> {
        let Some(sheet) = &self.sheet else {
            return vec![self.sites.clone()];
        };
        let lines = convert::Lines::new(&self.text);
        let mut parts: BTreeMap<_, Vec<Site>> = BTreeMap::new();
        for site in &self.sites {
            let line = lines.position(site.name.start).line;
            let cell = sheet.reading.cell(line).map(|(cell, _)| cell);
            parts.entry(cell).or_default().push(site.clone());
        }
        parts.into_values().collect()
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
                let path = clangd::path(&place.uri).ok_or(t("A file has a strange name."))?;
                let sheet = asked.sheets.at(&place.uri);
                if !is_ours(sheet.map_or(&path, |sheet| &sheet.notebook)) {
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
                let sheet = asked.sheets.at(&uri).cloned();
                let program = sheet.as_ref().map(|sheet| sheet.reading.text.clone());
                let (text, for_now) = this
                    .update(cx, |code, _| {
                        if program.is_some() {
                            return (program, false);
                        }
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
                        let place = Place::new(&path, sheet.as_ref(), range);
                        match site(place, &text, &name, range, tree) {
                            Ok(site) => known.push(site),
                            Err(why) => sites = Err(why),
                        }
                    }
                }
                if for_now {
                    let _ = this.update(cx, |code, _| code.let_go(&path));
                }
                files.push(File {
                    is_cpp: match &sheet {
                        Some(sheet) => sheet.is_cpp,
                        None => language_name(&path, &text) == "cpp",
                    },
                    path,
                    sheet,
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
                sheets: asked.sheets,
            })
        })
    }
}

/// Where something is, in the words of a message.
struct Place {
    place: String,
    line: u32,
}

impl Place {
    fn new(path: &Path, sheet: Option<&Sheet>, range: Range) -> Self {
        let name = |path: &Path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let line = range.start.line;
        let cell = sheet.and_then(|sheet| Some((sheet, sheet.reading.cell(line)?)));
        match cell {
            Some((sheet, (cell, line))) => Self {
                place: t!(
                    "{name}, cell {cell}",
                    name = name(&sheet.notebook),
                    cell = cell + 1
                ),
                line: line + 1,
            },
            None => Self {
                place: name(sheet.map_or(path, |sheet| &sheet.notebook)),
                line: line + 1,
            },
        }
    }
}

fn site(
    Place { place, line }: Place,
    text: &str,
    name: &str,
    range: Range,
    tree: Option<clover_language::refactor::Node>,
) -> Result<Site, String> {
    let lines = convert::Lines::new(text);
    let bytes = lines.offset(range.start)..lines.offset(range.end);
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

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::sync::Arc;

    use clover_cells::file::{Kind as CellKind, Mode};
    use clover_cells::plan::Step;
    use clover_cells::reading::Reading;

    use super::*;

    #[test]
    fn each_cell_of_a_notebook_changes_for_itself() {
        let folder = std::env::temp_dir().join("été notes");
        let cells = [
            (CellKind::Declarations, "int area(int w, int h);"),
            (CellKind::Markdown, "area(1, 2)"),
            (CellKind::Code, "int a = area(area(1, 2), 3);\nint b = a;"),
            (CellKind::Code, "int c = area(4, 5);"),
        ];
        let steps = cells.iter().zip(0..).map(|((kind, source), cell)| Step {
            cell,
            kind: *kind,
            source: (*source).to_owned(),
        });
        let steps: Vec<_> = steps.collect();
        let sheet = Sheet {
            notebook: folder.join("a.ccnb"),
            is_cpp: false,
            reading: Arc::new(Reading::new(&steps, &[], Mode::Free, false)),
        };
        let (path, text) = (folder.join("notebook.c"), sheet.reading.text.clone());
        let places: Vec<_> = text.match_indices("area").collect();
        let sites = places
            .iter()
            .enumerate()
            .map(|(number, (start, name))| Site {
                name: *start..start + name.len(),
                kind: match number {
                    0 => Kind::Declaration,
                    _ => Kind::Call,
                },
                uses: Vec::new(),
            });
        let files = vec![File {
            path: path.clone(),
            sheet: Some(sheet.clone()),
            sites: sites.collect(),
            is_cpp: false,
            text,
        }];
        let function = Function {
            name: "area".into(),
            before: before(&files).unwrap(),
            sheets: Sheets::new([(path, sheet.clone())]),
            files,
        };
        let parameter = |text: &str, from| Parameter {
            text: text.into(),
            from: Some(from),
            value: String::new(),
        };
        let new = [parameter("int h", 1), parameter("int w", 0)];
        let changes = convert::changes(function.change(&new).unwrap().edit).unwrap();
        let mut open: HashMap<_, _> = sheet.texts().collect();
        assert!(function.is_current(&open));
        for (cell, edits) in changes {
            let text = open.get_mut(&cell).unwrap();
            for edit in edits {
                let lines = convert::Lines::new(text);
                let range = lines.offset(edit.range.start)..lines.offset(edit.range.end);
                text.replace_range(range, &edit.new_text);
            }
        }
        let now = |number| open[&sheet.notebook.join(format!("cell-{number}.c"))].as_str();
        assert_eq!(now(1), "int area(int h, int w);");
        assert_eq!(now(3), "int a = area(3, area(2, 1));\nint b = a;");
        assert_eq!(now(4), "int c = area(5, 4);");
        assert!(!function.is_current(&open));
    }
}
