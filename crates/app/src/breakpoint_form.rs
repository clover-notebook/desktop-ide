//! The window with the options of one breakpoint.

use std::rc::Rc;

use clover_debug::breakpoints::Breakpoint;
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{prelude::*, *};

use crate::debugger::Debugger;
use crate::look::{look, u, zoom};
use crate::notebook::place_name;
use crate::widgets::Titled;
use crate::widgets::{column, main_button, paragraph, quiet_button, row, text};

struct Form {
    debugger: Entity<Debugger>,
    breakpoint: Breakpoint,
    condition: Entity<InputState>,
    hits: Entity<InputState>,
    message: Entity<InputState>,
}

pub fn open(debugger: Entity<Debugger>, breakpoint: Breakpoint, window: &mut Window, cx: &mut App) {
    let title = t!(
        "Stop at {name}:{line}",
        name = place_name(&breakpoint.file),
        line = breakpoint.line
    );
    let mut field = |value: &str, example: &'static str| {
        let value = value.to_owned();
        cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(example)
        })
    };
    let form = Form {
        condition: field(&breakpoint.condition, "i == 100 && name != nullptr"),
        hits: field(&breakpoint.hits, "5"),
        message: field(&breakpoint.message, "i is {i}, the sum is {sum}"),
        debugger,
        breakpoint,
    };
    let first = form.condition.clone();
    let form = cx.new(|_| form);
    let keep = Rc::new({
        let form = form.clone();
        move |cx: &mut App| form.update(cx, |form, cx| form.keep(cx))
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let (removed, clicked, entered) = (form.clone(), keep.clone(), keep.clone());
        let remove = quiet_button("remove", "", t("Remove"), cx).on_click(move |_, window, cx| {
            removed.update(cx, |form, cx| form.remove(cx));
            window.close_dialog(cx);
        });
        let cancel = quiet_button("cancel", "", t("Cancel"), cx)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let save = main_button("keep", "", t("Save"), cx).on_click(move |_, window, cx| {
            clicked(cx);
            window.close_dialog(cx);
        });
        let buttons = row()
            .w_full()
            .gap(u(8.))
            .pt(u(6.))
            .child(remove)
            .child(div().flex_1())
            .child(cancel)
            .child(save);
        dialog
            .w(px(500. * zoom(cx)))
            .titled(title.clone())
            .child(form.clone())
            .footer(buttons)
            .close_button(false)
            .on_ok(move |_, _, cx| {
                entered(cx);
                true
            })
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

impl Form {
    fn keep(&self, cx: &mut Context<Self>) {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let breakpoint = Breakpoint {
            condition: value(&self.condition),
            hits: value(&self.hits),
            message: value(&self.message),
            ..self.breakpoint.clone()
        };
        self.debugger
            .update(cx, |debugger, cx| debugger.put_breakpoint(breakpoint, cx));
    }

    fn remove(&self, cx: &mut Context<Self>) {
        let (file, line) = (self.breakpoint.file.clone(), self.breakpoint.line);
        self.debugger.update(cx, |debugger, cx| {
            debugger.remove_breakpoint(&file, line, cx);
        });
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let field = |words: &'static str, about: &'static str, input: &Entity<InputState>| {
            column()
                .gap(u(5.))
                .child(text(words, 13., look.fg))
                .child(
                    Input::new(input)
                        .aria_label(words)
                        .font(look.code_font.clone()),
                )
                .child(paragraph(about, 12., look.muted))
        };
        let on = Checkbox::new("on")
            .label(t("Stop here"))
            .checked(!self.breakpoint.off)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.breakpoint.off = !on;
                cx.notify();
            }));
        column()
            .gap(u(14.))
            .child(on)
            .child(field(
                t("Only when this is true"),
                t("An expression with the variables of this line."),
                &self.condition,
            ))
            .child(field(
                t("Only from this visit on"),
                t("How often the program has to come here before it stops."),
                &self.hits,
            ))
            .child(field(
                t("Write this and go on"),
                t("The program doesn't stop. The text appears in the debug console, with the values of what is in braces."),
                &self.message,
            ))
    }
}
