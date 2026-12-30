//! Removing the headers that a file doesn't need.

use clover_toolchain::language;
use clover_words::t;
use gpui_kit::*;

use super::Workbench;
use super::code::explain;
use crate::ask::{failed, tell};

impl Workbench {
    pub(super) fn tidy_includes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        if document.read(cx).is_locked() {
            return;
        }
        let path = document.read(cx).path.clone();
        if language::of_source(&path).is_none() {
            // Whoever includes a header may rely on what it brings.
            return tell(t("This works in source files, not in headers."), window, cx);
        }
        let asked = self.code.update(cx, |code, cx| code.at(&path, 0, cx));
        let Some(asked) = asked else {
            let status = self.code.read(cx).status.clone();
            return tell(explain(&status), window, cx);
        };
        let before = document.read(cx).source(cx);
        let found = self
            .code
            .update(cx, |code, cx| code.tidy_includes(asked, &document, cx));
        cx.spawn_in(window, async move |_, cx| {
            let found = found.await;
            let _ = document.update_in(cx, |document, window, cx| {
                let found = match found {
                    Ok(found) => found,
                    Err(why) => return failed(why, window, cx),
                };
                if document.source(cx) != before {
                    let words = t("The file changed in the meantime. Try it again.");
                    return tell(words, window, cx);
                }
                let names = found.removed.join(", ");
                let words = match (found.removed.is_empty(), found.is_sorted) {
                    (true, false) => t("Every header here is needed.").to_owned(),
                    (true, true) => t("Every header here is needed. They are in order now.").into(),
                    (false, _) => t!("Removed, because nothing here needs them: {names}", names),
                };
                document.set_text(found.text, window, cx);
                tell(words, window, cx);
            });
        })
        .detach();
    }
}
