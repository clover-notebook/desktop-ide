//! The machine code of a file beside its text. Each instruction has the color of the line
//! that it comes from. What starts it is in `workbench/assembly.rs`.

use std::collections::HashMap;
use std::fmt::Write;
use std::ops::Range;
use std::path::PathBuf;

use clover_assembly::{Function, Line, explain};
use clover_settings::themes::Color;
use clover_toolchain::options::Optimization;
use clover_words::{plural, t};
use gpui_kit::{prelude::*, *};

use crate::code::assembly::Assembled;
use crate::look::{Look, c, look, u};
use crate::notebook::cell_of;
use crate::widgets::{Reachable, code_row, column, hint, icon, icon_button, paragraph, row, text};

const LINE_HEIGHT: f32 = 22.;

pub enum AssemblyEvent {
    /// A line of a file or cell, counted from 0.
    Open(PathBuf, u32),
    /// The code is needed again, because the choices changed.
    Ask,
}

type Place = (PathBuf, u32);

enum Row {
    /// Its number in `Shown::functions`.
    Function(usize),
    /// The number of the function and of the line in it.
    Line(usize, usize),
    /// Functions of headers, which can be hundreds in C++.
    Others(usize),
}

struct Shown {
    functions: Vec<Function>,
    /// Where each line of the source is, for people.
    places: HashMap<u32, Place>,
    /// Lines beside each other never have the same color.
    colors: HashMap<u32, usize>,
    rows: Vec<Row>,
}

#[derive(Default)]
pub struct AssemblyPage {
    file: Option<PathBuf>,
    shown: Option<Shown>,
    /// Why the text of now has no code. What is shown is from before.
    problem: Option<String>,
    is_asking: bool,
    speed: Option<Optimization>,
    /// Whether the functions of headers are open.
    has_others: bool,
    cursor: Option<Place>,
    pointed: Option<u32>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<AssemblyEvent> for AssemblyPage {}

impl AssemblyPage {
    pub fn speed(&self) -> Option<Optimization> {
        self.speed
    }

