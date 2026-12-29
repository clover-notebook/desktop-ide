//! Changes to the code that keep what it does: a function made of some lines, a variable
//! for a value, a value in place of a variable, and a function that is still missing.

use std::rc::Rc;

use clover_language::lsp_types::{self, TextDocumentIdentifier, TextEdit, WorkspaceEdit};
use clover_language::refactor::{
    self, Changed, Node, Place, ReadTree, ReadTreeParams, Refusal, known,
};
use clover_language::{clangd, convert, hierarchy};
use clover_toolchain::language;
use clover_words::{msg, t};
use gpui_kit::component::input::RopeExt;
use gpui_kit::*;

use super::Workbench;
use crate::ask::{ask_words, failed, tell};
use crate::code::{Asked, ask_changes};
use crate::macro_form;

/// No program has it, so it tells whether a change is possible before anyone thinks
/// of a better name.
const TRIAL: &str = "clover_trial_name";
const OUTSIDE: &str = msg("This works inside of one function.");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Function,
    Variable,
    Inline,
    Create,
}

/// Everything that a change is decided from. The text can't have changed since then.
struct Scene {
    asked: Asked,
    text: String,
    function: Node,
    selection: std::ops::Range<usize>,
    range: lsp_types::Range,
    is_cpp: bool,
    is_header: bool,
    texts: u64,
}

impl Scene {
    fn change(&self, change: Change, name: &str) -> Changed {
        let place = Place {
            text: &self.text,
            function: &self.function,
            selection: self.selection.clone(),
            is_cpp: self.is_cpp,
            is_header: self.is_header,
        };
        match change {
            Change::Function => refactor::extract_function(&place, name),
            Change::Variable => refactor::extract_variable(&place, name),
            Change::Inline => refactor::inline_variable(&place),
            Change::Create => refactor::create_function(&place),
        }
    }

    fn edit(&self, edits: Vec<TextEdit>) -> WorkspaceEdit {
        WorkspaceEdit::new([(self.asked.uri.clone(), edits)].into())
    }
}

