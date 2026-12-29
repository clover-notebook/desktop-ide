//! Changing the parameters of a function everywhere.

use std::rc::Rc;

use clover_words::{plural, t};
use gpui_kit::*;

use super::Workbench;
use super::code::{Doubt, files, still_there};
use crate::ask::{failed, tell};
use crate::code::Asked;
use crate::code::signature::{Changed, Function};
use crate::signature_form;

impl Workbench {
    pub(super) fn change_parameters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_notebook = self
            .active_document()
            .is_some_and(|document| document.read(cx).notebook().is_some());
        if is_notebook {
            let words = t("This works in source files and headers, not in notebooks yet.");
            return tell(words, window, cx);
        }
        if let Some((asked, name)) = self.at_cursor(window, cx) {
            self.change_parameters_of(asked, name, window, cx);
        }
    }

    pub(super) fn change_parameters_of(
        &mut self,
        asked: Asked,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = self.folder.clone();
        let open: Vec<_> = self.open_texts(cx).into_keys().collect();
        let is_ours = move |path: &std::path::Path| match &folder {
            Some(folder) => path.starts_with(folder),
            None => open.iter().any(|open| open == path),
        };
        let found = self
            .code
            .update(cx, |code, cx| code.function(asked, name, is_ours, cx));
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            let _ = this.update_in(cx, |_, window, cx| match found {
                Ok(function) => {
                    let (this, function) = (cx.entity(), Rc::new(function));
                    let known = function.clone();
                    let done = move |changed, window: &mut Window, cx: &mut App| {
                        this.update(cx, |this, cx| {
                            this.check_parameters(known.clone(), changed, window, cx);
                        });
                    };
                    signature_form::open(function, done, window, cx);
                }
                Err(why) => failed(why, window, cx),
            });
        })
        .detach();
    }

    fn check_parameters(
        &mut self,
        function: Rc<Function>,
        changed: Changed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if changed.edit.changes.iter().all(|files| files.is_empty()) {
            return;
        }
        let texts = self.code.update(cx, |code, cx| code.texts(cx));
        if !function.is_current(&self.open_texts(cx)) {
            let words = t("The code changed meanwhile, so nothing was done. Try it once more.");
            return failed(words, window, cx);
        }
        let doubt = Doubt {
            title: t!(
                "Change “{name}” without all of its uses?",
                name = function.name
            ),
            anyway: t("Change anyway"),
            name: function.name.clone(),
            again: None,
        };
        let seen = function.seen();
        let done = move |this: &mut Self, left, window: &mut Window, cx: &mut Context<Self>| {
            let edit = changed.edit.clone();
            let Some(count) = this.apply_edit(edit, texts, window, cx) else {
                return;
            };
            this.forget_uses();
            let mut words = t!(
                "“{name}” has other parameters now, in {files}.",
                name = function.name,
                files = files(count)
            );
            match changed.losses {
                0 => {}
                calls => {
                    words.push(' ');
                    words += &plural(
                        calls,
                        "{count} call gave a value that also did something, which is gone now.",
                        "{count} calls gave a value that also did something, which is gone now.",
                        &[],
                    );
                }
            }
            words += &still_there(left);
            tell(words, window, cx);
        };
        self.look_for_more(doubt, seen, done, window, cx);
    }
}
