//! The window for one more input of a program.

use std::path::PathBuf;
use std::rc::Rc;

use clover_project::arguments;
use clover_tests::inputs;
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::{prelude::*, *};

use crate::look::{look, u, zoom};
use crate::repository_form::{buttons, part};
use crate::widgets::{Titled, column, paragraph, row};

/// The answer of the window.
pub struct NewInput {
    pub folder: PathBuf,
    pub name: String,
    typed: String,
    arguments: String,
    expected: String,
}

impl NewInput {
    /// Only what someone wrote, but always one of them.
    pub fn files(&self) -> Vec<(PathBuf, String)> {
        let with_end = |text: &str| match text.is_empty() || text.ends_with('\n') {
            true => text.to_owned(),
            false => format!("{text}\n"),
        };
        let mut files = Vec::new();
        if !self.arguments.is_empty() {
            let path = inputs::arguments_of(&self.folder, &self.name);
            files.push((path, with_end(&self.arguments)));
        }
        if !self.expected.trim().is_empty() {
            let path = inputs::output_of(&self.folder, &self.name);
            files.push((path, with_end(&self.expected)));
        }
        if !self.typed.is_empty() || files.is_empty() {
            let path = inputs::input_of(&self.folder, &self.name);
            files.insert(0, (path, with_end(&self.typed)));
        }
        files
    }
}

struct InputForm {
    folder: PathBuf,
    name: Entity<InputState>,
    arguments: Entity<InputState>,
    typed: Entity<TextareaState>,
    expected: Entity<TextareaState>,
    problem: Option<String>,
}

impl InputForm {
    fn made(&self, cx: &App) -> Result<NewInput, String> {
        let name = self.name.read(cx).value().trim().to_owned();
        if let Some(problem) = inputs::problem_with(&name, &self.folder) {
            return Err(problem);
        }
        let arguments = self.arguments.read(cx).value().trim().to_owned();
        arguments::split(&arguments)?;
        Ok(NewInput {
            folder: self.folder.clone(),
            name,
            typed: self.typed.read(cx).value().to_string(),
            arguments,
            expected: self.expected.read(cx).value().to_string(),
        })
    }
}

impl Render for InputForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let code = |field: &Entity<TextareaState>| {
            Textarea::new(field).font_family(look.code_font.family.clone())
        };
        let about = t(
            "Leave the output empty if you don't know it yet. After the run you can accept what the program printed.",
        );
        column()
            .gap(u(16.))
            .child(
                row()
                    .gap(u(12.))
                    .child(
                        part(t("Name"), Input::new(&self.name).aria_label(t("Name")), cx)
                            .w(u(180.))
                            .flex_none(),
                    )
                    .child(
                        part(
                            t("Arguments"),
                            Input::new(&self.arguments).aria_label(t("Arguments")),
                            cx,
                        )
                        .flex_1()
                        .min_w_0(),
                    ),
            )
            .child(
                row()
                    .items_start()
                    .gap(u(12.))
                    .child(
                        part(t("What you type"), code(&self.typed), cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        part(t("What it has to print"), code(&self.expected), cx)
                            .flex_1()
                            .min_w_0(),
                    ),
            )
            .child(match &self.problem {
                Some(problem) => paragraph(problem.clone(), 12.5, look.bad),
                None => paragraph(about, 12.5, look.muted),
            })
    }
}

/// `program` is how the window calls it.
pub fn open(
    folder: PathBuf,
    program: String,
    done: impl Fn(NewInput, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let done = Rc::new(done);
    let name = cx.new(|cx| InputState::new(window, cx).default_value(inputs::next_name(&folder)));
    let arguments = cx.new(|cx| InputState::new(window, cx).placeholder("--size 20"));
    let mut area = || cx.new(|cx| TextareaState::new(window, cx).auto_grow(8, 14));
    let (typed, expected) = (area(), area());
    let first = typed.clone();
    let form = cx.new(|cx| {
        for field in [&name, &arguments] {
            cx.subscribe(field, |this: &mut InputForm, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.problem = None;
                    cx.notify();
                }
            })
            .detach();
        }
        InputForm {
            folder,
            name,
            arguments,
            typed,
            expected,
            problem: None,
        }
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| match form.read(cx).made(cx) {
                Ok(new) => {
                    done(new, window, cx);
                    true
                }
                Err(problem) => {
                    form.update(cx, |form, cx| {
                        form.problem = Some(problem);
                        cx.notify();
                    });
                    false
                }
            }
        };
        dialog
            .w(px(680. * zoom(cx)))
            .titled(t!("New input for {program}", program))
            .child(form.clone())
            .footer(buttons(t("Save and run"), act.clone(), cx))
            .close_button(false)
            .on_ok(move |_, window, cx| act(window, cx))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn writes_only_what_is_there() {
        let new = |typed: &str, arguments: &str, expected: &str| NewInput {
            folder: "/p/main.inputs".into(),
            name: "1".into(),
            typed: typed.into(),
            arguments: arguments.into(),
            expected: expected.into(),
        };
        let names = |new: NewInput| {
            let files = new.files().into_iter();
            let names = files.map(|(path, _)| path.extension().unwrap().to_owned());
            names.collect::<Vec<_>>()
        };
        assert_eq!(names(new("", "", "")), ["in"]);
        assert_eq!(names(new("", "-v", "")), ["args"]);
        assert_eq!(names(new("1", "", "2\n")), ["in", "out"]);
        assert_eq!(new("1", "", "").files()[0].1, "1\n");
    }
}
