//! The bytes of the stopped program, from a place that someone chose.

use std::ops::Range;

use clover_debug::memory::{Memory, address_of};
use clover_words::t;
use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use super::Debugger;
use crate::look::{Look, c, look, u};
use crate::spoken::spoken;
use crate::widgets::{column, icon_button, paragraph, row};

/// A page of the memory of most systems.
const COUNT: usize = 4096;
const IN_A_ROW: usize = 16;

pub struct MemoryView {
    debugger: Entity<Debugger>,
    input: Entity<InputState>,
    /// What someone wrote. It is worked out again at every stop.
    place: String,
    /// Where the arrows led from there.
    page: Option<u64>,
    memory: Option<Result<Memory, String>>,
    /// What was there at the stop before.
    before: Option<Memory>,
    /// The picture of the debugger that this belongs to.
    seen: u64,
    /// The stop of the program when it was read.
    stop: u64,
    reading: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _events: [Subscription; 2],
}

impl MemoryView {
    pub fn new(debugger: Entity<Debugger>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("A pointer, a variable or an address"))
        });
        let events = [
            cx.observe(&debugger, |_, _, cx| cx.notify()),
            cx.subscribe_in(&input, window, |this, input, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let place = input.read(cx).value().trim().to_owned();
                    this.go(place, None, cx);
                }
            }),
        ];
        Self {
            debugger,
            input,
            place: String::new(),
            page: None,
            memory: None,
            before: None,
            seen: 0,
            stop: 0,
            reading: None,
            scroll: UniformListScrollHandle::new(),
            _events: events,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn show(&mut self, place: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_value(place, window, cx));
        self.go(place.to_owned(), None, cx);
    }

    fn go(&mut self, place: String, page: Option<u64>, cx: &mut Context<Self>) {
        self.place = place;
        self.page = page;
        self.memory = None;
        self.before = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.read(cx);
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        self.reading = None;
        cx.notify();
        if self.place.is_empty() {
            return;
        }
        let place = self.page.map(|page| format!("{page:#x}"));
        let place = place.as_ref().unwrap_or(&self.place);
        let answer = self.debugger.update(cx, |debugger, cx| {
            self.seen = debugger.pictures();
            self.stop = debugger.stops();
            debugger.memory(place, COUNT, cx)
        });
        self.reading = answer.map(|answer| {
            cx.spawn(async move |this, cx| {
                let memory = answer.await;
                let _ = this.update(cx, |this, cx| {
                    this.memory = Some(memory);
                    cx.notify();
                });
            })
        });
    }

    fn turn(&mut self, forward: bool, cx: &mut Context<Self>) {
        let start = match (&self.memory, self.page) {
            (Some(Ok(memory)), _) => memory.start,
            // There is nothing, but one page back or further may be something.
            (_, Some(page)) => page,
            _ => return,
        };
        let page = match forward {
            true => start.saturating_add(COUNT as u64),
            false => start.saturating_sub(COUNT as u64),
        };
        self.go(self.place.clone(), Some(page), cx);
    }

    fn render_row(&self, index: usize, look: &Look) -> AnyElement {
        let Some(Ok(memory)) = &self.memory else {
            return div().into_any_element();
        };
        let first = index * IN_A_ROW;
        let bytes = &memory.bytes[first..memory.bytes.len().min(first + IN_A_ROW)];
        let start = memory.start + first as u64;
        let has_changed = |index: usize| {
            let before = self.before.as_ref();
            let before = before.and_then(|before| before.at(start + index as u64));
            before.is_some_and(|before| before != bytes[index])
        };
        let (line, marks) = line_of(start, bytes, has_changed);
        let marked = marks.into_iter().map(|(range, mark)| {
            let color = match mark {
                Mark::Quiet => look.hint,
                Mark::Changed => look.warn,
            };
            (range, HighlightStyle::color(c(color)))
        });
        div()
            .text_size(u(12.5))
            .text_color(c(look.fg))
            .h(u(20.))
            .px(u(14.))
            .font(look.code_font.clone())
            .whitespace_nowrap()
            .child(spoken(
                &line.clone().into(),
                StyledText::new(line).with_highlights(marked),
            ))
            .into_any_element()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    /// The address, and zeros, which are most of the memory.
    Quiet,
    Changed,
}

