//! Questions with a few answers, in a window over the app.

use std::rc::Rc;

use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::{prelude::*, *};

use crate::look::{look, u, zoom};
use crate::sides::Sides;
use crate::sides::in_lines;
use crate::widgets::Titled;
use crate::widgets::{main_button, paragraph, quiet_button, row};

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct Answer {
    words: SharedString,
    main: bool,
    act: Act,
}

impl Answer {
    pub fn new(
        words: impl Into<SharedString>,
        act: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            words: words.into(),
            main: false,
            act: Rc::new(act),
        }
    }

    /// The answer that Enter gives.
    pub fn main(mut self) -> Self {
        self.main = true;
        self
    }

    pub fn close(words: impl Into<SharedString>) -> Self {
        Self::new(words, |_, _| {})
    }
}

/// A question is easy to miss behind another window of the app.
pub fn come_forward(window: &mut Window, cx: &App) {
    let other = |active: AnyWindowHandle| active != window.window_handle();
    if cx.active_window().is_some_and(other) {
        window.activate_window();
    }
}

pub fn ask(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    answers: Vec<Answer>,
    window: &mut Window,
    cx: &mut App,
) {
    come_forward(window, cx);
    let (title, detail) = (title.into(), detail.into());
    let focus: Vec<_> = answers
        .iter()
        .map(|_| cx.focus_handle().tab_stop(true))
        .collect();
    let main = answers.iter().position(|answer| answer.main).unwrap_or(0);
    let first = focus[main].clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let look = look(cx);
        let mut buttons = row().at_end().flex_wrap().gap(u(8.)).pt(u(6.));
        for (index, answer) in answers.iter().enumerate() {
            let act = answer.act.clone();
            let button = if answer.main {
                main_button(("answer", index), "", &answer.words, cx)
            } else {
                quiet_button(("answer", index), "", &answer.words, cx)
            };
            let button = button.track_focus(&focus[index]);
            buttons = buttons.child(button.on_click(move |_, window, cx| {
                window.close_dialog(cx);
                act(window, cx);
            }));
        }
        // Three or four answers need more room to stand beside each other.
        let width = if answers.len() > 2 { 590. } else { 460. };
        let (answers, focus) = (answers.clone(), focus.clone());
        dialog
            .w(px(width * zoom(cx)))
            .titled(title.clone())
            .child(paragraph(detail.clone(), 13.5, look.soft))
            .footer(buttons)
            .close_button(false)
            // Enter gives the answer that the keyboard is on.
            .on_ok(move |_, window, cx| {
                let chosen = focus.iter().position(|focus| focus.is_focused(window));
                let act = answers[chosen.unwrap_or(main)].act.clone();
                window.defer(cx, move |window, cx| act(window, cx));
                true
            })
    });
    window.defer(cx, move |window, cx| window.focus(&first, cx));
}

/// Asks for a few words, such as a new name.
pub fn ask_words(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    before: String,
    act_words: &'static str,
    act: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, detail) = (title.into(), detail.into());
    let input = cx.new(|cx| InputState::new(window, cx).default_value(before));
    let act = Rc::new(act);
    let field = input.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let look = look(cx);
        let (chosen, chosen_with_enter) =
            ((act.clone(), field.clone()), (act.clone(), field.clone()));
        let button = main_button("answer", "", act_words, cx).on_click(move |_, window, cx| {
            window.close_dialog(cx);
            (chosen.0)(chosen.1.read(cx).value().to_string(), window, cx);
        });
        let close = quiet_button("close", "", t("Cancel"), cx)
            .on_click(|_, window, cx| window.close_dialog(cx));
        dialog
            .w(px(460. * zoom(cx)))
            .titled(title.clone())
            .child(paragraph(detail.clone(), 13.5, look.soft))
            .child(
                div()
                    .pt(u(8.))
                    .child(Input::new(&field).aria_label(title.clone())),
            )
            .footer(
                row()
                    .at_end()
                    .gap(u(8.))
                    .pt(u(6.))
                    .child(close)
                    .child(button),
            )
            .close_button(false)
            .on_ok(move |_, window, cx| {
                let (act, field) = chosen_with_enter.clone();
                window.defer(cx, move |window, cx| {
                    act(field.read(cx).value().to_string(), window, cx)
                });
                true
            })
    });
    window.defer(cx, move |window, cx| {
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            let length = input.value().len();
            input.set_selected_range(0..length, cx);
        });
    });
}

/// How many letters fit in a line of a message.
const LINE: usize = 42;

/// Says that something failed and what to do, until it is closed.
pub fn failed(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(
        Notification::error(in_lines(&message.into(), LINE)).autohide(false),
        cx,
    );
}

/// Something that a person has to look at, so it stays until they close it.
pub fn warn(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(
        Notification::warning(in_lines(&message.into(), LINE)).autohide(false),
        cx,
    );
}

/// Unsaved text can't be written where a crash doesn't reach it. That can happen
/// after every key, so there is only one such message.
pub fn not_kept(error: &str, window: &mut Window, cx: &mut App) {
    struct NotKept;
    let message = t!(
        "Unsaved text is not safe from a crash: {error}. Save your files.",
        error
    );
    let message = Notification::warning(in_lines(&message, LINE)).autohide(false);
    window.push_notification(message.id::<NotKept>(), cx);
}

/// The system's own window for choosing files didn't open.
pub fn no_file_window(error: &dyn std::fmt::Display, window: &mut Window, cx: &mut App) {
    let advice = if cfg!(target_os = "linux") {
        t(
            "Your desktop has no window for choosing files. Install the package xdg-desktop-portal \
         and the one for your desktop, such as xdg-desktop-portal-gtk, then sign in again.",
        )
        .to_owned()
    } else {
        t!("The window for choosing files can't open: {error}", error)
    };
    failed(advice, window, cx);
}

pub fn tell(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::info(in_lines(&message.into(), LINE)), cx);
}
