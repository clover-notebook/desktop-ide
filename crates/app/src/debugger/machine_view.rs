//! What the compiler made of the function where the program stopped.

use std::ops::Range;

use clover_assembly::explain;
use clover_debug::machine::{Instruction, Line};
use clover_settings::commands::Command;
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::Debugger;
use crate::look::{Look, c, look, u};
use crate::widgets::{column, command_button, hint, icon, paragraph, row, text};

pub struct MachineView {
    debugger: Entity<Debugger>,
    lines: Option<Result<Vec<Line>, String>>,
    /// The picture of the debugger that this belongs to.
    seen: u64,
    reading: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _event: Subscription,
}

impl MachineView {
    pub fn new(debugger: Entity<Debugger>, cx: &mut Context<Self>) -> Self {
        let event = cx.observe(&debugger, |_, _, cx| cx.notify());
        Self {
            debugger,
            lines: None,
            seen: 0,
            reading: None,
            scroll: UniformListScrollHandle::new(),
            _event: event,
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let answer = self.debugger.update(cx, |debugger, cx| {
            self.seen = debugger.pictures();
            debugger.machine(cx)
        });
        self.reading = answer.map(|answer| {
            cx.spawn(async move |this, cx| {
                let lines = answer.await;
                let _ = this.update(cx, |this, cx| {
                    let is_next = |line: &Line| matches!(line, Line::Instruction(it) if it.is_next);
                    let next = lines
                        .as_ref()
                        .ok()
                        .and_then(|lines| lines.iter().position(is_next));
                    if let Some(next) = next {
                        this.scroll.scroll_to_item(next, ScrollStrategy::Center);
                    }
                    this.lines = Some(lines);
                    cx.notify();
                });
            })
        });
    }
}

fn render_line(line: &Line, look: &Look) -> AnyElement {
    let frame = row()
        .h(u(21.))
        .w_full()
        .px(u(14.))
        .gap(u(10.))
        .overflow_hidden()
        .font(look.code_font.clone());
    let one = match line {
        Line::Code { number, words } => {
            return frame
                .bg(c(look.side))
                .child(text(number.to_string(), 12., look.hint).flex_none())
                .child(text(words.clone(), 12., look.muted).truncate())
                .into_any_element();
        }
        Line::Instruction(one) => one,
    };
    let Instruction {
        address,
        offset,
        name,
        parts,
        note,
        is_next,
    } = one;
    let sign = is_next.then(|| icon("arrow-right", 13., look.warn));
    let offset = offset
        .map(|offset| format!("+{offset}"))
        .unwrap_or_default();
    frame
        .when(*is_next, |line| line.bg(c(look.warn).opacity(0.16)))
        .child(div().w(u(13.)).flex_none().children(sign))
        .child(text(format!("{address:x}"), 12.5, look.hint).flex_none())
        .child(text(offset, 12.5, look.hint).w(u(48.)).flex_none())
        .child(
            text(name.clone(), 12.5, look.accent)
                .id(ElementId::from(format!("name-{address}")))
                .w(u(72.))
                .flex_none()
                .when_some(explain(name), |name, words| name.tooltip(hint(words))),
        )
        .child(text(parts.clone(), 12.5, look.fg).flex_none())
        .child(text(note.clone(), 12.5, look.muted).truncate())
        .into_any_element()
}

impl Render for MachineView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let debugger = self.debugger.read(cx);
        let picture = debugger.picture();
        let is_active = debugger.is_active();
        let function = picture.and_then(|picture| picture.frames.get(picture.frame));
        let function = function.map(|frame| frame.short_name().to_owned());
        if picture.is_some() && debugger.pictures() != self.seen {
            self.read(cx);
        }
        let problem = match &self.lines {
            _ if !is_active => Some(t("Start the program with Debug and let it stop somewhere.")),
            _ if function.is_none() => Some(t(
                "The program is running. It shows its machine code when it stops.",
            )),
            Some(Err(problem)) => Some(problem.as_str()),
            _ => None,
        };
        let content = match (problem, &self.lines) {
            (Some(problem), _) => div()
                .px(u(14.))
                .py(u(10.))
                .child(paragraph(problem.to_owned(), 12.5, look.muted))
                .into_any_element(),
            (None, Some(Ok(lines))) => {
                let look = look.clone();
                let list = uniform_list(
                    "machine-code",
                    lines.len(),
                    cx.processor(move |this, range: Range<usize>, _, _| {
                        let lines = this.lines.as_ref().and_then(|lines| lines.as_ref().ok());
                        let lines = lines.and_then(|lines| lines.get(range));
                        let lines = lines.unwrap_or_default();
                        lines.iter().map(|line| render_line(line, &look)).collect()
                    }),
                );
                list.track_scroll(&self.scroll)
                    .size_full()
                    .into_any_element()
            }
            _ => div().into_any_element(),
        };
        let button = |sign: &str, command: Command| {
            command_button(sign, command, cx).when(function.is_none(), |button| button.opacity(0.4))
        };
        let name = text(function.clone().unwrap_or_default(), 12.5, look.fg)
            .font(look.code_font.clone())
            .truncate();
        column()
            .size_full()
            .child(
                row()
                    .flex_none()
                    .px(u(10.))
                    .py(u(6.))
                    .gap(u(4.))
                    .child(button("redo-dot", Command::StepInstruction))
                    .child(button("arrow-down-to-dot", Command::StepIntoInstruction))
                    .child(div().w(u(6.)))
                    .child(name),
            )
            .child(div().flex_1().min_h_0().child(content))
    }
}