/// One row as text, and what is special in it.
fn line_of(
    start: u64,
    bytes: &[u8],
    has_changed: impl Fn(usize) -> bool,
) -> (String, Vec<(Range<usize>, Mark)>) {
    let mut line = format!("{start:012x} ");
    let mut marks = vec![(0..line.len(), Mark::Quiet)];
    let mark_of = |index: usize| match (has_changed(index), bytes[index]) {
        (true, _) => Some(Mark::Changed),
        (false, 0) => Some(Mark::Quiet),
        (false, _) => None,
    };
    for index in 0..IN_A_ROW {
        line += if index == IN_A_ROW / 2 { "  " } else { " " };
        let Some(byte) = bytes.get(index) else {
            line += "  ";
            continue;
        };
        let from = line.len();
        line += &format!("{byte:02x}");
        marks.extend(mark_of(index).map(|mark| (from..line.len(), mark)));
    }
    line += "   ";
    for (index, &byte) in bytes.iter().enumerate() {
        let from = line.len();
        let is_text = byte == b' ' || byte.is_ascii_graphic();
        line.push(if is_text { char::from(byte) } else { '·' });
        let mark = match mark_of(index) {
            None if !is_text => Some(Mark::Quiet),
            mark => mark,
        };
        marks.extend(mark.map(|mark| (from..line.len(), mark)));
    }
    (line, marks)
}

impl Render for MemoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let debugger = self.debugger.read(cx);
        let has_picture = debugger.picture().is_some();
        let is_active = debugger.is_active();
        if has_picture && debugger.pictures() != self.seen && !self.place.is_empty() {
            if debugger.stops() != self.stop
                && let Some(Ok(memory)) = &self.memory
            {
                self.before = Some(memory.clone());
            }
            self.read(cx);
        }
        let problem = match &self.memory {
            _ if !is_active => Some(t("Start the program with Debug and let it stop somewhere.")),
            _ if !has_picture => Some(t(
                "The program is running. It shows its memory when it stops.",
            )),
            _ if self.place.is_empty() => Some(t(
                "Write what to look at. In the list of variables, a button beside each one brings its memory here.",
            )),
            Some(Err(problem)) => Some(problem.as_str()),
            _ => None,
        };
        let content = match (problem, &self.memory) {
            (Some(problem), _) => div()
                .px(u(14.))
                .py(u(10.))
                .child(paragraph(problem.to_owned(), 12.5, look.muted))
                .into_any_element(),
            (None, Some(Ok(memory))) => {
                let count = memory.bytes.len().div_ceil(IN_A_ROW);
                let list = uniform_list(
                    "memory",
                    count,
                    cx.processor(move |this, range: Range<usize>, _, _| {
                        range.map(|index| this.render_row(index, &look)).collect()
                    }),
                );
                list.track_scroll(&self.scroll)
                    .size_full()
                    .into_any_element()
            }
            _ => div().into_any_element(),
        };
        let has_place = problem.is_none() || self.page.is_some();
        let button = |id: &'static str, sign: &str, words: &str, forward: bool| {
            icon_button(id, sign, words, cx)
                .when(!has_place, |button| button.opacity(0.4))
                .on_click(cx.listener(move |this, _, _, cx| this.turn(forward, cx)))
        };
        let code_font = crate::look::look(cx).code_font.clone();
        let input = Input::new(&self.input).small().font(code_font);
        column()
            .size_full()
            .child(
                row()
                    .flex_none()
                    .px(u(10.))
                    .py(u(6.))
                    .gap(u(4.))
                    .child(div().w(u(320.)).child(input))
                    .child(button("earlier", "arrow-up", t("Before this"), false))
                    .child(button("later", "arrow-down", t("After this"), true)),
            )
            .child(div().flex_1().min_h_0().child(content))
    }
}

/// How to ask for the memory of a variable: where a pointer leads, or where the
/// variable itself is.
pub fn place_of(name: &str, kind: Option<&str>) -> String {
    let is_pointer = kind.is_some_and(|kind| kind.trim_end().ends_with('*'));
    match is_pointer || address_of(name).is_some() {
        true => name.to_owned(),
        false => format!("&{name}"),
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn writes_a_row() {
        let bytes = [b'H', b'i', 0, 0xff];
        let (line, marks) = line_of(0x7ffe_1000, &bytes, |index| index == 1);
        let gap = " ".repeat(12 * 3 + 1 + 3);
        assert_eq!(line, format!("00007ffe1000  48 69 00 ff{gap}Hi··"));
        let marked: Vec<_> = marks
            .iter()
            .map(|(range, mark)| (&line[range.clone()], *mark))
            .collect();
        assert_eq!(
            marked,
            [
                ("00007ffe1000 ", Mark::Quiet),
                ("69", Mark::Changed),
                ("00", Mark::Quiet),
                ("i", Mark::Changed),
                ("·", Mark::Quiet),
                ("·", Mark::Quiet),
            ]
        );
    }

    #[test]
    fn finds_the_place_of_a_variable() {
        assert_eq!(place_of("boats", Some("const Boat *")), "boats");
        assert_eq!(place_of("ship.speed", Some("double")), "&ship.speed");
    }
}
