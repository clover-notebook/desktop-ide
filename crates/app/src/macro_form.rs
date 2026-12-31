//! The window that shows what a macro becomes, one step after the other.

use std::ops::Range;
use std::rc::Rc;

use clover_toolchain::macros::Answer;
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::sides::Sides;
use crate::spoken::spoken;
use crate::widgets::Titled;
use crate::widgets::{column, heading, main_button, paragraph, quiet_button, row, text};

type Put = dyn Fn(String, &mut Window, &mut App);

struct MacroForm {
    answer: Answer,
    put: Rc<Put>,
}

pub fn open(
    answer: Answer,
    put: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let form = cx.new(|_| MacroForm {
        answer,
        put: Rc::new(put),
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .w(px(680. * zoom(cx)))
            .titled(t("What it becomes"))
            .child(form.clone())
    });
}

/// On one line, so that a macro of many lines doesn't fill the window with gaps.
fn joined(code: &str) -> String {
    code.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Colors and flags say more in the other form.
fn with_hex(value: &str) -> String {
    match value.parse::<u64>() {
        Ok(number) if number > 9 => format!("{value}  =  0x{number:x}"),
        _ => value.to_owned(),
    }
}

impl MacroForm {
    /// What stands there in the end.
    fn end(&self) -> &str {
        let last = self.answer.steps.last().map(|step| &step.text);
        self.answer
            .end
            .as_ref()
            .or(last)
            .unwrap_or(&self.answer.code)
    }
}

fn code(words: impl Into<SharedString>, new: Range<usize>, cx: &App) -> Div {
    let words = words.into();
    let look = look(cx);
    let style = HighlightStyle {
        color: Some(c(look.accent)),
        background_color: Some(c(look.accent).opacity(0.14)),
        ..Default::default()
    };
    div()
        .font(look.code_font.clone())
        .text_size(u(13.))
        .line_height(relative(1.5))
        .text_color(c(look.fg))
        .child(spoken(
            &words,
            StyledText::new(words.clone())
                .with_highlights((!new.is_empty()).then_some((new, style))),
        ))
}

impl Render for MacroForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let answer = &self.answer;
        let steps = answer.steps.iter().map(|step| {
            let rule = match step.body.as_str() {
                "" => t!("{head} is empty", head = step.head),
                body => format!("{}  →  {body}", step.head),
            };
            column()
                .gap(u(3.))
                .child(
                    div()
                        .font(look.code_font.clone())
                        .text_size(u(11.5))
                        .text_color(c(look.muted))
                        .child(rule),
                )
                .child(code(step.text.clone(), step.changed.clone(), cx))
        });
        let end = answer.end.clone().map(|end| {
            column()
                .gap(u(3.))
                .child(text(
                    t("What the compiler fills in at the end"),
                    11.5,
                    look.muted,
                ))
                .child(code(end, 0..0, cx))
        });
        let list = column()
            .id("steps")
            .max_h(u(380.))
            .overflow_y_scroll()
            .gap(u(14.))
            .child(code(joined(&answer.code), 0..0, cx))
            .children(steps)
            .children(end);
        let value = answer.value.clone().map(|value| {
            column()
                .gap(u(4.))
                .child(heading(t("Value"), cx))
                .child(code(with_hex(&value), 0..0, cx).text_size(u(17.)))
        });
        let has_changed = self.end() != answer.code;
        let (whole, put) = (self.end().to_owned(), self.put.clone());
        let copied = whole.clone();
        column()
            .gap(u(16.))
            .child(list)
            .children(value)
            .when(!has_changed, |form| {
                form.child(paragraph(
                    t("There are no macros in it. The compiler works the value out before the program runs."),
                    12.5,
                    look.muted,
                ))
            })
            .when(has_changed, |form| {
                form.child(
                    row()
                        .at_end()
                        .gap(u(8.))
                        .child(quiet_button("copy", "copy", t("Copy"), cx).on_click(
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            },
                        ))
                        .child(main_button("put", "", t("Put it in the code"), cx).on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                put(whole.clone(), window, cx);
                            },
                        )),
                )
            })
    }
}
