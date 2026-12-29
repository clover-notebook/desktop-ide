//! What the debugger and its breakpoints say, and questions to it.

use clover_words::t;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::debugger::{Debugger, Said};
use crate::look::{c, look, u};
use crate::widgets::{column, icon, paragraph, row};

pub struct DebugConsole {
    debugger: Entity<Debugger>,
    input: Entity<InputState>,
    /// Earlier questions, and the one that the arrow keys are at.
    asked: Vec<String>,
    at: usize,
    scroll: ScrollHandle,
    /// Lines when it was drawn last. New ones scroll into view.
    shown: usize,
    _events: [Subscription; 2],
}

impl DebugConsole {
    pub fn new(debugger: Entity<Debugger>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(
                "Ask for a value, or give LLDB a command such as “bt all”",
            ))
        });
        let events = [
            cx.observe(&debugger, |_, _, cx| cx.notify()),
            cx.subscribe_in(&input, window, |this, input, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let question = input.read(cx).value().to_string();
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                    if !question.trim().is_empty() {
                        this.asked.retain(|before| *before != question);
                        this.asked.push(question.clone());
                    }
                    this.at = this.asked.len();
                    this.debugger
                        .update(cx, |debugger, cx| debugger.ask(&question, cx));
                }
            }),
        ];
        Self {
            debugger,
            input,
            asked: Vec::new(),
            at: 0,
            scroll: ScrollHandle::new(),
            shown: 0,
            _events: events,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The arrow keys bring earlier questions back.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let at = match event.keystroke.key.as_str() {
            "up" => self.at.saturating_sub(1),
            "down" => (self.at + 1).min(self.asked.len()),
            _ => return,
        };
        self.at = at;
        let words = self.asked.get(at).cloned().unwrap_or_default();
        self.input
            .update(cx, |input, cx| input.set_value(words, window, cx));
        cx.stop_propagation();
    }
}

impl Render for DebugConsole {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let console = &self.debugger.read(cx).console;
        if console.len() != self.shown {
            self.shown = console.len();
            self.scroll.scroll_to_bottom();
        }
        let lines = console.iter().map(|said| {
            let (sign, words, color) = match said {
                Said::Debugger(words) => ("dot", words, look.soft),
                Said::Question(words) => ("chevron-right", words, look.fg),
                Said::Answer(words) => ("dot", words, look.accent),
                Said::Problem(words) => ("circle-x", words, look.bad),
            };
            row()
                .items_start()
                .gap(u(8.))
                .child(div().pt(u(3.)).child(icon(sign, 12., look.hint)))
                .child(
                    paragraph(words.clone(), 12.5, color)
                        .text_left()
                        .font(look.code_font.clone())
                        .flex_1()
                        .min_w_0(),
                )
        });
        column()
            .size_full()
            .child(
                column()
                    .id("debug-console")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(u(14.))
                    .py(u(8.))
                    .gap(u(2.))
                    .children(lines),
            )
            .child(
                div()
                    .flex_none()
                    .px(u(10.))
                    .py(u(7.))
                    .border_t_1()
                    .border_color(c(look.edge))
                    .capture_key_down(cx.listener(Self::on_key))
                    .child(Input::new(&self.input).font(look.code_font.clone())),
            )
    }
}
