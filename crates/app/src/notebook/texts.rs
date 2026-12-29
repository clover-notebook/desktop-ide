//! The texts of notebooks for whoever reads many files. Each cell counts as a file
//! inside of its notebook, such as `notes.ccnb/cell-3.c`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use clover_cells::file::{Kind, Notebook, is_notebook};
use clover_words::t;

use super::{cell_name, cell_of};

pub fn text_name(index: usize, kind: Kind, is_cpp: bool) -> String {
    match kind {
        Kind::Markdown => format!("cell-{}.md", index + 1),
        _ => cell_name(index, is_cpp),
    }
}

fn read(path: &Path) -> Option<Notebook> {
    Notebook::read(&std::fs::read_to_string(path).ok()?).ok()
}

/// The files to search, with the cells of each notebook in its place. `open` has the
/// texts of everything that is open, and gets those of the other notebooks.
pub fn with_cells(files: &[PathBuf], open: &mut HashMap<PathBuf, String>) -> Vec<PathBuf> {
    let mut cells: HashMap<PathBuf, Vec<(usize, PathBuf)>> = HashMap::new();
    for path in open.keys() {
        if let Some((notebook, cell)) = cell_of(path) {
            let cells = cells.entry(notebook.to_owned()).or_default();
            cells.push((cell, path.clone()));
        }
    }
    let mut all = Vec::with_capacity(files.len());
    for path in files {
        if let Some(mut cells) = cells.remove(path) {
            cells.sort();
            all.extend(cells.into_iter().map(|(_, path)| path));
            continue;
        }
        let Some(notebook) = Some(path)
            .filter(|path| is_notebook(path))
            .and_then(|path| read(path))
        else {
            all.push(path.clone());
            continue;
        };
        let is_cpp = notebook.is_cpp(path);
        for (index, cell) in notebook.cells.into_iter().enumerate() {
            let name = path.join(text_name(index, cell.kind, is_cpp));
            open.insert(name.clone(), cell.source);
            all.push(name);
        }
    }
    all
}

/// The file on the disk that has this text.
pub fn file_of(path: &Path) -> &Path {
    cell_of(path).map_or(path, |(notebook, _)| notebook)
}

/// The name of a file, or such as "notes.ccnb, cell 3".
pub fn place_name(path: &Path) -> String {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    match cell_of(path) {
        Some((notebook, cell)) => t!(
            "{name}, cell {cell}",
            name = name(notebook),
            cell = cell + 1
        ),
        None => name(path),
    }
}

/// The text of a notebook that isn't open after changes of its cells, or `None` when
/// they stay the same. `new` gets the path and the text of each cell in `cells`.
pub fn change(
    path: &Path,
    text: &str,
    cells: &[PathBuf],
    new: impl Fn(&Path, &str) -> Option<String>,
) -> Result<Option<String>, String> {
    let mut notebook = Notebook::read(text)?;
    let mut is_changed = false;
    for name in cells {
        let cell = cell_of(name).filter(|(notebook, _)| *notebook == path);
        let cell = cell.and_then(|(_, index)| notebook.cells.get_mut(index));
        let Some(cell) = cell else {
            return Err(t("it has other cells now").into());
        };
        if let Some(text) = new(name, &cell.source).filter(|text| *text != cell.source) {
            cell.source = text;
            is_changed = true;
            // Its results are from the code before.
            if let Some(output) = cell.output.as_mut().filter(|_| cell.kind.runs()) {
                output.stale = true;
            }
        }
    }
    Ok(is_changed.then(|| notebook.write()))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    const TEXT: &str = r##"{"format": "clover-c-notebook", "version": 1, "cells": [
        {"kind": "markdown", "source": "# Two"},
        {"kind": "code", "source": "two();", "output": {"text": "2"}}
    ]}"##;

    #[test]
    fn cells_take_the_place_of_their_notebook() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        std::fs::write(at("closed.ccnb"), TEXT).unwrap();
        std::fs::write(at("broken.ccnb"), "{").unwrap();
        let files = ["a.c", "open.cppcnb", "closed.ccnb", "broken.ccnb"].map(at);
        let mut open: HashMap<_, _> = (1..=11)
            .map(|cell| (at(&format!("open.cppcnb/cell-{cell}.cpp")), String::new()))
            .collect();
        let all = with_cells(&files, &mut open);
        assert_eq!(all[0], at("a.c"));
        assert_eq!(all[2], at("open.cppcnb/cell-2.cpp"));
        assert_eq!(all[11], at("open.cppcnb/cell-11.cpp"));
        let closed = ["closed.ccnb/cell-1.md", "closed.ccnb/cell-2.c"].map(at);
        assert_eq!(all[12..14], closed);
        assert_eq!(open[&closed[1]], "two();");
        assert_eq!(all[14], at("broken.ccnb"));
        assert_eq!(file_of(&closed[0]), at("closed.ccnb"));
    }

    #[test]
    fn changes_a_notebook_that_is_closed() {
        let path = Path::new("a.ccnb");
        let cells = ["a.ccnb/cell-1.md", "a.ccnb/cell-2.c"].map(PathBuf::from);
        let new = |_: &Path, text: &str| Some(text.replace("two", "three"));
        let changed = change(path, TEXT, &cells, new).unwrap().unwrap();
        let changed = Notebook::read(&changed).unwrap();
        assert_eq!(changed.cells[0].source, "# Two");
        assert_eq!(changed.cells[1].source, "three();");
        assert!(changed.cells[1].output.as_ref().unwrap().stale);
        assert_eq!(change(path, TEXT, &cells[..1], new), Ok(None));
        let gone = [PathBuf::from("a.ccnb/cell-3.c")];
        assert!(change(path, TEXT, &gone, new).is_err());
    }
}