    pub fn name(&self) -> String {
        let name = self.file.as_deref().and_then(|file| file.file_name());
        name.map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The code of this file comes soon.
    pub fn look_at(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        if self.file.as_ref() != Some(&file) {
            self.file = Some(file);
            self.shown = None;
            self.problem = None;
            self.cursor = None;
            self.has_others = false;
        }
        self.is_asking = true;
        cx.notify();
    }

    pub fn show(&mut self, code: Assembled, cx: &mut Context<Self>) {
        let is_first = self.shown.is_none();
        let sources = code.functions.iter().flat_map(|function| &function.lines);
        let mut sources: Vec<_> = sources.filter_map(source_of).collect();
        sources.sort_unstable();
        sources.dedup();
        let places = sources
            .iter()
            .filter_map(|&line| Some((line, code.place(line)?)));
        self.shown = Some(Shown {
            places: places.collect(),
            colors: sources.iter().copied().zip(0..).collect(),
            rows: rows(&code.functions, self.has_others),
            functions: code.functions,
        });
        self.is_asking = false;
        self.problem = None;
        self.pointed = None;
        if is_first {
            self.show_cursor();
        }
        cx.notify();
    }

    pub fn fail(&mut self, problem: String, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        self.is_asking = false;
        cx.notify();
    }

    /// The code of the line with the cursor stands out.
    pub fn follow(&mut self, cursor: Option<Place>, cx: &mut Context<Self>) {
        // While the page itself is used, there may be no cursor.
        if cursor.is_some() && self.cursor != cursor {
            self.cursor = cursor;
            self.show_cursor();
            cx.notify();
        }
    }

    fn show_cursor(&self) {
        let (Some(shown), Some(cursor)) = (&self.shown, &self.cursor) else {
            return;
        };
        let is_it = |row: &Row| {
            let source = shown.line(row).and_then(source_of);
            source.and_then(|line| shown.places.get(&line)) == Some(cursor)
        };
        if let Some(at) = shown.rows.iter().position(is_it) {
            // It only moves when it isn't seen.
            self.scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
    }

    fn choose(&mut self, speed: Option<Optimization>, cx: &mut Context<Self>) {
        if self.speed != speed {
            self.speed = speed;
            cx.emit(AssemblyEvent::Ask);
            cx.notify();
        }
    }

    fn turn_others(&mut self, cx: &mut Context<Self>) {
        self.has_others = !self.has_others;
        if let Some(shown) = &mut self.shown {
            shown.rows = rows(&shown.functions, self.has_others);
        }
        cx.notify();
    }

    fn open(&self, source: Option<u32>, cx: &mut Context<Self>) {
        let shown = self.shown.as_ref().zip(source);
        if let Some((path, line)) = shown.and_then(|(shown, line)| shown.places.get(&line)) {
            cx.emit(AssemblyEvent::Open(path.clone(), *line));
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if let Some(shown) = &self.shown {
            let own = shown.functions.iter();
            let own = own.filter(|it| self.has_others || it.source.is_some());
            let words = as_text(own);
            cx.write_to_clipboard(ClipboardItem::new_string(words));
        }
    }

    fn render_row(&self, at: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let shown = self.shown.as_ref()?;
        let row_at = shown.rows.get(at)?;
        // Machine code is read from the left in every language.
        let frame = code_row()
            .id(("assembly", at))
            .h(u(LINE_HEIGHT))
            .w_full()
            .overflow_hidden();
        let line = match row_at {
            Row::Others(count) => {
                let sign = match self.has_others {
                    true => "chevron-down",
                    false => "chevron-right",
                };
                let words = plural(
                    *count,
                    "{count} function from headers",
                    "{count} functions from headers",
                    &[],
                );
                let hover = c(look.hover);
                return Some(
                    frame
                        .px(u(12.))
                        .gap(u(6.))
                        .role(Role::Button)
                        .reachable(cx)
                        .aria_label(words.clone())
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(|this, _, _, cx| this.turn_others(cx)))
                        .child(icon(sign, 13., look.muted))
                        .child(text(words, 12.5, look.soft))
                        .into_any_element(),
                );
            }
            Row::Function(number) => {
                let function = &shown.functions[*number];
                let source = function.source;
                let count = function.count();
                let count = plural(count, "{count} instruction", "{count} instructions", &[]);
                return Some(
                    frame
                        .px(u(12.))
                        .gap(u(12.))
                        .bg(c(look.side))
                        .role(Role::Button)
                        .on_click(cx.listener(move |this, _, _, cx| this.open(source, cx)))
                        .child(
                            text(function.name.clone(), 12.5, look.func)
                                .font(look.code_font.clone())
                                .truncate(),
                        )
                        .child(div().flex_1())
                        .child(text(count, 11.5, look.hint).flex_none())
                        .into_any_element(),
                );
            }
            row @ Row::Line(..) => shown.line(row)?,
        };
        let frame = frame.font(look.code_font.clone());
        let Line::Instruction {
            name,
            parts,
            note,
            source,
        } = line
        else {
            let Line::Label { number, is_loop } = line else {
                return None;
            };
            let words = is_loop.then(|| t("loop"));
            return Some(
                frame
                    .px(u(28.))
                    .gap(u(10.))
                    .child(text(format!("L{number}:"), 12.5, look.keyword))
                    .children(words.map(|words| text(words, 11.5, look.hint)))
                    .into_any_element(),
            );
        };
        let source = *source;
        let color = source.and_then(|line| shown.colors.get(&line));
        let color = color.map(|&index| color_of(index, &look));
        let place = source.and_then(|line| shown.places.get(&line));
        let is_at_cursor = place.is_some() && place == self.cursor.as_ref();
        let is_pointed = source.is_some() && source == self.pointed;
        let strength = match (is_at_cursor, is_pointed) {
            (true, _) => 0.24,
            (_, true) => 0.13,
            _ => 0.,
        };
        let number = place.map(|(path, line)| match cell_of(path) {
            Some((_, cell)) => format!("{}:{}", cell + 1, line + 1),
            None => (line + 1).to_string(),
        });
        Some(
            frame
                .gap(u(10.))
                .pr(u(12.))
                .when_some(color, |line, color| line.bg(c(color).opacity(strength)))
                .on_hover(cx.listener(move |this, is_inside: &bool, _, cx| {
                    this.pointed = match *is_inside {
                        true => source,
                        false if this.pointed == source => None,
                        false => return,
                    };
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.open(source, cx)))
                .child(
                    div()
                        .w(u(3.))
                        .h_full()
                        .flex_none()
                        .when_some(color, |bar, color| bar.bg(c(color))),
                )
                .child(
                    text(number.unwrap_or_default(), 11.5, look.hint)
                        .w(u(34.))
                        .flex_none()
                        .text_right(),
                )
                .child(
                    text(name.clone(), 12.5, look.accent)
                        .id("name")
                        .w(u(76.))
                        .flex_none()
                        .when_some(explain(name), |name, words| name.tooltip(hint(words))),
                )
                .child(text(parts.clone(), 12.5, look.fg).flex_none())
                .child(text(note.clone(), 12.5, look.string).truncate())
                .into_any_element(),
        )
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let choices = [None]
            .into_iter()
            .chain(Optimization::ALL.iter().copied().map(Some));
        let choices = choices.enumerate().map(|(index, speed)| {
            let (words, about) = match speed {
                None => (t("As set"), t("As fast as the settings say")),
                Some(Optimization::None) => ("-O0", Optimization::None.label()),
                Some(Optimization::Some) => ("-O1", Optimization::Some.label()),
                Some(Optimization::Fast) => ("-O2", Optimization::Fast.label()),
                Some(Optimization::Fastest) => ("-O3", Optimization::Fastest.label()),
                Some(Optimization::Small) => ("-Os", Optimization::Small.label()),
            };
            let is_on = self.speed == speed;
            let hover = c(look.hover);
            row()
                .id(("speed", index))
                .h(u(26.))
                .px(u(8.))
                .flex_none()
                .rounded(u(6.))
                .role(Role::RadioButton)
                .reachable(cx)
                .aria_label(words)
                .tooltip(hint(about))
                .when(is_on, |choice| choice.bg(c(look.pick)))
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _, _, cx| this.choose(speed, cx)))
                .child(text(words, 12.5, if is_on { look.fg } else { look.muted }))
        });
        let choices: Vec<_> = choices.collect();
        let count = self.shown.as_ref().map(|shown| {
            let own = shown.functions.iter().filter(|it| it.source.is_some());
            let count: usize = own.map(Function::count).sum();
            plural(count, "{count} instruction", "{count} instructions", &[])
        });
        let copy = icon_button("copy-assembly", "copy", t("Copy all"), cx)
            .on_click(cx.listener(|this, _, _, cx| this.copy(cx)));
        row()
            .flex_none()
            .h(u(38.))
            .px(u(10.))
            .gap(u(2.))
            .border_b_1()
            .border_color(c(look.edge))
            .children(choices)
            .child(div().flex_1())
            .children(count.map(|count| {
                text(count, 12., look.hint)
                    .px(u(6.))
                    .truncate()
                    .when(self.is_asking, |count| count.opacity(0.5))
            }))
            .when(self.shown.is_some(), |bar| bar.child(copy))
    }
}

impl Shown {
    fn line(&self, row: &Row) -> Option<&Line> {
        match *row {
            Row::Line(function, line) => self.functions.get(function)?.lines.get(line),
            _ => None,
        }
    }
}

fn source_of(line: &Line) -> Option<u32> {
    match line {
        Line::Instruction { source, .. } => *source,
        Line::Label { .. } => None,
    }
}

/// Those of headers come last, which is how `clover_assembly` sorts them.
fn rows(functions: &[Function], has_others: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let others = functions.iter().filter(|it| it.source.is_none()).count();
    let mut is_other = false;
    for (number, function) in functions.iter().enumerate() {
        if function.source.is_none() && !is_other {
            is_other = true;
            rows.push(Row::Others(others));
            if !has_others {
                break;
            }
        }
        rows.push(Row::Function(number));
        rows.extend((0..function.lines.len()).map(|line| Row::Line(number, line)));
    }
    rows
}

fn as_text<'a>(functions: impl Iterator<Item = &'a Function>) -> String {
    let mut words = String::new();
    for function in functions {
        if !words.is_empty() {
            words.push('\n');
        }
        let _ = writeln!(words, "{}:", function.name);
        for line in &function.lines {
            match line {
                Line::Label { number, .. } => {
                    let _ = writeln!(words, "L{number}:");
                }
                Line::Instruction {
                    name, parts, note, ..
                } => {
                    let line = format!("    {name:<8}{parts}");
                    words.push_str(line.trim_end());
                    if !note.is_empty() {
                        let _ = write!(words, "  ; {note}");
                    }
                    words.push('\n');
                }
            }
        }
    }
    words
}

fn color_of(index: usize, look: &Look) -> Color {
    let colors = [
        look.func,
        look.number,
        look.string,
        look.keyword,
        look.type_,
        look.accent,
    ];
    colors[index % colors.len()]
}

impl Render for AssemblyPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let say = |words: String, color: Color| {
            div()
                .px(u(14.))
                .py(u(10.))
                .flex_none()
                .child(paragraph(words, 12.5, color))
        };
        let problem = self.problem.clone().map(|problem| {
            say(problem, look.warn)
                .border_b_1()
                .border_color(c(look.edge))
        });
        let content = match &self.shown {
            Some(shown) if shown.rows.is_empty() => say(
                t("Nothing in this file becomes machine code. Only functions with a body do.")
                    .to_owned(),
                look.muted,
            )
            .into_any_element(),
            Some(shown) => uniform_list(
                "assembly",
                shown.rows.len(),
                cx.processor(|this, range: Range<usize>, _, cx| {
                    range.filter_map(|at| this.render_row(at, cx)).collect()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element(),
            None if self.file.is_none() => say(
                t("Open a file with C or C++ to see its machine code.").to_owned(),
                look.muted,
            )
            .into_any_element(),
            None => div().into_any_element(),
        };
        column()
            .size_full()
            .child(self.render_bar(cx))
            .children(problem)
            .child(div().flex_1().min_h_0().child(content))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn function(name: &str, source: Option<u32>) -> Function {
        Function {
            name: name.to_owned(),
            lines: vec![
                Line::Label {
                    number: 1,
                    is_loop: true,
                },
                Line::Instruction {
                    name: "lea".to_owned(),
                    parts: "rdi, [rip + str]".to_owned(),
                    note: "\"Hello\"".to_owned(),
                    source,
                },
                Line::Instruction {
                    name: "ret".to_owned(),
                    parts: String::new(),
                    note: String::new(),
                    source,
                },
            ],
            source,
        }
    }

    #[test]
    fn functions_of_headers_wait_at_the_end() {
        let all = [
            function("main", Some(3)),
            function("max", None),
            function("min", None),
        ];
        let closed = rows(&all, false);
        assert_eq!(closed.len(), 5);
        assert!(matches!(closed[4], Row::Others(2)));
        assert_eq!(rows(&all, true).len(), 13);
        assert_eq!(rows(&all[..1], false).len(), 4);
    }

    #[test]
    fn copies_a_text_that_people_can_read() {
        let all = [function("main", Some(3)), function("f(int)", Some(9))];
        let one = "L1:\n    lea     rdi, [rip + str]  ; \"Hello\"\n    ret\n";
        assert_eq!(as_text(all.iter()), format!("main:\n{one}\nf(int):\n{one}"));
    }
}
