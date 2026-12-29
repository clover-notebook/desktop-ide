//! Makes code paler that an `#if` leaves out, as clangd says after each change.

use std::path::Path;

use clover_language::clangd;
use clover_language::lsp_types::Range as Lines;
use clover_language::server;
use gpui_kit::*;

use super::Code;
use super::drawn::Drawn;
use crate::preferences::settings;

/// How much of its color such code loses.
const FADE: f32 = 0.5;

/// What clangd said last about a file, and how it is drawn.
#[derive(Default)]
pub struct LeftOut {
    lines: Vec<Lines>,
    drawn: Drawn,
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

    pub(super) fn fade(&mut self, path: &Path, cx: &mut Context<Self>) {
        let is_wanted = settings(cx).editor.fade_left_out;
        let Some(open) = self.open.get_mut(path) else {
            return;
        };
        let style = HighlightStyle {
            fade_out: Some(FADE),
            ..Default::default()
        };
        let lines = open.left_out.lines.iter().filter(|_| is_wanted);
        let places: Vec<_> = lines
            .map(|lines| {
                let mut lines = *lines;
                // To the end of its last line.
                (lines.start.character, lines.end.character) = (0, u32::MAX);
                (lines, style)
            })
            .collect();
        let mut drawn = std::mem::take(&mut open.left_out.drawn);
        open.draw(&places, &mut drawn, cx);
        open.left_out.drawn = drawn;
    }
}
