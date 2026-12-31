//! Undo and Redo for the cells themselves: new, removed, moved and changed into another
//! kind. The text of a cell has its own steps in its editor.

use gpui_kit::component::input::{Redo, Undo};
use gpui_kit::*;

use super::{Cell, Kind, NotebookView};

/// Cells that were removed stay in memory with their output, so there is an end.
const MOST: usize = 200;

/// What takes a change of the cells back.
pub enum Change {
    PutBack {
        at: usize,
        cell: Box<Cell>,
        /// The empty cell that came in place of the last one.
        stand_in: Option<u64>,
    },
    TakeAway(u64),
    Move {
        id: u64,
        to: usize,
    },
    Convert(u64, Kind),
    /// Someone wrote in a cell, so its editor comes first.
    Typed,
}

#[derive(Default)]
pub struct Steps {
    back: Vec<Change>,
    forth: Vec<Change>,
}

impl Steps {
    /// Notes how a new change is taken back.
    pub fn note(&mut self, change: Change) {
        self.forth.clear();
        self.back.push(change);
        if self.back.len() > MOST {
            self.back.remove(0);
        }
    }

    pub fn typed(&mut self) {
        for side in [&mut self.back, &mut self.forth] {
            if side
                .last()
                .is_some_and(|last| !matches!(last, Change::Typed))
            {
                side.push(Change::Typed);
            }
        }
    }

    /// The cell that was removed last, for the button that brings it back.
    fn take_removed(&mut self) -> Option<Change> {
        let at = self.back.iter().rposition(is_removal)?;
        Some(self.back.remove(at))
    }

    pub fn has_removed(&self) -> bool {
        self.back.iter().any(is_removal)
    }

    fn side(&mut self, is_back: bool) -> &mut Vec<Change> {
        match is_back {
            true => &mut self.back,
            false => &mut self.forth,
        }
    }
}

fn is_removal(change: &Change) -> bool {
    matches!(change, Change::PutBack { .. })
}

impl NotebookView {
    /// Undo, wherever the keyboard is in the notebook.
    pub(super) fn on_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        self.on_step(true, window, cx);
    }

    pub(super) fn on_redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        self.on_step(false, window, cx);
    }

    fn on_step(&mut self, is_back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut cells = self.cells.iter();
        let is_here = self.focus.is_focused(window)
            || cells.any(|cell| cell.focus.contains_focused(window, cx));
        if !is_here {
            // The field for words to find, or for the program, has its own steps.
            return;
        }
        if self.step(is_back, cx) {
            return cx.stop_propagation();
        }
        // The editor is asked first. If it has nothing left, the cells go on.
        let before = self.text_of_active(cx);
        let id = self.active;
        cx.defer_in(window, move |this, _, cx| {
            if this.active == id && this.text_of_active(cx) == before {
                let side = this.steps.side(is_back);
                if matches!(side.last(), Some(Change::Typed)) {
                    side.pop();
                    this.step(is_back, cx);
                }
            }
        });
    }

    fn text_of_active(&self, cx: &App) -> Option<String> {
        self.index_of(self.active)
            .map(|at| self.cells[at].source(cx))
    }

    /// Takes back the last change of the cells, or makes it again. Says whether that was
    /// the last thing that happened.
    fn step(&mut self, is_back: bool, cx: &mut Context<Self>) -> bool {
        if self.only_looks {
            return false;
        }
        loop {
            let side = self.steps.side(is_back);
            if matches!(side.last(), None | Some(Change::Typed)) {
                return false;
            }
            let Some(change) = side.pop() else {
                return false;
            };
            // A cell can be gone since, when another program changed the file.
            if let Some(inverse) = self.apply(change, cx) {
                self.steps.side(!is_back).push(inverse);
                return true;
            }
        }
    }

    /// Brings the cell back that was removed last.
    pub fn restore(&mut self, cx: &mut Context<Self>) {
        if !self.only_looks
            && let Some(change) = self.steps.take_removed()
            && let Some(inverse) = self.apply(change, cx)
        {
            self.steps.note(inverse);
        }
    }

    /// Changes the cells and answers with what takes that back.
    pub(super) fn apply(&mut self, change: Change, cx: &mut Context<Self>) -> Option<Change> {
        let (place, inverse) = match change {
            Change::PutBack { at, cell, stand_in } => {
                let stand_in = stand_in.and_then(|id| self.index_of(id));
                if let Some(at) = stand_in.filter(|at| self.cells[*at].source(cx).is_empty()) {
                    self.cells.remove(at);
                }
                let at = at.min(self.cells.len());
                let (id, runs) = (cell.id, cell.kind.runs());
                self.cells.insert(at, *cell);
                if runs {
                    self.outdate_order(at + 1);
                }
                (at, Change::TakeAway(id))
            }
            Change::TakeAway(id) => {
                let at = self.index_of(id)?;
                let cell = self.cells.remove(at);
                if cell.kind.runs() {
                    self.outdate_order(at);
                }
                let stand_in = self.cells.is_empty().then(|| self.push_empty(cx));
                let cell = Box::new(cell);
                let place = at.min(self.cells.len() - 1);
                (place, Change::PutBack { at, cell, stand_in })
            }
            Change::Move { id, to } => {
                let from = self.index_of(id)?;
                let to = to.min(self.cells.len() - 1);
                let cell = self.cells.remove(from);
                self.cells.insert(to, cell);
                self.outdate_order(from.min(to));
                (to, Change::Move { id, to: from })
            }
            Change::Convert(id, kind) => {
                let at = self.index_of(id)?;
                let source = self.cells[at].source(cx);
                let cell = &mut self.cells[at];
                let old = std::mem::replace(&mut cell.kind, kind);
                cell.text = source;
                cell.editor = None;
                cell.set_output(None);
                cell.problems.clear();
                cell.is_folded = false;
                cell.is_closed = false;
                cell.is_edited = kind == Kind::Markdown;
                self.outdate_order(at + 1);
                (at, Change::Convert(id, old))
            }
            Change::Typed => return None,
        };
        self.go_to(place, cx);
        self.changed(cx);
        Some(inverse)
    }
}
