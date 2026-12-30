//! A notebook that several people write in. Cells that others add, move or change come in
//! without touching the cursor, the outputs or the steps for Undo.

use std::collections::HashMap;
use std::ops::Range;

use clover_cells::file::{self, Kind, Mode};
use gpui_kit::*;

use super::{Cell, NotebookView};

/// Finds out what to change, from the text as it is then.
type Edits = Box<dyn FnOnce(&str) -> Vec<(Range<usize>, String)>>;

/// The text of a cell and the number that it has in this window.
pub struct CellText {
    pub id: u64,
    pub kind: Kind,
    pub source: String,
}

/// How others want a cell to be.
pub struct Wanted {
    /// Its number here, unless it is new.
    pub id: Option<u64>,
    pub kind: Kind,
    pub source: String,
    /// How its text here becomes the new one.
    pub edits: Edits,
}

impl NotebookView {
    pub fn cell_texts(&self, cx: &App) -> Vec<CellText> {
        let cells = self.cells.iter().map(|cell| CellText {
            id: cell.id,
            kind: cell.kind,
            source: cell.source(cx),
        });
        cells.collect()
    }

    /// Only the first notebooks in C++ say it inside.
    pub fn language_inside(&self) -> Option<String> {
        self.file.language().map(str::to_owned)
    }

    /// The editor of a cell, if it was seen.
    pub fn editor_of(&self, id: u64) -> Option<Entity<gpui_kit::component::input::EditorState>> {
        self.cells[self.index_of(id)?].editor.clone()
    }

    /// The cell that someone works in.
    pub fn chosen(&self) -> u64 {
        self.active
    }

    /// Keeps this person from changing it.
    pub fn look_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.only_looks = on;
        for cell in &mut self.cells {
            cell.is_edited &= !on;
        }
        self.arrange(cx);
        cx.notify();
    }

    /// Takes the cells as others have them. Answers with their numbers, in this order.
    pub fn take_from_others(
        &mut self,
        wanted: Vec<Wanted>,
        mode: Mode,
        language: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<u64> {
        let place = self.at();
        let old: Vec<u64> = self.cells.iter().map(|cell| cell.id).collect();
        let mut left: HashMap<u64, Cell> = std::mem::take(&mut self.cells)
            .into_iter()
            .map(|cell| (cell.id, cell))
            .collect();
        let mut first_other = None;
        let mut code_changed = Vec::new();
        for want in wanted {
            let at = self.cells.len();
            let known = want.id.and_then(|id| left.remove(&id));
            let mut cell = known.unwrap_or_else(|| {
                self.next += 1;
                let new = file::Cell::new(want.kind, want.source.clone());
                Cell::new(self.next, new, cx)
            });
            if old.get(at) != Some(&cell.id) {
                first_other.get_or_insert(at);
            }
            let source = cell.source(cx);
            let mut is_changed = source != want.source;
            if cell.kind != want.kind {
                is_changed = true;
                cell.kind = want.kind;
                cell.text = want.source;
                cell.editor = None;
                cell.set_output(None);
                cell.problems.clear();
                cell.is_edited = false;
            } else if is_changed {
                match &cell.editor {
                    Some(editor) => {
                        let edits = (want.edits)(&source);
                        editor.update(cx, |editor, cx| {
                            editor.apply_from_others(edits, window, cx);
                        });
                    }
                    None => cell.text = want.source,
                }
            }
            if is_changed && cell.kind.runs() {
                code_changed.push(at);
            }
            self.cells.push(cell);
        }
        if self.cells.is_empty() {
            self.push_empty(cx);
        }
        let ids: Vec<u64> = self.cells.iter().map(|cell| cell.id).collect();
        if old.len() != ids.len() {
            first_other.get_or_insert(old.len().min(ids.len()));
        }
        if self.index_of(self.active).is_none() {
            self.active = ids[place.min(ids.len() - 1)];
        }
        self.file.set_language(language);
        if self.file.execution_mode != mode && !self.is_busy() {
            self.file.execution_mode = mode;
            self.cells.iter_mut().for_each(Cell::mark_stale);
            self.forget_session(cx);
        }
        for index in code_changed {
            self.outdate(index);
        }
        if let Some(first) = first_other {
            self.outdate_order(first);
        }
        self.arrange(cx);
        self.changed(cx);
        ids
    }
}
