//! Asks clangd how a type lies in the memory.

use clover_language::clangd;
use clover_language::layout::{self, Layout, Which};
use clover_language::lsp_types::{TextDocumentIdentifier, TextDocumentPositionParams, Uri};
use clover_words::t;
use gpui_kit::*;

use super::Code;

/// A name can stand for one that stands for another, but not for long.
const MOST_NAMES: usize = 8;

type Answer = Result<Layout, String>;

/// Which type someone wants to see.
pub enum Wanted {
    /// The one of the name at this place.
    At(TextDocumentPositionParams),
    /// One that was shown before.
    Known(Uri, String),
}

impl Code {
    pub fn layout(&mut self, wanted: Wanted, cx: &mut Context<Self>) -> Task<Answer> {
        let Some(server) = self.server.clone() else {
            return Task::ready(Err(t("clangd isn't running.").to_owned()));
        };
        self.send_all(cx);
        cx.spawn(async move |this, cx| {
            // clangd only explains files that it was shown, such as no closed header.
            let mut shown: Vec<Uri> = Vec::new();
            let mut show = |uri: &Uri, cx: &mut AsyncApp| {
                let is_new = this.update(cx, |code, _| code.show_for_now(uri));
                if is_new.unwrap_or(false) {
                    shown.push(uri.clone());
                }
            };
            let answer = async {
                let which = match wanted {
                    Wanted::Known(uri, name) => {
                        show(&uri, cx);
                        Which::Known(uri, name)
                    }
                    Wanted::At(mut at) => {
                        let mut found = None;
                        for _ in 0..MOST_NAMES {
                            let next = layout::find(&server, at.clone()).await;
                            let Some(next) = next.map_err(|error| error.to_string())? else {
                                break;
                            };
                            show(&next.uri, cx);
                            let is_last = found.as_ref() == Some(&next);
                            at = TextDocumentPositionParams::new(
                                TextDocumentIdentifier::new(next.uri.clone()),
                                next.range.start,
                            );
                            found = Some(next);
                            if is_last {
                                break;
                            }
                        }
                        Which::In(found.ok_or(t("Put the cursor on the name of a structure, class or union, or of a variable that has one as its type."))?)
                    }
                };
                layout::read(&server, which).await
            }
            .await;
            let _ = this.update(cx, |code, _| {
                for path in shown.iter().filter_map(clangd::path) {
                    code.let_go(&path);
                }
            });
            answer
        })
    }
}