impl Workbench {
    /// Shows what the macro at the cursor becomes, or everything that is selected.
    pub(super) fn explain_macro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let Some(editor) = document.read(cx).editor_in_use(cx) else {
            return tell(t("Put the cursor on a name first."), window, cx);
        };
        let text = editor.read(cx).text().clone();
        let answer = self
            .code
            .update(cx, |code, cx| code.explain_macro(&document, cx));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |_, window, cx| match answer {
                Err(why) => tell(why, window, cx),
                Ok(answer) => {
                    let range = answer.range.clone();
                    let put = move |code: String, window: &mut Window, cx: &mut App| {
                        editor.update(cx, |editor, cx| {
                            if *editor.text() != text {
                                return tell(
                                    t("The code changed meanwhile. Ask again."),
                                    window,
                                    cx,
                                );
                            }
                            editor.set_selected_range(range.clone(), cx);
                            editor.replace(code, window, cx);
                        });
                    };
                    macro_form::open(answer, put, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn refactor(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let document = document.read(cx);
        if document.notebook().is_some() {
            tell(
                t("This works in source files and headers, not in notebooks yet."),
                window,
                cx,
            );
            return;
        }
        let Some(editor) = document.editor_in_use(cx) else {
            return;
        };
        let (path, is_cpp) = (document.path.clone(), document.language == "cpp");
        let editor = editor.read(cx);
        let selection = editor.selected_range();
        if selection.is_empty() && matches!(change, Change::Function | Change::Variable) {
            let what = match change {
                Change::Function => t("Select the lines for the new function first."),
                _ => t("Select the value that needs a name first."),
            };
            tell(what, window, cx);
            return;
        }
        let place = |offset| editor.text().offset_to_position(offset);
        let range = lsp_types::Range::new(place(selection.start), place(selection.end));
        let text = editor.text().to_string();
        let (texts, asked, names) = self.code.update(cx, |code, cx| {
            let texts = code.texts(cx);
            let asked = code.at(&path, selection.start, cx);
            (texts, asked, code.names_in(&path, cx))
        });
        let Some((asked, names)) = asked.zip(names) else {
            let status = self.code.read(cx).status.clone();
            tell(super::code::explain(&status), window, cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let found = async {
                let names: Vec<_> = names.await?.into_iter().map(|(_, name)| name).collect();
                let Some(function) = hierarchy::around(&names, range.start) else {
                    return Err(t(OUTSIDE).to_owned());
                };
                let tree = asked.server.request::<ReadTree>(ReadTreeParams {
                    text_document: TextDocumentIdentifier::new(asked.uri.clone()),
                    range: function,
                });
                let tree = tree.get().await.map_err(|error| error.to_string())?;
                tree.ok_or_else(|| t(OUTSIDE).to_owned())
            };
            let found = found.await;
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(function) => {
                    let scene = Scene {
                        asked,
                        text,
                        function,
                        selection,
                        range,
                        is_cpp,
                        is_header: language::is_header(&path),
                        texts,
                    };
                    this.go_on_with(change, scene, window, cx);
                }
                Err(why) => tell(why, window, cx),
            });
        })
        .detach();
    }

    /// Asks for a name if the change needs one, but only once it is possible.
    fn go_on_with(
        &mut self,
        change: Change,
        scene: Scene,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edits = match scene.change(change, TRIAL) {
            Ok(edits) => edits,
            Err(Refusal::InClass) => return self.extract_in_class(scene, window, cx),
            Err(Refusal::Because(why)) => return tell(why, window, cx),
        };
        let (title, detail) = match change {
            Change::Function => (
                t("Name of the new function"),
                t("It gets the selected lines, and what they need as parameters."),
            ),
            Change::Variable => (
                t("Name of the new variable"),
                t("It gets the selected value, in the line before."),
            ),
            Change::Inline | Change::Create => {
                self.apply_edit(scene.edit(edits), scene.texts, window, cx);
                return;
            }
        };
        let (this, scene) = (cx.entity(), Rc::new(scene));
        let act = move |name: String, window: &mut Window, cx: &mut App| {
            let name = name.trim();
            if name.is_empty() {
                return;
            }
            match scene.change(change, name) {
                Ok(edits) => {
                    this.update(cx, |this, cx| {
                        this.apply_edit(scene.edit(edits), scene.texts, window, cx);
                    });
                }
                Err(Refusal::Because(why)) => failed(why, window, cx),
                Err(Refusal::InClass) => {}
            }
        };
        ask_words(title, detail, String::new(), t("Extract"), act, window, cx);
    }

    /// A function of a class needs a declaration too, which clangd can write.
    fn extract_in_class(&mut self, scene: Scene, window: &mut Window, cx: &mut Context<Self>) {
        let asked = scene.asked;
        let answer = ask_changes(&asked.server, asked.uri.clone(), scene.range);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.get().await.ok().flatten().unwrap_or_default();
            let command = known::extracting(answer).and_then(|offer| offer.command);
            let edit = command.and_then(|command| {
                let ask = |this: &mut Self, cx: &mut Context<Self>| {
                    let server = asked.server.clone();
                    this.code
                        .update(cx, |code, cx| code.change_of(server, command, cx))
                };
                this.update(cx, ask).ok()
            });
            let edit = match edit {
                Some(edit) => edit.await,
                None => None,
            };
            let changes = edit.and_then(convert::changes);
            let _ = this.update_in(cx, |_, window, cx| {
                let Some(changes) = changes else {
                    tell(
                        t("These lines can't become a function, because this one is written apart from its class. Whole lines without “return” work best."),
                        window,
                        cx,
                    );
                    return;
                };
                let this = cx.entity();
                let act = move |name: String, window: &mut Window, cx: &mut App| {
                    let name = name.trim();
                    if let Err(Refusal::Because(why)) = refactor::check_name(&scene.text, name) {
                        failed(why, window, cx);
                        return;
                    }
                    let named = changes.iter().filter_map(|(path, edits)| {
                        let edits = edits.iter().cloned().map(|mut edit| {
                            edit.new_text = edit.new_text.replace(known::NAME_OF_CLANGD, name);
                            edit
                        });
                        Some((clangd::uri(path)?, edits.collect()))
                    });
                    let edit = WorkspaceEdit::new(named.collect());
                    this.update(cx, |this, cx| this.apply_edit(edit, scene.texts, window, cx));
                };
                ask_words(
                    t("Name of the new function"),
                    t("It gets the selected lines and becomes a part of the class."),
                    String::new(),
                    t("Extract"),
                    act,
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
}
