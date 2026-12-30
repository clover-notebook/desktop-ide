//! The window that writes the usual functions of a class, structure or enum.

use std::rc::Rc;

use clover_members::{Choice, Type, Wish, Written};
use clover_words::{msg, t};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt};
use gpui_kit::{prelude::*, *};

use crate::code_form::option;
use crate::look::{c, colored, look, u, zoom};
use crate::repository_form::{buttons, part};
use crate::spoken::spoken;
use crate::widgets::{Reachable, Titled, column, hint, paragraph, quiet_button, row, text};

/// More of the preview only makes it slow.
const MOST_LINES: usize = 400;

/// What the window has to know beside the type.
pub struct Around {
    pub is_modern: bool,
    pub is_old: bool,
    pub is_header: bool,
    pub indent: String,
}

struct MembersForm {
    it: Type,
    around: Around,
    /// In the order in which they are offered.
    choices: Vec<Choice>,
    chosen: Vec<Choice>,
    fields: Vec<bool>,
}

fn explain(choice: Choice, is_cpp: bool, is_enum: bool) -> &'static str {
    t(match (choice, is_cpp) {
        (Choice::Constructor, _) => msg("Takes a value for each chosen field."),
        (Choice::Empty, _) => msg("So that one can be made without any value."),
        (Choice::Getters, _) => msg("A function for each field that returns its value."),
        (Choice::Setters, _) => msg("A function for each field that changes its value."),
        (Choice::Equality, _) => msg("Two are equal if all chosen fields are."),
        (Choice::Order, _) => msg("Compares the first field, then the next. Sorting needs it."),
        (Choice::Name, _) => msg("A text for each value, for output and messages."),
        (Choice::FromName, _) => msg("Finds the value for a text, and says if there is none."),
        (Choice::Values, _) => msg("An array with each value once, for loops."),
        (Choice::Print, true) if is_enum => msg("Shows the name with std::cout and other streams."),
        (Choice::Print, true) => msg("Shows its fields with std::cout and other streams."),
        (Choice::Print, false) => msg("Shows its fields with printf."),
    })
}

impl MembersForm {
    fn new(it: Type, around: Around) -> Self {
        let choices: Vec<_> = Choice::ALL
            .into_iter()
            .filter(|choice| it.can(*choice))
            .collect();
        Self {
            chosen: choices.first().copied().into_iter().collect(),
            fields: vec![true; it.fields.len()],
            choices,
            it,
            around,
        }
    }

    fn written(&self) -> Option<Written> {
        let fields = self.fields.iter().enumerate();
        let fields: Vec<_> = fields.filter(|it| *it.1).map(|it| it.0).collect();
        self.it.write(&Wish {
            choices: &self.chosen,
            fields: &fields,
            is_modern: self.around.is_modern,
            is_old: self.around.is_old,
            is_header: self.around.is_header,
            indent: &self.around.indent,
        })
    }

    fn toggle(&mut self, choice: Choice) {
        if self.chosen.contains(&choice) {
            self.chosen.retain(|chosen| *chosen != choice);
        } else {
            self.chosen.push(choice);
        }
    }

    /// Whether one of the chosen functions can use this field.
    fn takes_part(&self, field: usize) -> bool {
        let mut chosen = self.chosen.iter();
        chosen.any(|choice| self.it.allows(*choice, field))
    }

