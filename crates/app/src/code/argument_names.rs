//! Shows inside of calls which parameter gets a value, such as `width:` before a 3.

use std::path::Path;

use anyhow::anyhow;
use clover_language::lsp_types::{
    InlayHint, InlayHintKind, InlayHintLabel, InlayHintParams, Position, Range,
    TextDocumentIdentifier, request,
};
use clover_settings::settings::ArgumentNames;
use clover_values::hidden::Text;
use gpui_kit::component::input::{InlayHintProvider, Rope, RopeExt};
use gpui_kit::*;

use super::drawn::is_as_read;
use super::{Code, Helper};
use crate::hidden_letters;
use crate::preferences::settings;

/// With more, moving all names for every letter takes too long.
const LARGEST: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub struct Names {
    hints: Vec<InlayHint>,
    /// The version of the text that these are for.
    version: i32,
    asking: Option<Task<()>>,
}

impl Code {
    /// Runs when clangd has read a file again.
    pub(super) fn ask_argument_names(&mut self, path: &Path, cx: &mut Context<Self>) {
        let is_wanted = settings(cx).editor.argument_names != ArgumentNames::Never;
        let Some((server, open)) = self.server.clone().zip(self.open.get_mut(path)) else {
            return;
        };
        if !is_wanted || open.sent.len() > LARGEST {
            return;
        }
        let version = open.version;
        let end = Position::new(open.sent.lines_len() as u32, 0);
        let answer = server.request::<request::InlayHintRequest>(InlayHintParams {
            work_done_progress_params: Default::default(),
            text_document: TextDocumentIdentifier::new(open.uri.clone()),
            range: Range::new(Position::default(), end),
        });
        let path = path.to_owned();
        open.argument_names.asking = Some(cx.spawn(async move |this, cx| {
            let Ok(hints) = answer.get().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = this.open.get_mut(&path) {
                    open.argument_names.hints = hints.unwrap_or_default();
                    open.argument_names.version = version;
                    open.refresh(cx);
                }
            });
        }));
    }

    /// The setting changed.
    pub(super) fn show_argument_names_again(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(open) = self.open.get(path) else {
            return;
        };
        if open.argument_names.version == open.version {
            open.refresh(cx);
        } else {
            self.ask_argument_names(path, cx);
        }
    }
}

/// Everyone knows what the first value of `printf` is, and `s:` before that of `puts`
/// explains nothing.
fn tells_more(label: &InlayHintLabel) -> bool {
    let name = match label {
        InlayHintLabel::String(name) => name.clone(),
        InlayHintLabel::LabelParts(parts) => parts.iter().map(|it| it.value.as_str()).collect(),
    };
    let name = name.trim().trim_matches([':', '&']);
    name.chars().count() > 1 && !matches!(name, "format" | "fmt")
}

/// Whether a value says nothing about what it is for.
fn is_plain(text: &Rope, place: Position) -> bool {
    let line = text.slice_line(place.line as usize);
    let value: String = line.chars().skip(place.character as usize).collect();
    let is_letter = |char: char| char.is_alphanumeric() || char == '_';
    let word = value.split(|char| !is_letter(char)).next();
    if word.is_some_and(|word| matches!(word, "true" | "false" | "NULL" | "nullptr")) {
        return true;
    }
    let number = value.trim_start_matches(['-', '+', '.']);
    number.starts_with(|char: char| char.is_ascii_digit()) || value.starts_with(['"', '\'', '{'])
}

impl InlayHintProvider for Helper {
    fn inlay_hints(
        &self,
        text: &Rope,
        _: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<InlayHint>>> {
        let wanted = settings(cx).editor.argument_names;
        let names = match wanted {
            ArgumentNames::Never => Some(Vec::new()),
            _ => self.known(text, wanted, cx),
        };
        let Some(hidden) = hidden_letters::labels_of(text, Text::C, cx) else {
            // Without an answer, the names that are there move with the text.
            return Task::ready(names.ok_or_else(|| anyhow!("clangd is still reading")));
        };
        cx.background_executor().spawn(async move {
            let mut all = hidden.await;
            all.extend(names.into_iter().flatten());
            Ok(all)
        })
    }
}

impl Helper {
    fn known(&self, text: &Rope, wanted: ArgumentNames, cx: &App) -> Option<Vec<InlayHint>> {
        let (code, document) = self.code.upgrade().zip(self.document.upgrade())?;
        let document = document.read(cx);
        let open = code.read(cx).open.get(&document.path)?;
        let names = &open.argument_names;
        if names.version != open.version || open.version == 0 {
            return None;
        }
        let cell = match (self.cell, document.notebook()) {
            (Some(id), Some(view)) => Some(view.read(cx).index_of(id)?),
            _ => None,
        };
        let is_known = match (cell, &open.sheet) {
            (Some(cell), Some(sheet)) => is_as_read(&sheet.reading, cell, text),
            _ => *text == open.sent,
        };
        if !is_known {
            return None;
        }
        let here = names.hints.iter().filter_map(|hint| {
            let mut hint = hint.clone();
            if let (Some(asked), Some(sheet)) = (cell, &open.sheet) {
                let (cell, line) = sheet.reading.cell(hint.position.line)?;
                hint.position.line = line;
                if cell != asked {
                    return None;
                }
            }
            let is_name = hint.kind == Some(InlayHintKind::PARAMETER);
            let is_wanted = match wanted {
                ArgumentNames::Never => false,
                ArgumentNames::PlainValues => {
                    is_name && tells_more(&hint.label) && is_plain(text, hint.position)
                }
                ArgumentNames::Always => is_name,
            };
            is_wanted.then_some(hint)
        });
        Some(here.collect())
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn some_names_explain_nothing() {
        let tells_more = |label: &str| tells_more(&InlayHintLabel::String(label.into()));
        assert!(tells_more("width:") && tells_more("&to:"));
        assert!(!tells_more("s:") && !tells_more("format:"));
    }

    #[test]
    fn plain_values_need_a_name() {
        let is_plain = |value: &str| is_plain(&Rope::from(value), Position::default());
        for value in [
            "3)", "-1, x", ".5f", "\"a\"", "'é'", "true)", "NULL, 2", "{1}",
        ] {
            assert!(is_plain(value), "{value}");
        }
        for value in ["width", "trueish", "&boat", "-width", "f(3)", "", "(int)3"] {
            assert!(!is_plain(value), "{value}");
        }
    }
}
