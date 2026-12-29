//! The window for the parameters of a function.

use std::rc::Rc;

use clover_language::refactor::signature::{self, Parameter, name_of};
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::code::signature::{Changed, Function};
use crate::look::{c, look, u, zoom};
use crate::repository_form::{buttons, part};
use crate::widgets::Titled;
use crate::widgets::{column, icon_button, paragraph, quiet_button, row, text};

struct Row {
    from: Option<usize>,
    words: Entity<InputState>,
    /// What the calls that exist give. Only new parameters need it.
    value: Entity<InputState>,
}

struct SignatureForm {
    function: Rc<Function>,
    rows: Vec<Row>,
    problem: Option<String>,
}

/// Why these can't be the parameters.
fn problem_of(new: &[Parameter], is_called: bool) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for parameter in new {
        let words = parameter.text.trim();
        if words.is_empty() {
            return Some(t("Write the type and the name of each parameter, or remove it.").into());
        }
        let read = signature::read(&format!("({words})"), 0);
        let read = read.filter(|read| read.parameters == [words] && !read.takes_more);
        let is_number = words.starts_with(|sign: char| sign.is_ascii_digit());
        if read.is_none() || words == "void" || is_number {
            return Some(t!(
                "“{words}” isn't one parameter, such as “const char *name”.",
                words
            ));
        }
        let name = name_of(words);
        if parameter.from.is_none() && name.is_none() {
            return Some(t!("“{words}” needs a type and a name.", words));
        }
        if let Some(name) = name {
            if names.contains(&name) {
                return Some(t!("Two parameters have the name “{name}”.", name));
            }
            names.push(name);
        }
        if parameter.from.is_none() && is_called && parameter.value.trim().is_empty() {
            return Some(t!(
                "Write what the calls that exist give for “{words}”.",
                words
            ));
        }
    }
    None
}

/// What these parameters come to, or why they can't be the ones.
pub fn change(function: &Function, new: &[Parameter]) -> Result<Changed, String> {
    match problem_of(new, function.is_called()) {
        Some(problem) => Err(problem),
        None => function.change(new),
    }
}

/// The parameters as they are now.
fn unchanged(function: &Function) -> Vec<Parameter> {
    let before = function.before.parameters.iter().enumerate();
    let parameters = before.map(|(number, words)| Parameter {
        text: words.clone(),
        from: Some(number),
        value: String::new(),
    });
    parameters.collect()
}

impl SignatureForm {
    fn add(&mut self, parameter: Parameter, window: &mut Window, cx: &mut Context<Self>) {
        let mut field = |value: String, example: &'static str| {
            let field = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(example)
            });
            cx.subscribe(&field, |this: &mut Self, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.problem = None;
                    cx.notify();
                }
            })
            .detach();
            field
        };
        self.rows.push(Row {
            from: parameter.from,
            words: field(parameter.text, "int count"),
            value: field(parameter.value, "0"),
        });
    }

    fn read(&self, cx: &App) -> Vec<Parameter> {
        let rows = self.rows.iter().map(|row| Parameter {
            text: row.words.read(cx).value().trim().to_owned(),
            from: row.from,
            value: row.value.read(cx).value().trim().to_owned(),
        });
        rows.collect()
    }

    fn finish(&mut self, cx: &mut Context<Self>) -> Option<Changed> {
        let new = self.read(cx);
        let changed = change(&self.function, &new);
        cx.notify();
        changed.map_err(|problem| self.problem = Some(problem)).ok()
    }

    fn row(&self, number: usize, cx: &mut Context<Self>) -> Div {
        let one = &self.rows[number];
        let code = look(cx).code_font.family.clone();
        let is_new = one.from.is_none() && self.function.is_called();
        let field = |field: &Entity<InputState>| Input::new(field).font_family(code.clone());
        let last = self.rows.len() - 1;
        let up = icon_button(("up", number), "arrow-up", t("Move up"), cx);
        let down = icon_button(("down", number), "arrow-down", t("Move down"), cx);
        let remove = icon_button(("remove", number), "x", t("Remove"), cx);
        row()
            .gap(u(4.))
            .child(div().flex_1().min_w_0().child(field(&one.words)))
            .when(is_new, |row| {
                let words = text(t("calls give"), 12.5, look(cx).muted);
                row.child(words.px(u(6.)))
                    .child(div().w(u(130.)).child(field(&one.value)))
            })
            .child(up.when(number == 0, |up| up.opacity(0.35)).on_click(
                cx.listener(move |this, _, _, cx| this.swap(number.checked_sub(1), number, cx)),
            ))
            .child(
                down.when(number == last, |down| down.opacity(0.35))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.swap(Some(number + 1), number, cx)),
                    ),
            )
            .child(remove.on_click(cx.listener(move |this, _, _, cx| {
                this.rows.remove(number);
                this.problem = None;
                cx.notify();
            })))
    }

    fn swap(&mut self, other: Option<usize>, number: usize, cx: &mut Context<Self>) {
        if let Some(other) = other.filter(|other| *other < self.rows.len()) {
            self.rows.swap(other, number);
            self.problem = None;
            cx.notify();
        }
    }
}

