//! Questions with a few answers, in a window over the app.

use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{prelude::*, *};

use crate::look::{look, u, zoom};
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

pub fn ask(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    answers: Vec<Answer>,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, detail) = (title.into(), detail.into());
    let focus: Vec<_> = answers
        .iter()
        .map(|_| cx.focus_handle().tab_stop(true))
        .collect();
    let main = answers.iter().position(|answer| answer.main).unwrap_or(0);
    let first = focus[main].clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let look = look(cx);
        let mut buttons = row().justify_end().gap(u(8.)).pt(u(6.));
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
        let (answers, focus) = (answers.clone(), focus.clone());
        dialog
            .w(px(460. * zoom(cx)))
            .title(title.clone())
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

/// Says that something failed and what to do, until it is closed.
pub fn failed(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(message).autohide(false), cx);
}

/// Unsaved text can't be written where a crash doesn't reach it. That can happen
/// after every key, so there is only one such message.
pub fn not_kept(error: &str, window: &mut Window, cx: &mut App) {
    struct NotKept;
    let message = format!("Unsaved text is not safe from a crash: {error}. Save your files.");
    let message = Notification::warning(message).autohide(false);
    window.push_notification(message.id::<NotKept>(), cx);
}

/// The system's own window for choosing files didn't open.
pub fn no_file_window(error: &dyn std::fmt::Display, window: &mut Window, cx: &mut App) {
    let advice = if cfg!(target_os = "linux") {
        "Your desktop has no window for choosing files. Install the package xdg-desktop-portal \
         and the one for your desktop, such as xdg-desktop-portal-gtk, then sign in again."
            .to_owned()
    } else {
        format!("The window for choosing files can't open: {error}")
    };
    failed(advice, window, cx);
}

pub fn tell(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::info(message), cx);
}
