//! One function alone: fields for what it takes, what it answers, and a curve of the answers
//! for many values. A hand on the curve moves the value. What builds the program for it is
//! in `workbench/trying.rs`.

mod asking;
mod axis;
mod picture;
mod words;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use clover_cells::drawing::pretty;
use clover_tryout::{Answer, End, Function, Given, Leaf, Result, Shape};
use clover_words::t;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u, zoom};
use crate::sides::Sides;
use crate::widgets::{Reachable, code_row, column, icon, icon_button, row, text};
pub use asking::Ready;
use asking::{Along, Curve, Question, Sessions, Shown, drawn};
use axis::{Axis, Range};
use picture::{Picture, SPACE, heights};
use words::{inside, last, read, shown, words};

const HEIGHT: f32 = 170.;
/// An answer with more letters than this is written smaller.
const SHORT: usize = 34;
/// More parts of an answer than this are only in its first line.
const MOST_PARTS: usize = 24;

pub enum TryEvent {
    Close,
}

struct Number {
    axis: Axis,
    slider: Entity<SliderState>,
}

struct Field {
    leaf: Leaf,
    /// `false` and `true`, or the names of an enum. The value is the place in this list.
    names: Rc<Vec<String>>,
    input: Entity<InputState>,
    /// What was read from the input when it could be read last.
    given: Given,
    is_wrong: bool,
    number: Option<Number>,
    _changes: Vec<Subscription>,
}

impl Field {
    fn value(&self) -> f64 {
        match &self.given {
            Given::Number(number) => number.parse().unwrap_or(0.),
            _ => 0.,
        }
    }

    fn can_be_along(&self) -> bool {
        self.number.is_some() || self.names.len() > 1
    }

    fn along(&self, field: usize) -> Option<Along> {
        let (range, values, is_real, has_step) = match &self.number {
            Some(Number { axis, .. }) => (
                axis.range,
                axis.values(),
                axis.is_real(),
                axis.step.is_some(),
            ),
            None => {
                let places = 0..self.names.len();
                let range = Range {
                    low: 0.,
                    high: self.names.len() as f64 - 1.,
                };
                (range, places.map(|it| it as f64).collect(), false, false)
            }
        };
        (!values.is_empty() && range.size() > 0.).then_some(Along {
            field,
            range,
            values,
            is_real,
            has_step,
        })
    }

    /// The value at this place of the curve or the slider.
    fn at(&self, share: f64) -> String {
        match &self.number {
            Some(Number { axis, .. }) => words(axis.at(share), axis.is_real()),
            None => {
                let last = self.names.len().saturating_sub(1);
                words(share.clamp(0., 1.) * last as f64, false)
            }
        }
    }

    fn move_slider(&self, window: &mut Window, cx: &mut App) {
        if let Some(Number { axis, slider }) = &self.number {
            let share = axis.range.share(self.value());
            slider.update(cx, |slider, cx| slider.set_value(share, window, cx));
        }
    }

    fn written(&self, given: &Given) -> String {
        match given {
            Given::Number(number) => {
                let place = number.parse::<usize>().ok();
                let name = place.and_then(|place| self.names.get(place));
                name.unwrap_or(number).clone()
            }
            Given::Text(words) => format!("\"{words}\""),
            Given::List(values) => format!("{{{}}}", values.join(", ")),
        }
    }
}

/// Where the curve starts and ends, and its step.
struct Ends {
    inputs: [Entity<InputState>; 3],
    /// What we wrote there ourselves, so that it isn't taken for someone's wish.
    written: [String; 3],
    is_wrong: [bool; 3],
    _changes: Vec<Subscription>,
}