impl Render for SignatureForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = (0..self.rows.len()).map(|row| self.row(row, cx)).collect();
        let look = look(cx).clone();
        let mut shown: Vec<_> = self.read(cx).into_iter().map(|it| it.text).collect();
        if self.function.before.takes_more {
            shown.push("...".into());
        }
        let shown = format!("{}({})", self.function.name, shown.join(", "));
        let add = quiet_button("add", "plus", t("Add a parameter"), cx);
        column()
            .gap(u(16.))
            .child(part(
                t("Type and name, in their order"),
                column()
                    .gap(u(6.))
                    .children(rows)
                    .child(row().child(add.on_click(cx.listener(|this, _, window, cx| {
                        this.add(Parameter::default(), window, cx);
                        this.problem = None;
                        if let Some(row) = this.rows.last() {
                            row.words
                                .clone()
                                .update(cx, |field, cx| field.focus(window, cx));
                        }
                        cx.notify();
                    })))),
                cx,
            ))
            .child(
                div()
                    .p(u(10.))
                    .rounded(u(8.))
                    .bg(c(look.hover))
                    .font_family(look.code_font.family.clone())
                    .child(paragraph(shown, 12.5, look.soft)),
            )
            .child(paragraph(
                t("Changes the function, its declarations and every call in this project."),
                12.5,
                look.muted,
            ))
            .children(
                self.problem
                    .clone()
                    .map(|problem| paragraph(problem, 12.5, look.bad)),
            )
    }
}

/// `again` has what someone wrote before and what is still missing there.
pub fn open(
    function: Rc<Function>,
    again: Option<(Vec<Parameter>, String)>,
    done: impl Fn(Changed, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = t!("Parameters of “{name}”", name = function.name);
    let (start, problem) = again.map_or_else(
        || (unchanged(&function), None),
        |(start, problem)| (start, Some(problem)),
    );
    let form = cx.new(|cx| {
        let mut form = SignatureForm {
            rows: Vec::new(),
            problem,
            function: function.clone(),
        };
        for parameter in start {
            form.add(parameter, window, cx);
        }
        form
    });
    let first = form.read(cx).rows.first().map(|row| row.words.clone());
    let done = Rc::new(done);
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let changed = form.update(cx, |form, cx| form.finish(cx));
                let is_done = changed.is_some();
                if let Some(changed) = changed {
                    let done = done.clone();
                    // The next question comes once this window is gone.
                    window.defer(cx, move |window, cx| done(changed, window, cx));
                }
                is_done
            }
        };
        dialog
            .w(px(620. * zoom(cx)))
            .titled(title.clone())
            .child(form.clone())
            .footer(buttons(t("Change"), act.clone(), cx))
            .close_button(false)
            .on_ok(move |_, window, cx| act(window, cx))
    });
    if let Some(first) = first {
        window.defer(cx, move |window, cx| {
            first.update(cx, |field, cx| field.focus(window, cx));
        });
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn checks_the_parameters() {
        let problem = |all: &[(&str, Option<usize>, &str)]| {
            let new = all.iter().map(|(text, from, value)| Parameter {
                text: (*text).into(),
                from: *from,
                value: (*value).into(),
            });
            problem_of(&new.collect::<Vec<_>>(), true)
        };
        assert_eq!(
            problem(&[("int a", Some(0), ""), ("int b", None, "1")]),
            None
        );
        assert_eq!(problem(&[("void (*f)(int, int)", None, "g")]), None);
        assert_eq!(problem(&[("int", Some(0), "")]), None);
        for bad in [
            "",
            "int a, int b",
            "int a)",
            "int",
            "int a = 3",
            "...",
            "2int a",
        ] {
            assert!(problem(&[(bad, None, "1")]).is_some(), "{bad}");
        }
        assert!(problem(&[("int a", None, "")]).is_some());
        assert!(problem(&[("int a", Some(1), ""), ("char a", Some(0), "")]).is_some());
    }
}
