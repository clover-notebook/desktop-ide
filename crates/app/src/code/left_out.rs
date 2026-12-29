//! Makes code paler that an `#if` leaves out, as clangd says after each change.

use clover_language::clangd;
use clover_language::lsp_types::Range as Lines;
use clover_language::server;
use gpui_kit::component::input::{EditorState, RopeExt, TextDecoration, TextDecorationCollection};
use gpui_kit::*;

use super::Code;
use crate::preferences::settings;

/// How much of its color such code loses.
const FADE: f32 = 0.5;

/// What clangd said last about a file, and how it is drawn.
#[derive(Default)]
pub struct LeftOut {
    lines: Vec<Lines>,
    drawn: Option<(EntityId, TextDecorationCollection)>,
}

impl Code {
    pub(super) fn on_left_out(&mut self, found: server::LeftOut, cx: &mut Context<Self>) {
        let Some(place) = clangd::path(&found.text_document.uri) else {
            return;
        };
        // It doesn't say which version it read. Another answer follows after each change.
        let known = self.open.iter_mut().find(|(_, open)| open.place == place);
        if let Some((path, open)) = known {
            open.left_out.lines = found.regions;
            let path = path.clone();
            self.fade(&path, cx);
        }
    }

    /// Someone wants to see it, or no longer.
    pub fn fade_all(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<_> = self.open.keys().cloned().collect();
        for path in paths {
            self.fade(&path, cx);
        }
    }

    fn fade(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let is_wanted = settings(cx).editor.fade_left_out;
        let Some(open) = self.open.get_mut(path) else {
            return;
        };
        let document = open.document.upgrade();
        let Some(editor) = document.and_then(|it| it.read(cx).editor().cloned()) else {
            return;
        };
        let text = editor.read(cx).text();
        if *text != open.sent {
            // The next answer is on its way.
            return;
        }
        let style = HighlightStyle {
            fade_out: Some(FADE),
            ..Default::default()
        };
        let count = text.lines_len();
        let is_there = |lines: &&Lines| is_wanted && (lines.end.line as usize) < count;
        let lines = open.left_out.lines.iter().filter(is_there);
        let faded = lines.map(|lines| {
            let at = |line: u32| text.line_start_offset(line as usize);
            let end = at(lines.end.line) + text.line_len(lines.end.line as usize);
            TextDecoration::new(at(lines.start.line)..end, style)
        });
        let faded: Vec<_> = faded.collect();
        let id = editor.entity_id();
        match &open.left_out.drawn {
            Some((last, drawn)) if *last == id => {
                drawn.set(faded, cx);
            }
            _ => {
                let drawn = editor.update(cx, |editor: &mut EditorState, cx| {
                    editor.create_decorations_collection(faded, cx)
                });
                open.left_out.drawn = Some((id, drawn));
            }
        }
    }
}
