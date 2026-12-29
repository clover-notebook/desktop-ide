//! What was copied before, to paste it again. It is only in the memory of the app, because
//! a copy can be a password.

use gpui_kit::component::input;

use super::*;
use crate::ask::tell;
use crate::palette::Mode;

/// Older ones are forgotten.
const KEPT: usize = 30;

/// A larger copy would fill the memory.
const LARGEST: usize = 1024 * 1024;

impl Workbench {
    /// An editor copies or cuts something now.
    pub(super) fn remember_copy(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |this, _, cx| {
            let words = cx.read_from_clipboard().and_then(|item| item.text());
            if let Some(words) = words {
                keep(&mut this.copies, words);
            }
        });
    }

    pub(super) fn paste_earlier(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The last one may come from another program.
        if let Some(words) = cx.read_from_clipboard().and_then(|item| item.text()) {
            keep(&mut self.copies, words);
        }
        if self.copies.is_empty() {
            return tell(t("Nothing was copied yet."), window, cx);
        }
        self.open_palette(Mode::Copies(self.copies.clone()), window, cx);
    }

    pub(super) fn paste(&mut self, words: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(words));
        self.pass_to_editor(Box::new(input::Paste), window, cx);
    }
}

fn keep(copies: &mut Vec<String>, words: String) {
    if words.trim().is_empty() || words.len() > LARGEST {
        return;
    }
    copies.retain(|other| *other != words);
    copies.insert(0, words);
    copies.truncate(KEPT);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn keeps_copies_once() {
        let mut copies = Vec::new();
        for words in ["a", "b", " \n", "a"] {
            keep(&mut copies, words.to_owned());
        }
        assert_eq!(copies, ["a", "b"]);
    }
}