pub struct TryPanel {
    title: String,
    function: Option<Function>,
    fields: Vec<Field>,
    /// The field of the curve.
    swept: Option<usize>,
    /// The part of the answer that the curve shows, if someone chose one.
    part: Option<String>,
    ends: Option<Ends>,
    ready: Option<Ready>,
    sessions: Arc<Mutex<Sessions>>,
    is_building: bool,
    problem: Option<String>,
    shown: Shown,
    /// The curve before the last change of the code.
    before: Option<Curve>,
    wants_more: bool,
    asking: Option<Task<()>>,
    is_dragging: bool,
    /// Where the curve is in the window.
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl EventEmitter<TryEvent> for TryPanel {}

impl TryPanel {
    pub fn new() -> Self {
        Self {
            title: String::new(),
            function: None,
            fields: Vec::new(),
            swept: None,
            part: None,
            ends: None,
            ready: None,
            sessions: Arc::default(),
            is_building: false,
            problem: None,
            shown: Shown::default(),
            before: None,
            wants_more: false,
            asking: None,
            is_dragging: false,
            bounds: Rc::default(),
        }
    }

    /// Before anyone knows what the function takes.
    pub fn open(&mut self, full_name: &str, cx: &mut Context<Self>) {
        self.problem = None;
        full_name.clone_into(&mut self.title);
        cx.notify();
    }

    /// Shows this function from now on. What someone typed stays for fields that stay.
    pub fn show(&mut self, function: Function, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        if self.function.as_ref() == Some(&function) {
            return cx.notify();
        }
        if self.ends.is_none() {
            self.ends = Some(Self::ends(window, cx));
        }
        let mut known = std::mem::take(&mut self.fields);
        self.fields = (0..function.leaves.len())
            .map(|index| {
                let leaf = &function.leaves[index];
                let same = |it: &Field| it.leaf.name == leaf.name && it.leaf.shape == leaf.shape;
                let Some(at) = known.iter().position(same) else {
                    return Self::field(&function, index, window, cx);
                };
                let mut field = known.remove(at);
                let value = field.value();
                if let Some(Number { axis, .. }) = &mut field.number
                    && axis.compared != leaf.compared
                {
                    axis.compared.clone_from(&leaf.compared);
                    if axis.is_automatic() {
                        axis.reset(value);
                    }
                    field.move_slider(window, cx);
                }
                field.leaf = leaf.clone();
                field
            })
            .collect();
        let can_be = |at: &usize| self.fields.get(*at).is_some_and(Field::can_be_along);
        if self.swept.is_none_or(|at| !can_be(&at)) {
            let is_number = |at: &usize| self.fields[*at].number.is_some();
            let mut all = 0..self.fields.len();
            self.swept = all.clone().find(is_number).or_else(|| all.find(can_be));
        }
        self.function = Some(function);
        self.write_ends(None, window, cx);
        cx.notify();
    }

