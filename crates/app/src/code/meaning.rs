//! Colors names by what they are: macros, fields, parameters, types. The colors of the
//! editor itself come from the look of the code, which can't tell a macro from a function.

use std::path::Path;

use clover_language::lsp_types::{
    self, SemanticTokensParams, SemanticTokensResult, TextDocumentIdentifier, request,
};
use clover_language::meaning::Meaning;
use clover_settings::themes::Color;
use gpui_kit::*;

use super::Code;
use super::drawn::Drawn;
use crate::look::{Look, c, look};
use crate::preferences::settings;

/// With more, every letter that someone types would have to move too many colors.
const LARGEST: usize = 2 * 1024 * 1024;

/// What clangd said last about the names in a file, and how they are drawn.
#[derive(Default)]
pub struct Meanings {
    names: Vec<(lsp_types::Range, Meaning)>,
    /// The version of the text that this is about.
    version: i32,
    drawn: Drawn,
    asking: Option<Task<()>>,
}

fn color(meaning: Meaning, look: &Look) -> Color {
    match meaning {
        Meaning::Macro => look.meta,
        // Between the color of plain code and another one, so that they stay calm.
        Meaning::Field => look.code.mix(look.func, 0.45),
        Meaning::Parameter => look.code.mix(look.number, 0.45),
        Meaning::Type => look.type_,
        Meaning::Constant => look.number,
        Meaning::Function => look.func,
    }
}

impl Code {
    /// Runs when clangd has read a file again.
    pub(super) fn ask_meanings(&mut self, path: &Path, cx: &mut Context<Self>) {
        let is_wanted = settings(cx).editor.color_by_meaning;
        let Some((server, open)) = self.server.clone().zip(self.open.get_mut(path)) else {
            return;
        };
        if !is_wanted || open.sent.len() > LARGEST {
            return;
        }
        let version = open.version;
        let answer = server.request::<request::SemanticTokensFullRequest>(SemanticTokensParams {
            text_document: TextDocumentIdentifier::new(open.uri.clone()),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
        let path = path.to_owned();
        open.meanings.asking = Some(cx.spawn(async move |this, cx| {
            let Ok(Some(SemanticTokensResult::Tokens(tokens))) = answer.get().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let names = this.legend.names(&tokens);
                if let Some(open) = this.open.get_mut(&path) {
                    (open.meanings.names, open.meanings.version) = (names, version);
                    this.color_names(&path, cx);
                }
            });
        }));
    }

    /// The theme or the settings changed.
    pub fn show_again(&mut self, cx: &mut Context<Self>) {
        if !settings(cx).editor.mark_uses {
            self.forget_uses(cx);
        }
        let paths: Vec<_> = self.open.keys().cloned().collect();
        for path in paths {
            if self.open[&path].meanings.is_new(self.open[&path].version) {
                self.ask_meanings(&path, cx);
            }
            self.color_names(&path, cx);
            self.fade(&path, cx);
            self.show_argument_names_again(&path, cx);
        }
    }

    pub(super) fn color_names(&mut self, path: &Path, cx: &mut Context<Self>) {
        let is_wanted = settings(cx).editor.color_by_meaning;
        let Some(open) = self.open.get_mut(path) else {
            return;
        };
        // Until the next answer comes, the colors move with the text.
        if is_wanted && open.meanings.is_new(open.version) {
            return;
        }
        let look = look(cx);
        let names = open.meanings.names.iter().filter(|_| is_wanted);
        let places: Vec<_> = names
            .map(|(range, meaning)| {
                let style = HighlightStyle {
                    color: Some(c(color(*meaning, look))),
                    ..Default::default()
                };
                (*range, style)
            })
            .collect();
        let mut drawn = std::mem::take(&mut open.meanings.drawn);
        open.draw(&places, &mut drawn, cx);
        open.meanings.drawn = drawn;
    }
}

impl Meanings {
    /// Whether this version of the text wasn't answered yet.
    fn is_new(&self, version: i32) -> bool {
        self.version != version
    }
}