    fn render_choices(&self, cx: &mut Context<Self>) -> Div {
        let options = self.choices.iter().map(|choice| {
            let choice = *choice;
            let is_on = self.chosen.contains(&choice);
            let words = choice.label(self.it.is_cpp);
            let tip = explain(choice, self.it.is_cpp, self.it.is_enum());
            option(words, is_on, cx)
                .role(Role::CheckBox)
                .reachable(cx)
                .tooltip(hint(tip))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle(choice);
                    cx.notify();
                }))
        });
        row()
            .flex_wrap()
            .gap(u(6.))
            .children(options.collect::<Vec<_>>())
    }

    fn render_fields(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let fields = self.it.fields.iter().enumerate().map(|(index, field)| {
            let takes_part = self.takes_part(index);
            let sizes: String = field.sizes.iter().map(|size| format!("[{size}]")).collect();
            row()
                .gap(u(10.))
                .h(u(26.))
                .child(
                    Checkbox::new(("field", index))
                        .small()
                        .label(field.name.clone())
                        .checked(self.fields[index] && takes_part)
                        .disabled(!takes_part)
                        .on_click(cx.listener(move |this, is_on: &bool, _, cx| {
                            this.fields[index] = *is_on;
                            cx.notify();
                        })),
                )
                .child(
                    text(format!("{}{sizes}", field.type_name), 12., look.muted)
                        .font(look.code_font.clone())
                        .min_w_0()
                        .truncate(),
                )
        });
        div()
            .id("fields")
            .max_h(u(190.))
            .overflow_y_scroll()
            .children(fields.collect::<Vec<_>>())
    }

    fn render_code(&self, code: &str, cx: &App) -> impl IntoElement {
        let look = look(cx);
        let lines: Vec<_> = code.lines().take(MOST_LINES).collect();
        let code = lines.join("\n");
        let language = if self.it.is_cpp { "cpp" } else { "c" };
        let colors = colored(language, &code, &cx.theme().highlight_theme);
        let colors = colors.into_iter().map(|(range, style)| {
            let color = Some(rgb(style.color).into());
            let style = HighlightStyle {
                color,
                ..Default::default()
            };
            (range, style)
        });
        let colors: Vec<_> = colors.collect();
        div()
            .id("preview")
            .max_h(u(250.))
            .overflow_scroll()
            .p(u(12.))
            .rounded(u(10.))
            .border_1()
            .border_color(c(look.edge))
            .bg(c(look.panel))
            .font(look.code_font.clone())
            .text_size(u(12.5))
            .line_height(relative(1.5))
            .whitespace_nowrap()
            .text_left()
            .text_color(c(look.fg))
            .child(spoken(
                &code.clone().into(),
                StyledText::new(code).with_highlights(colors),
            ))
    }
}

impl Render for MembersForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let used: Vec<_> = (0..self.fields.len())
            .filter(|it| self.takes_part(*it))
            .collect();
        let are_all = used.iter().all(|field| self.fields[*field]);
        let all = (used.len() > 1).then(|| {
            quiet_button(
                "all-fields",
                "",
                if are_all { t("None") } else { t("All") },
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.fields.fill(!are_all);
                cx.notify();
            }))
        });
        let with = match self.it.is_enum() {
            true => t("With these values"),
            false => t("With these fields"),
        };
        let names = row()
            .justify_between()
            .child(text(with, 12.5, look.soft))
            .children(all);
        column()
            .gap(u(16.))
            .child(part(t("Write"), self.render_choices(cx), cx))
            .child(
                column()
                    .gap(u(5.))
                    .child(names)
                    .child(self.render_fields(cx)),
            )
            .child(match self.written() {
                Some(written) => self.render_code(&written.code, cx).into_any_element(),
                None => paragraph(
                    t("Choose what to write and what it is about."),
                    12.5,
                    look.muted,
                )
                .into_any_element(),
            })
    }
}

pub fn open(
    it: Type,
    around: Around,
    done: impl Fn(Written, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let done = Rc::new(done);
    let title = clover_words::t!("Functions for {name}", name = it.name);
    let form = cx.new(|_| MembersForm::new(it, around));
    // Without it, Enter would belong to the first field.
    let focus = cx.focus_handle();
    let first = focus.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let Some(written) = form.read(cx).written() else {
                    return false;
                };
                let done = done.clone();
                window.defer(cx, move |window, cx| done(written, window, cx));
                true
            }
        };
        let enter = act.clone();
        dialog
            .w(px(680. * zoom(cx)))
            .titled(title.clone())
            .child(div().track_focus(&focus).child(form.clone()))
            .footer(buttons(t("Write them"), act, cx))
            .on_ok(move |_, window, cx| enter(window, cx))
    });
    window.defer(cx, move |window, cx| first.focus(window, cx));
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn starts_with_something_useful() {
        let text = "struct P {\n  int x;\n  int list[2];\n};\n";
        let it = clover_members::read(text, 0, true).unwrap();
        let around = Around {
            is_modern: true,
            is_old: false,
            is_header: false,
            indent: "  ".into(),
        };
        let mut form = MembersForm::new(it, around);
        assert_eq!(form.written().unwrap().code, "explicit P(int x) : x(x) {}");
        assert!(form.takes_part(0) && !form.takes_part(1));
        form.toggle(Choice::Constructor);
        assert_eq!(form.written(), None);
        form.toggle(Choice::Equality);
        assert!(form.takes_part(1));
    }
}