    fn field(
        function: &Function,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Field {
        let leaf = function.leaves[index].clone();
        let beginning = function.beginning(index);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(beginning.clone()));
        let name = leaf.name.clone();
        let mut changes = vec![cx.subscribe_in(&input, window, {
            let name = name.clone();
            move |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read_field(&name, window, cx);
                }
            }
        })];
        let given = read(&leaf.shape, &beginning).unwrap_or(Given::Number("0".into()));
        let value = match &given {
            Given::Number(number) => number.parse().unwrap_or(0.),
            _ => 0.,
        };
        let number = Axis::new(&leaf.shape, &leaf.compared, value).map(|axis| {
            let share = axis.range.share(value);
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(1.)
                    .step(0.0005)
                    .default_value(share)
            });
            changes.push(cx.subscribe_in(&slider, window, {
                let name = name.clone();
                move |this, _, event, window, cx| {
                    if let SliderEvent::Change(value) = event {
                        this.slide(&name, value.end().into(), window, cx);
                    }
                }
            }));
            Number { axis, slider }
        });
        let names = match &leaf.shape {
            Shape::Truth { .. } => vec!["false".into(), "true".into()],
            Shape::Choice { names, .. } => names.iter().map(|it| last(it).to_owned()).collect(),
            _ => Vec::new(),
        };
        Field {
            leaf,
            names: names.into(),
            input,
            given,
            is_wrong: false,
            number,
            _changes: changes,
        }
    }

    fn ends(window: &mut Window, cx: &mut Context<Self>) -> Ends {
        let inputs =
            [(); 3].map(|()| cx.new(|cx| InputState::new(window, cx).placeholder(t("auto"))));
        let changes = (0..3).map(|which| {
            cx.subscribe_in(&inputs[which], window, move |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read_ends(which, window, cx);
                }
            })
        });
        Ends {
            _changes: changes.collect(),
            inputs,
            written: Default::default(),
            is_wrong: [false; 3],
        }
    }

    /// Writes what the x-axis has now, but not where someone writes.
    fn write_ends(&mut self, except: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.swept.and_then(|at| self.fields.get(at));
        let axis = field.and_then(|it| it.number.as_ref()).map(|it| &it.axis);
        let (Some(axis), Some(ends)) = (axis, &mut self.ends) else {
            return;
        };
        let words = |value| words(value, axis.is_real());
        let step = axis.step.map_or(String::new(), words);
        let values = [words(axis.range.low), words(axis.range.high), step];
        for (which, value) in values.into_iter().enumerate() {
            if except == Some(which) {
                continue;
            }
            ends.is_wrong[which] = false;
            ends.written[which].clone_from(&value);
            ends.inputs[which].update(cx, |input, cx| {
                if input.value() != value {
                    input.set_value(value, window, cx);
                }
            });
        }
    }

    /// Someone typed where the curve starts, where it ends or its step.
    fn read_ends(&mut self, which: usize, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.swept.and_then(|at| self.fields.get_mut(at));
        let (Some(field), Some(ends)) = (field, &mut self.ends) else {
            return;
        };
        let Some(Number { axis, .. }) = &mut field.number else {
            return;
        };
        let read = |which: usize| ends.inputs[which].read(cx).value().trim().to_owned();
        let typed = read(which);
        if typed == ends.written[which] {
            return;
        }
        ends.written[which].clear();
        let is_right = if which == 2 {
            match typed.is_empty() {
                true => axis.choose_step(None),
                false => typed.parse().is_ok_and(|it| axis.choose_step(Some(it))),
            }
        } else {
            // Both, because the other one may only be right together with this one.
            let ends = (read(0).parse(), read(1).parse());
            matches!(ends, (Ok(low), Ok(high)) if axis.choose(low, high))
        };
        let (from, to) = if which == 2 { (2, 3) } else { (0, 2) };
        ends.is_wrong[from..to].fill(false);
        ends.is_wrong[which] = !is_right;
        if is_right {
            field.move_slider(window, cx);
            self.before = None;
            self.ask(cx);
        }
        cx.notify();
    }

    fn reset_ends(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.swept.and_then(|at| self.fields.get_mut(at)) else {
            return;
        };
        let value = field.value();
        if let Some(Number { axis, .. }) = &mut field.number {
            axis.reset(value);
        }
        field.move_slider(window, cx);
        self.before = None;
        self.write_ends(None, window, cx);
        self.ask(cx);
    }

    /// From now on, this field is along the curve.
    fn sweep(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.swept != Some(index) {
            self.swept = Some(index);
            self.before = None;
            self.write_ends(None, window, cx);
        }
    }

    /// Someone typed in a field.
    fn read_field(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.fields.iter().position(|it| it.leaf.name == name) else {
            return;
        };
        let field = &mut self.fields[at];
        let given = read(&field.leaf.shape, &field.input.read(cx).value());
        field.is_wrong = given.is_none();
        let Some(given) = given.filter(|given| *given != field.given) else {
            return cx.notify();
        };
        field.given = given;
        let value = field.value();
        if let Some(Number { axis, .. }) = &mut field.number {
            axis.follow(value);
            field.move_slider(window, cx);
            self.sweep(at, window, cx);
            self.write_ends(None, window, cx);
        }
        self.ask(cx);
    }

    /// Someone moved a slider or the curve, to this share of its range.
    fn slide(&mut self, name: &str, share: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.fields.iter().position(|it| it.leaf.name == name) else {
            return;
        };
        let words = self.fields[at].at(share);
        self.give(at, words, window, cx);
    }

    fn give(&mut self, at: usize, words: String, window: &mut Window, cx: &mut Context<Self>) {
        let field = &mut self.fields[at];
        let given = Given::Number(words.clone());
        if given == field.given {
            return;
        }
        field.given = given;
        field.is_wrong = false;
        field
            .input
            .update(cx, |input, cx| input.set_value(words, window, cx));
        if self.fields[at].can_be_along() {
            self.sweep(at, window, cx);
        }
        self.ask(cx);
    }

    /// Shows more or less around this place.
    fn zoom(&mut self, share: f64, factor: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.swept.and_then(|at| self.fields.get_mut(at)) else {
            return;
        };
        let Some(Number { axis, .. }) = &mut field.number else {
            return;
        };
        axis.zoom(share, factor);
        field.move_slider(window, cx);
        self.before = None;
        self.write_ends(None, window, cx);
        self.ask(cx);
    }

    pub fn start_building(&mut self, cx: &mut Context<Self>) {
        self.is_building = true;
        cx.notify();
    }

    /// The code doesn't work as it is now. The last answers stay, but faded.
    pub fn fail(&mut self, problem: String, cx: &mut Context<Self>) {
        self.is_building = false;
        self.problem = Some(problem);
        cx.notify();
    }

    /// The function as the code has it now can be asked.
    pub fn use_program(&mut self, ready: Ready, cx: &mut Context<Self>) {
        self.is_building = false;
        self.problem = None;
        self.ready = Some(ready);
        self.before = self.shown.curve.clone();
        // A program that hangs in a call ends once that call is over, in the background.
        self.sessions = Arc::default();
        self.ask(cx);
    }

    pub fn close(&mut self) {
        *self = Self::new();
    }

    /// What is on show is out of date. One question runs at a time, and the next has the
    /// values of that moment.
    fn ask(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.wants_more = true;
        if self.asking.is_some() {
            return;
        }
        self.asking = Some(cx.spawn(async move |this, cx| {
            loop {
                let question = this.update(cx, |this, _| this.question());
                let Ok(Some(question)) = question else { break };
                let work = cx
                    .background_executor()
                    .spawn(async move { question.ask() });
                let shown = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.shown = shown;
                    cx.notify();
                });
            }
            let _ = this.update(cx, |this, _| this.asking = None);
        }));
    }

    fn question(&mut self) -> Option<Question> {
        if !std::mem::take(&mut self.wants_more) {
            return None;
        }
        let field = self.swept.filter(|at| *at < self.fields.len());
        Some(Question {
            ready: self.ready.clone()?,
            sessions: self.sessions.clone(),
            given: self.fields.iter().map(|it| it.given.clone()).collect(),
            along: field.and_then(|at| self.fields[at].along(at)),
            part: self.part.clone(),
        })
    }

    /// The value that the answer on show belongs to.
    fn asked(&self, index: usize) -> Option<&Given> {
        let typed = self.fields.get(index).map(|it| &it.given);
        self.shown.given.get(index).or(typed)
    }

    /// The call as code, such as `distance({1, 2}, {3, 4})`.
    fn call(&self, function: &Function) -> String {
        fn value(shape: &Shape, leaves: &mut impl Iterator<Item = String>) -> String {
            match shape {
                Shape::Structure {
                    parts, is_pointer, ..
                } => {
                    let parts: Vec<_> = parts.iter().map(|it| value(&it.1, leaves)).collect();
                    let sign = if *is_pointer { "&" } else { "" };
                    format!("{sign}{{{}}}", parts.join(", "))
                }
                _ => leaves.next().unwrap_or_default(),
            }
        }
        let written = |(index, field): (usize, &Field)| Some(field.written(self.asked(index)?));
        let mut leaves = self.fields.iter().enumerate().filter_map(written);
        let given = function.parameters.iter();
        let given: Vec<_> = given.map(|it| value(&it.shape, &mut leaves)).collect();
        format!("{}({})", function.name, given.join(", "))
    }

    fn render_answer(&self, look: &Look, cx: &mut Context<Self>) -> Div {
        let Some(function) = &self.function else {
            return div();
        };
        let mut parts = Vec::new();
        let (sign, answer, color) = match &self.shown.answer {
            None => ("", String::new(), look.muted),
            Some(Ok(answer)) => match &answer.result {
                Result::Nothing => ("", String::new(), look.accent),
                threw @ Result::Threw(_) => ("", shown(threw), look.warn),
                result => {
                    parts = result.parts();
                    parts.retain(|(name, _)| !name.is_empty());
                    ("=", shown(result), look.accent)
                }
            },
            Some(Err(End::Late)) => (
                "",
                t("It didn’t end after 3 seconds.").to_owned(),
                look.warn,
            ),
            Some(Err(End::Exited(code))) => (
                "",
                t!("It ended the program with exit code {code}.", code),
                look.warn,
            ),
            Some(Err(_)) => ("", t("It crashed with these values.").to_owned(), look.bad),
        };
        let lines = match &self.shown.answer {
            Some(Ok(answer)) => self.lines_after(function, answer),
            _ => Vec::new(),
        };
        let is_old = self.problem.is_some();
        let has_parts = !parts.is_empty() && parts.len() <= MOST_PARTS;
        let size = if sign.is_empty() { 14. } else { 19. };
        let parts = has_parts.then(|| self.render_parts(&parts, look, cx));
        column()
            .px(u(14.))
            .pb(u(10.))
            .gap(u(5.))
            .when(is_old, |it| it.opacity(0.45))
            .font(look.code_font.clone())
            .child(
                text(self.call(function), 12.5, look.soft)
                    .min_w_0()
                    .truncate(),
            )
            .when(!answer.is_empty() && !has_parts, |it| {
                let words = format!("{sign} {answer}").trim().to_owned();
                // Lists of structures are long.
                match words.chars().count() <= SHORT {
                    true => it.child(text(words, size, color).min_w_0().truncate()),
                    false => it.child(
                        text(words, 13., color)
                            .min_w_0()
                            .whitespace_normal()
                            .line_clamp(4),
                    ),
                }
            })
            .children(parts)
            .children(lines.into_iter().map(|(name, value)| {
                row()
                    .gap(u(8.))
                    .child(text(name, 12.5, look.muted).flex_none())
                    .child(text(value, 12.5, look.fg).min_w_0().truncate())
            }))
    }

    /// A line for each part of a structure. A click puts it on the curve.
    fn render_parts(
        &self,
        parts: &[(String, &Result)],
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let drawn = self.shown.curve.as_ref().map(|it| it.part.as_str());
        let lines = parts.iter().enumerate().map(|(index, (name, value))| {
            let is_drawn = drawn == Some(name.as_str());
            let can_be_drawn = value.number().is_some() && self.swept.is_some();
            let color = if is_drawn { look.accent } else { look.muted };
            let line = row()
                .id(("try-part", index))
                .gap(u(8.))
                .px(u(6.))
                .py(u(1.))
                .rounded(u(5.))
                .child(text(format!("{name} ="), 12.5, color).flex_none())
                .child(text(inside(value), 12.5, look.fg).min_w_0().truncate());
            if !can_be_drawn {
                return line;
            }
            let part = name.clone();
            let hover = c(look.hover);
            line.cursor_pointer()
                .role(Role::Button)
                .aria_selected(is_drawn)
                .when(is_drawn, |it| it.bg(c(look.hover)))
                .hover(move |it| it.bg(hover))
                .reachable(cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.part = Some(part.clone());
                    this.before = None;
                    this.ask(cx);
                }))
        });
        column()
            .id("try-parts")
            .mx(u(-6.))
            .max_h(u(132.))
            .overflow_y_scroll()
            .children(lines.collect::<Vec<_>>())
    }

    /// What else is different after the call.
    fn lines_after(&self, function: &Function, answer: &Answer) -> Vec<(String, String)> {
        let mut lines = Vec::new();
        for changed in &answer.changed {
            let name = &function.parameters[changed.index].name;
            let (before, after) = (changed.before.parts(), changed.after.parts());
            for ((part, before), (_, after)) in before.into_iter().zip(after) {
                if before != after {
                    let dot = if part.is_empty() { "" } else { "." };
                    lines.push((format!("{name}{dot}{part} →"), inside(after)));
                }
            }
        }
        let printed = answer.printed.trim_end().lines().take(4);
        let printed = printed.map(|line| (t("prints").to_owned(), line.to_owned()));
        lines.extend(printed);
        lines
    }

    fn render_field(&self, index: usize, look: &Look, cx: &mut Context<Self>) -> Div {
        let field = &self.fields[index];
        let is_swept = self.swept == Some(index) && self.shown.curve.is_some();
        let color = if is_swept { look.accent } else { look.soft };
        let edge = if field.is_wrong { look.bad } else { look.line };
        let has_long_names = self.fields.iter().any(|it| it.leaf.name.len() > 11);
        let name = text(field.leaf.name.clone(), 12.5, color)
            .font(look.code_font.clone())
            .w(u(if has_long_names { 128. } else { 88. }))
            .flex_none()
            .truncate()
            .id(("try-name", index))
            .when(field.can_be_along(), |it| {
                it.cursor_pointer()
                    .rounded(u(4.))
                    .role(Role::Button)
                    .aria_label(t!("Show {name} along the x-axis", name = field.leaf.name))
                    .aria_selected(is_swept)
                    .tooltip(crate::widgets::hint(t("Show it along the x-axis")))
                    .reachable(cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.sweep(index, window, cx);
                        this.ask(cx);
                    }))
            });
        let line = row().px(u(14.)).gap(u(10.)).min_h(u(28.)).child(name);
        let input = || Self::boxed(&field.input, &field.leaf.name, edge, look);
        match (&field.number, &field.leaf.shape) {
            (Some(number), _) => line
                .child(
                    Slider::new(&number.slider)
                        .accessibility_label(field.leaf.name.clone())
                        .flex_1(),
                )
                .child(input().w(u(96.)).flex_none()),
            (None, Shape::Truth { .. }) => {
                let is_on = field.value() != 0.;
                let word = field.names[usize::from(is_on)].clone();
                line.child(
                    Switch::new(("try-truth", index))
                        .accessibility_label(field.leaf.name.clone())
                        .checked(is_on)
                        .on_click(cx.listener(move |this, on: &bool, window, cx| {
                            this.give(index, u8::from(*on).to_string(), window, cx);
                        })),
                )
                .child(text(word, 12.5, look.muted).font(look.code_font.clone()))
            }
            (None, Shape::Choice { .. }) => {
                let now = field.value() as usize;
                let names = field.names.clone();
                let this = cx.entity().downgrade();
                let button = Button::new(("try-choice", index))
                    .outline()
                    .small()
                    .label(names.get(now).cloned().unwrap_or_default())
                    .dropdown_caret(true)
                    .font(look.code_font.clone())
                    .disabled(names.len() < 2)
                    .dropdown_menu(move |menu, _, _| {
                        let names = names.iter().enumerate();
                        names.fold(menu, |menu, (place, name)| {
                            let this = this.clone();
                            let line = crate::widgets::menu_item(name.clone());
                            menu.item(line.checked(place == now).on_click(move |_, window, cx| {
                                let _ = this.update(cx, |this, cx| {
                                    this.give(index, place.to_string(), window, cx);
                                });
                            }))
                        })
                    });
                line.child(button)
            }
            _ => line.child(input().flex_1().min_w_0()),
        }
    }

    fn boxed(
        input: &Entity<InputState>,
        label: &str,
        edge: clover_settings::themes::Color,
        look: &Look,
    ) -> Div {
        row()
            .h(u(28.))
            .rounded(u(7.))
            .bg(c(look.field))
            .border_1()
            .border_color(c(edge))
            .font(look.code_font.clone())
            .child(
                Input::new(input)
                    .aria_label(label.to_owned())
                    .appearance(false)
                    .flex_1()
                    .text_size(u(12.5)),
            )
    }

    /// The name of the x-axis, and where it starts and ends.
    fn render_ends(&self, field: &Field, look: &Look, cx: &mut Context<Self>) -> Div {
        let name = |color| {
            text(field.leaf.name.clone(), 12., color)
                .font(look.code_font.clone())
                .min_w_0()
                .truncate()
        };
        let (Some(Number { axis, .. }), Some(ends)) = (&field.number, &self.ends) else {
            let end = |name: Option<&String>| {
                text(name.cloned().unwrap_or_default(), 11.5, look.hint)
                    .font(look.code_font.clone())
            };
            return code_row()
                .justify_between()
                .child(end(field.names.first()))
                .child(name(look.muted))
                .child(end(field.names.last()));
        };
        let labels = [
            (t("From||a range"), t("Start of the x-axis")),
            (t("To||a range"), t("End of the x-axis")),
            (t("Step||a range"), t("Step of the x-axis")),
        ];
        let inputs = labels
            .into_iter()
            .enumerate()
            .map(|(which, (label, whole))| {
                let edge = if ends.is_wrong[which] {
                    look.bad
                } else {
                    look.line
                };
                row()
                    .gap(u(5.))
                    .child(text(label, 11.5, look.muted))
                    .child(Self::boxed(&ends.inputs[which], whole, edge, look).w(u(64.)))
            });
        let words = t("Automatic x-axis");
        let reset = (!axis.is_automatic()).then(|| {
            icon_button("try-reset", "rotate-ccw", words, cx)
                .on_click(cx.listener(|this, _, window, cx| this.reset_ends(window, cx)))
        });
        row()
            .gap(u(10.))
            .min_h(u(30.))
            .children(inputs)
            .child(div().flex_1())
            .children(reset)
            .child(name(look.accent))
    }

    fn render_curve(&self, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        let curve = self.shown.curve.clone()?;
        let field = self.fields.get(curve.field)?;
        let Given::Number(now) = self.asked(curve.field)? else {
            return None;
        };
        let now: f64 = now.parse().ok()?;
        let before = self.before.clone().filter(|before| {
            (before.field, before.low, before.high) == (curve.field, curve.low, curve.high)
                && (&before.part, &before.rows) == (&curve.part, &curve.rows)
        });
        let all = curve
            .points
            .iter()
            .chain(before.iter().flat_map(|it| &it.points));
        let answers: Vec<_> = all
            .filter_map(|(at, answer)| Some((*at, answer.filter(|it| it.is_finite())?)))
            .collect();
        let (low, high) = match curve.rows.len() {
            0 => heights(&answers, now, curve.high - curve.low)?,
            rows => (0., rows as f64 - 1.),
        };
        let (low, high) = match high - low {
            0. => (low - 1., high + 1.),
            _ => (low, high),
        };
        let answer = match &self.shown.answer {
            Some(Ok(answer)) => drawn(&answer.result, Some(&curve.part))
                .and_then(|(_, value)| value.number())
                .filter(|it| it.is_finite()),
            _ => None,
        };
        // Where each label is, from the top.
        let labels: Vec<(String, f32)> = match curve.rows.is_empty() {
            true => vec![(pretty(high), 4.), (pretty(low), HEIGHT - 20.)],
            false => {
                let rows = curve.rows.iter().enumerate().map(|(row, (_, name))| {
                    let share = (row as f64 - low) / (high - low);
                    let up = (HEIGHT - 2. * SPACE) * share as f32;
                    (name.clone(), HEIGHT - SPACE - up - 17.)
                });
                rows.collect()
            }
        };
        let name = field.leaf.name.clone();
        let (accent, faint, line) = (c(look.accent), c(look.muted), c(look.line));
        // The mark of the value is often at the start.
        let is_right = !curve.rows.is_empty() && now - curve.low < 0.2 * (curve.high - curve.low);
        let picture = Picture {
            curve,
            before,
            low,
            high,
            now: (now, answer),
            colors: [accent, faint, line],
        };
        let this = cx.entity();
        let dragging = self.is_dragging;
        let seen = self.bounds.clone();
        let canvas = canvas(
            move |bounds, window, _| {
                seen.set(bounds);
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |bounds, hitbox, window, cx| {
                picture.paint(bounds, window, zoom(cx));
                window.set_cursor_style(CursorStyle::ResizeLeftRight, &hitbox);
                let share = move |position: Point<Pixels>| {
                    f64::from((position.x - bounds.left()) / bounds.size.width).clamp(0., 1.)
                };
                let slide = {
                    let (this, name) = (this.clone(), name.clone());
                    move |position, window: &mut Window, cx: &mut App| {
                        this.update(cx, |this, cx| {
                            let number = this.fields.iter().find(|it| it.leaf.name == name);
                            let slider = number
                                .and_then(|it| it.number.as_ref())
                                .map(|number| number.slider.clone());
                            this.slide(&name, share(position), window, cx);
                            if let Some(slider) = slider {
                                slider.update(cx, |slider, cx| {
                                    slider.set_value(share(position) as f32, window, cx);
                                });
                            }
                        });
                    }
                };
                let (begun, first) = (this.clone(), slide.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let is_ours = phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && hitbox.is_hovered(window);
                    if is_ours {
                        begun.update(cx, |this, _| this.is_dragging = true);
                        first(event.position, window, cx);
                        cx.stop_propagation();
                    }
                });
                if !dragging {
                    return;
                }
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        slide(event.position, window, cx);
                        cx.stop_propagation();
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        this.update(cx, |this, cx| {
                            this.is_dragging = false;
                            cx.notify();
                        });
                    }
                });
            },
        );
        let labels = labels.into_iter().map(move |(words, top)| {
            text(words, 11., look.hint)
                .font(look.code_font.clone())
                .absolute()
                .map(|it| {
                    if is_right {
                        it.right(u(6.))
                    } else {
                        it.left(u(6.))
                    }
                })
                .top(u(top))
        });
        let is_old = self.problem.is_some();
        let ends = self.render_ends(field, look, cx);
        let is_coarser = field
            .number
            .as_ref()
            .is_some_and(|it| it.axis.step != it.axis.real_step());
        let note = is_coarser.then(|| {
            let words = t!(
                "The step is larger, because a curve has at most {count} values.",
                count = axis::MOST_POINTS
            );
            text(words, 11.5, look.warn).whitespace_normal()
        });
        let picture = div()
            .id("try-curve")
            .role(Role::Image)
            .aria_label(t("The answers for many values"))
            .relative()
            .h(u(HEIGHT))
            .rounded(u(9.))
            .bg(c(look.field))
            .border_1()
            .border_color(c(look.line))
            .overflow_hidden()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let far = f64::from(f32::from(event.delta.pixel_delta(px(20.)).y));
                let place = this.bounds.get();
                let share = (event.position.x - place.left()) / place.size.width.max(px(1.));
                this.zoom(share.into(), 0.995f64.powf(far), window, cx);
                cx.stop_propagation();
            }))
            .child(canvas.size_full())
            .children(labels);
        let whole = column()
            .px(u(14.))
            .pt(u(6.))
            .pb(u(12.))
            .gap(u(5.))
            .when(is_old, |it| it.opacity(0.45))
            // Whatever the language, numbers go up to the right.
            .child(picture)
            .child(ends)
            .children(note);
        Some(whole.into_any_element())
    }
}

