//! Changing the parameters of a function everywhere.

use std::rc::Rc;

use clover_language::refactor::signature::Parameter;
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
        let again = asked.clone();
        self.find_function(asked, name, window, cx, |_, function, window, cx| {
            Self::ask_for_parameters(again, Rc::new(function), None, window, cx);
        });
    }

    fn ask_for_parameters(
        asked: Asked,
        function: Rc<Function>,
        again: Option<(Vec<Parameter>, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, known) = (cx.entity(), function.clone());
        let done = move |changed, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.check_parameters(asked.clone(), known.clone(), changed, window, cx);
            });
        };
        signature_form::open(function, again, done, window, cx);
    }

    /// The same change once more, after closed notebooks were opened.
    fn change_again(
        &mut self,
        asked: &Asked,
        before: &Function,
        new: Vec<Parameter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asked = self.code.read(cx).once_more(asked);
        let parameters = before.before.parameters.clone();
        let again = asked.clone();
        let name = before.name.clone();
        self.find_function(
            asked,
            name,
            window,
            cx,
            move |this, function, window, cx| {
                if function.before.parameters != parameters {
                    let words =
                        t("The code changed meanwhile, so nothing was done. Try it once more.");
                    return failed(words, window, cx);
                }
                let function = Rc::new(function);
                match signature_form::change(&function, &new) {
                    Ok(changed) => this.check_parameters(again, function, changed, window, cx),
                    // Only the notebooks have calls, which need a value.
                    Err(why) => {
                        Self::ask_for_parameters(again, function, Some((new, why)), window, cx)
                    }
                }
            },
        );
    }

    fn find_function(
        &mut self,
        asked: Asked,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Function, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let folder = self.folder.clone();
        let open: Vec<_> = self
            .documents()
            .iter()
            .map(|open| open.read(cx).path.clone())
            .collect();
        let is_ours = move |path: &std::path::Path| match &folder {
            Some(folder) => path.starts_with(folder),
            None => open.iter().any(|open| open == path),
        };
        let found = self
            .code
            .update(cx, |code, cx| code.function(asked, name, is_ours, cx));
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(function) => then(this, function, window, cx),
                Err(why) => failed(why, window, cx),
            });
        })
        .detach();
    }

    fn check_parameters(
        &mut self,
        asked: Asked,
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
            again: Some((t("Open them and change"), {
                let (before, new) = (function.clone(), changed.new.clone());
                Rc::new(move |this, window, cx| {
                    this.change_again(&asked, &before, new.clone(), window, cx);
                })
            })),
        };
        let Some(seen) = function.seen() else {
            let words = t("More than the text of the cells would change.");
            return failed(words, window, cx);
        };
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
