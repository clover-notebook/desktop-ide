//! A small "?" beside a word that not everyone knows. It explains it when the
//! pointer rests on it, and after a click or Enter it stays open.

use std::time::Duration;

use clover_words::t;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::popover::Popover;
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u};
use crate::widgets::{code_row, column, paragraph, text};

const REST: Duration = Duration::from_millis(150);
/// Enough to move the pointer from the sign to the text.
const LEAVE: Duration = Duration::from_millis(250);

#[derive(IntoElement)]
pub struct Explanation {
    id: &'static str,
    title: &'static str,
    parts: Vec<Part>,
}

#[derive(Clone, Copy)]
pub enum Part {
    Words(&'static str),
    /// A word that stands out, and what it means.
    Choice(&'static str, &'static str),
    /// A line of code, and what is to see in it.
    Code(&'static str, &'static str),
}

#[derive(Default)]
struct State {
    is_open: bool,
    /// Someone asked for it, so it doesn't leave with the pointer.
    is_kept: bool,
    is_under_pointer: bool,
    wait: Option<Task<()>>,
}

impl State {
    fn hover(&mut self, is_there: bool, cx: &mut Context<Self>) {
        self.is_under_pointer = is_there;
        let delay = if is_there { REST } else { LEAVE };
        self.wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                let is_open = this.is_under_pointer || this.is_kept;
                if this.is_open != is_open {
                    this.is_open = is_open;
                    cx.notify();
                }
            });
        }));
    }

    /// Answers a click on the sign, a click elsewhere and Escape.
    fn ask(&mut self, open: bool, cx: &mut Context<Self>) {
        // The pointer opened it already, so a click means that it should stay.
        let stays = open || (self.is_under_pointer && !self.is_kept);
        self.is_open = stays;
        self.is_kept = stays;
        self.wait = None;
        cx.notify();
    }
}

impl Explanation {
    pub fn new(id: &'static str, title: &'static str, parts: Vec<Part>) -> Self {
        Self { id, title, parts }
    }
}

impl RenderOnce for Explanation {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, _| State::default());
        let is_open = state.read(cx).is_open;
        let (on_sign, on_text) = (state.clone(), state.clone());
        let words = format!("{}: {}", t("What is this?"), self.title);
        let sign = Button::new("sign")
            .outline()
            .xsmall()
            .size(u(18.))
            .rounded(px(99.))
            .label("?")
            .accessibility_label(words);
        let (title, parts) = (self.title, self.parts);
        div()
            .id((self.id, 1usize))
            .flex_none()
            .on_hover(move |is_there, _, cx| {
                on_sign.update(cx, |this, cx| this.hover(*is_there, cx))
            })
            .child(
                Popover::new((self.id, 2usize))
                    .open(is_open)
                    .on_open_change(move |open, _, cx| {
                        state.update(cx, |this, cx| this.ask(*open, cx));
                    })
                    .trigger(sign)
                    .content(move |_, _, cx| {
                        let look = look(cx).clone();
                        let state = on_text.clone();
                        let parts = parts.iter().map(|part| {
                            let words = |words| paragraph(words, 13., look.muted);
                            match *part {
                                Part::Words(all) => column().child(words(all)),
                                Part::Choice(name, meaning) => column()
                                    .child(
                                        text(name, 13., look.fg).font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(words(meaning)),
                                Part::Code(line, meaning) => column()
                                    .gap(u(5.))
                                    .child(
                                        code_row()
                                            .px(u(9.))
                                            .py(u(5.))
                                            .rounded(u(6.))
                                            .bg(c(look.hover))
                                            .text_size(u(12.5))
                                            .text_color(c(look.palette.code))
                                            .font(look.code_font.clone())
                                            .child(line),
                                    )
                                    .child(words(meaning)),
                            }
                        });
                        column()
                            .id("text")
                            .w(u(330.))
                            .gap(u(8.))
                            .on_hover(move |is_there, _, cx| {
                                state.update(cx, |this, cx| this.hover(*is_there, cx));
                            })
                            .child(text(title, 14., look.fg).font_weight(FontWeight::SEMIBOLD))
                            .children(parts)
                    }),
            )
    }
}
