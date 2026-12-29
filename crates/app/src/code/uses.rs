//! Marks every use of the name at the cursor, those that change it a bit stronger.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use clover_language::lsp_types::{DocumentHighlightKind, DocumentHighlightParams, Range, request};
use gpui_kit::component::input::{EditorState, Rope, RopeExt};
use gpui_kit::*;

use super::drawn::Drawn;
use super::{Code, Helper};
use crate::look::{c, look};
use crate::preferences::settings;

/// While the cursor moves on, nobody looks at what it passes.
const PAUSE: Duration = Duration::from_millis(200);

impl Helper {
    /// Whether the cursor of its editor is the one that counts: a notebook has one in each
    /// cell.
    fn is_in_use(&self, cx: &App) -> bool {
        let Some(document) = self.document.upgrade() else {
            return false;
        };
        match (self.cell, document.read(cx).notebook()) {
            (Some(id), Some(view)) => {
                let view = view.read(cx);
                view.index_of(id) == view.code_cell()
            }
            _ => true,
        }
    }
}

#[derive(Default)]
pub struct Uses {
    /// The cursor and the text of each editor, as they were last.
    seen: HashMap<EntityId, (usize, Rope)>,
    /// The file that has marks now.
    path: Option<PathBuf>,
    places: Vec<(Range, HighlightStyle)>,
    drawn: Drawn,
    asking: Option<Task<()>>,
}

/// Whether the cursor or the text is another one.
fn is_other(last: &(usize, Rope), now: &(usize, Rope)) -> bool {
    last.0 != now.0 || last.1.len() != now.1.len() || last.1 != now.1
}

impl Code {
    pub(super) fn follow_uses(
        &mut self,
        helper: Rc<Helper>,
        editor: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) {
        let id = editor.entity_id();
        let now = {
            let editor = editor.read(cx);
            (editor.cursor(), editor.text().clone())
        };
        if self.uses.seen.insert(id, now).is_some() {
            return;
        }
        cx.observe_release(editor, move |this, _, _| {
            this.uses.seen.remove(&id);
        })
        .detach();
        cx.observe(editor, move |this, editor, cx| {
            let now = {
                let editor = editor.read(cx);
                (editor.cursor(), editor.text().clone())
            };
            let last = this.uses.seen.insert(editor.entity_id(), now.clone());
            if last.is_none_or(|last| is_other(&last, &now)) {
                this.look_for_uses(&helper, &editor, cx);
            }
        })
        .detach();
    }

    fn look_for_uses(
        &mut self,
        helper: &Rc<Helper>,
        editor: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) {
        if !helper.is_in_use(cx) {
            // Another cell changed, such as by a new name. The one in use may be asked
            // about already.
            return self.clear_uses(cx);
        }
        self.forget_uses(cx);
        if !settings(cx).editor.mark_uses || self.server.is_none() {
            return;
        }
        let (helper, editor) = (helper.clone(), editor.downgrade());
        self.uses.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let asked = cx.update(|cx| {
                let (text, cursor) = {
                    let editor = editor.upgrade()?;
                    let editor = editor.read(cx);
                    (editor.text().clone(), editor.cursor())
                };
                let is_name = |char: char| char.is_alphanumeric() || char == '_';
                let row = text.offset_to_position(cursor).line as usize;
                let (start, line) = (text.line_start_offset(row), text.slice_line(row));
                let line = line.to_string();
                let (before, after) = line.split_at_checked(cursor - start)?;
                let place = if after.starts_with(is_name) {
                    cursor
                } else {
                    // At the end of a name, clangd would prefer the `->` after it.
                    let last = before.chars().next_back().filter(|char| is_name(*char))?;
                    cursor - last.len_utf8()
                };
                let path = helper.document.upgrade()?.read(cx).path.clone();
                Some((path, helper.at(&text, place, cx)?))
            });
            let Some((path, asked)) = asked else {
                return;
            };
            let params = DocumentHighlightParams {
                text_document_position_params: asked.place(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            };
            let answer = asked
                .server
                .request::<request::DocumentHighlightRequest>(params);
            let Ok(Some(found)) = answer.get().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let strength = |kind| match kind {
                    Some(DocumentHighlightKind::WRITE) => 0.34,
                    _ => 0.18,
                };
                let color = c(look(cx).accent);
                let places = found.into_iter().map(|use_| {
                    let style = HighlightStyle {
                        background_color: Some(color.opacity(strength(use_.kind))),
                        ..Default::default()
                    };
                    (use_.range, style)
                });
                this.uses.places = places.collect();
                this.uses.path = Some(path);
                this.draw_uses(cx);
            });
        }));
    }

    pub(super) fn forget_uses(&mut self, cx: &mut Context<Self>) {
        self.uses.asking = None;
        self.clear_uses(cx);
    }

    fn clear_uses(&mut self, cx: &mut Context<Self>) {
        if !self.uses.places.is_empty() {
            self.uses.places.clear();
            self.draw_uses(cx);
        }
    }

    fn draw_uses(&mut self, cx: &mut Context<Self>) {
        let mut drawn = std::mem::take(&mut self.uses.drawn);
        let open = self.uses.path.as_ref().and_then(|path| self.open.get(path));
        if let Some(open) = open {
            open.draw(&self.uses.places, &mut drawn, cx);
        }
        self.uses.drawn = drawn;
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn notices_another_text_of_the_same_length() {
        let before = (4, Rope::from("area(w, h)"));
        assert!(!is_other(&before, &before.clone()));
        assert!(!is_other(&before, &(4, Rope::from("area(w, h)"))));
        assert!(is_other(&before, &(4, Rope::from("area(h, w)"))));
        assert!(is_other(&before, &(3, before.1.clone())));
    }
}