impl Render for TryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let close = icon_button("close-try", "x", t("Close"), cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(TryEvent::Close)));
        let head = row()
            .h(u(38.))
            .ps(u(14.))
            .pe(u(6.))
            .gap(u(8.))
            .child(icon("flask-conical", 15., look.accent))
            .child(
                text(self.title.clone(), 13.5, look.fg)
                    .font(look.code_font.clone())
                    .min_w_0()
                    .truncate(),
            )
            .child(div().flex_1())
            .when(self.is_building, |it| {
                it.child(text(t("Building…"), 12., look.muted))
            })
            .child(close);
        let fields = (0..self.fields.len()).map(|index| self.render_field(index, &look, cx));
        let fields = column()
            .id("try-fields")
            .gap(u(6.))
            .max_h(u(240.))
            .overflow_y_scroll()
            .children(fields.collect::<Vec<_>>());
        let empty = self.function.as_ref().map(|it| it.empty.join(", "));
        let empty = empty.filter(|it| !it.is_empty()).map(|names| {
            text(t!("Begins empty: {names}", names), 12., look.muted)
                .px(u(14.))
                .whitespace_normal()
        });
        let fields = column().gap(u(6.)).pb(u(10.)).child(fields).children(empty);
        let curve = self.render_curve(&look, cx);
        let problem = self.problem.clone().map(|problem| {
            text(problem, 12.5, look.bad)
                .px(u(14.))
                .pb(u(10.))
                .whitespace_normal()
        });
        column()
            .id("try-function")
            .occlude()
            .w_full()
            .rounded(u(12.))
            .border_1()
            .border_color(c(look.line))
            .bg(c(look.panel))
            .shadow_lg()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(TryEvent::Close);
                    cx.stop_propagation();
                }
            }))
            .child(head)
            .child(self.render_answer(&look, cx))
            .child(fields)
            .children(problem)
            .children(curve)
    }
}
