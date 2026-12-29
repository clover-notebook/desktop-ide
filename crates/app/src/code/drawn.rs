//! Draws what clangd says about a whole text on the editor of its file, or on those of
//! the cells of a notebook, which only exist near the screen.

use std::collections::HashMap;
use std::ops::Range;

use clover_cells::reading::Reading;
use clover_language::lsp_types;
use gpui_kit::component::input::{
    EditorState, Rope, RopeExt, TextDecoration, TextDecorationCollection,
};
use gpui_kit::*;

use super::Open;

/// What one kind of answer looks like, for each editor.
#[derive(Default)]
pub struct Drawn(HashMap<EntityId, TextDecorationCollection>);

/// An editor of a file, or of the cell with this place in its notebook.
type Shown = (Entity<EditorState>, Option<usize>);

impl Open {
    fn editors(&self, cx: &App) -> Vec<Shown> {
        let Some(document) = self.document.upgrade() else {
            return Vec::new();
        };
        let document = document.read(cx);
        match document.notebook() {
            Some(view) => {
                let editors = view.read(cx).code_editors();
                editors
                    .map(|(cell, editor)| (editor.clone(), Some(cell)))
                    .collect()
            }
            None => document
                .editor()
                .map(|editor| (editor.clone(), None))
                .into_iter()
                .collect(),
        }
    }

    /// Has the editors ask again for what stands between their letters.
    pub(super) fn refresh(&self, cx: &mut App) {
        for (editor, _) in self.editors(cx) {
            editor.update(cx, |editor, cx| editor.refresh(cx));
        }
    }

    /// Gives these places of the text that clangd read their styles. An editor whose text
    /// is another one by now stays as it is until the next answer, because the marks in it
    /// move with the text.
    pub(super) fn draw(
        &self,
        places: &[(lsp_types::Range, HighlightStyle)],
        drawn: &mut Drawn,
        cx: &mut App,
    ) {
        let editors = self.editors(cx);
        drawn
            .0
            .retain(|id, _| editors.iter().any(|(editor, _)| editor.entity_id() == *id));
        for (editor, cell) in editors {
            let text = editor.read(cx).text();
            let marks: Vec<_> = match (cell, &self.sheet) {
                (Some(cell), Some(sheet)) => {
                    if !places.is_empty() && !is_as_read(&sheet.reading, cell, text) {
                        continue;
                    }
                    let here = places.iter().filter_map(|(range, style)| {
                        let (first, start) = sheet.reading.cell(range.start.line)?;
                        let (last, end) = sheet.reading.cell(range.end.line)?;
                        let mut range = *range;
                        (range.start.line, range.end.line) = (start, end);
                        let is_here = first == cell && last == cell;
                        is_here.then(|| TextDecoration::new(bytes(text, range), *style))
                    });
                    here.collect()
                }
                _ => {
                    if !places.is_empty() && *text != self.sent {
                        continue;
                    }
                    let all = places.iter();
                    all.map(|(range, style)| TextDecoration::new(bytes(text, *range), *style))
                        .collect()
                }
            };
            match drawn.0.get(&editor.entity_id()) {
                Some(drawn) => {
                    drawn.set(marks, cx);
                }
                None if marks.is_empty() => {}
                None => {
                    let new = editor.update(cx, |editor: &mut EditorState, cx| {
                        editor.create_decorations_collection(marks, cx)
                    });
                    drawn.0.insert(editor.entity_id(), new);
                }
            }
        }
    }
}

fn bytes(text: &Rope, range: lsp_types::Range) -> Range<usize> {
    text.position_to_offset(&range.start)..text.position_to_offset(&range.end)
}

/// Whether a cell still has the text that clangd read.
pub fn is_as_read(reading: &Reading, cell: usize, text: &Rope) -> bool {
    let Some(lines) = reading.lines(cell) else {
        return false;
    };
    let lines: Vec<_> = lines.collect();
    lines.len() == text.lines_len()
        && (lines.iter().enumerate()).all(|(row, line)| text.slice_line(row) == **line)
}
