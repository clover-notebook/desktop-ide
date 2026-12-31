//! One function alone: fields for what it takes, what it answers, and a curve of the answers
//! for many values. A hand on the curve moves the value. What builds the program for it is
//! in `workbench/trying.rs`.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clover_cells::drawing::pretty;
use clover_tryout::{Answer, Changed, End, Function, Given, Result, Session, Shape};
use clover_words::t;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u, zoom};
use crate::sides::Sides;
use crate::widgets::{column, icon, icon_button, row, text};

/// How many values a curve has at most.
const POINTS: usize = 161;
/// A function that needs longer for one answer isn't asked for a curve.
const TIME: Duration = Duration::from_secs(3);

/// The answer waits for the curve, so a slow function gets a part of it.
const TIME_OF_CURVE: Duration = Duration::from_millis(700);
/// A crash leaves a gap in the curve. After this many, nobody asks further.
const MOST_CRASHES: usize = 8;
const HEIGHT: f32 = 170.;

/// A program that was built for one function.
#[derive(Clone)]
pub struct Ready {
    pub start: Arc<dyn Fn() -> Command + Send + Sync>,
    /// Where it runs, so that it writes nothing into the project.
    pub folder: PathBuf,
}

pub enum TryEvent {
    Close,
}

struct Range {
    low: f64,
    high: f64,
}

struct Number {
    range: Range,
    is_real: bool,
    slider: Entity<SliderState>,
}

struct Field {
    name: String,
    shape: Shape,
    input: Entity<InputState>,
    /// What was read from the input when it could be read last.
    given: Given,
    is_wrong: bool,
    number: Option<Number>,
    _changes: Vec<Subscription>,
}

#[derive(Clone, Default)]
struct Curve {
    /// Which field changes along it.
    field: usize,
    low: f64,
    high: f64,
    is_real: bool,
    /// What the function answers for each value. Nothing where it crashed.
    points: Vec<(f64, Option<f64>)>,
}

#[derive(Clone, Default)]
struct Shown {
    /// What was asked. While someone drags, the fields are ahead of it.
    given: Vec<Given>,
    answer: Option<std::result::Result<Answer, End>>,
    curve: Option<Curve>,
}

pub struct TryPanel {
    function: Option<Function>,
    fields: Vec<Field>,
    /// The field of the curve.
    swept: Option<usize>,
    ready: Option<Ready>,
    session: Arc<Mutex<Option<Session>>>,
    is_building: bool,
    problem: Option<String>,
    shown: Shown,
    /// The curve before the last change of the code.
    before: Option<Curve>,
    wants_more: bool,
    asking: Option<Task<()>>,
    is_dragging: bool,
}

impl EventEmitter<TryEvent> for TryPanel {}

impl TryPanel {
    pub fn new() -> Self {
        Self {
            function: None,
            fields: Vec::new(),
            swept: None,
            ready: None,
            session: Arc::default(),
            is_building: false,
            problem: None,
            shown: Shown::default(),
            before: None,
            wants_more: false,
            asking: None,
            is_dragging: false,
        }
    }

    /// Shows this function from now on. What someone typed stays for fields that stay.
    pub fn show(&mut self, function: Function, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        if self.function.as_ref() == Some(&function) {
            return cx.notify();
        }
        let is_same = (self.function.as_ref()).is_some_and(|it| it.full_name == function.full_name);
        let mut known = match is_same {
            true => std::mem::take(&mut self.fields),
            false => {
                self.shown = Shown::default();
                self.before = None;
                self.swept = None;
                Vec::new()
            }
        };
        self.fields = (0..function.parameters.len())
            .map(|index| {
                let parameter = &function.parameters[index];
                let same = |it: &Field| it.name == parameter.name && it.shape == parameter.shape;
                match known.iter().position(same) {
                    Some(at) => known.remove(at),
                    None => Self::field(&function, index, window, cx),
                }
            })
            .collect();
        let is_number = |at: &usize| {
            let field = self.fields.get(*at);
            field.is_some_and(|field| field.number.is_some())
        };
        if self.swept.is_none_or(|at| !is_number(&at)) {
            self.swept = (0..self.fields.len()).find(is_number);
        }
        self.function = Some(function);
        cx.notify();
    }

    fn field(
        function: &Function,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Field {
        let parameter = &function.parameters[index];
        let beginning = function.beginning(index);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(beginning));
        let name = parameter.name.clone();
        let mut changes = vec![cx.subscribe_in(&input, window, {
            let name = name.clone();
            move |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read_field(&name, window, cx);
                }
            }
        })];
        let given = read(&parameter.shape, beginning).expect("we wrote it");
        let number = match (&parameter.shape, &given) {
            (Shape::Number { is_real, .. }, Given::Number(number)) => {
                let value = number.parse().unwrap_or(0.);
                let range = Range::around(value, *is_real);
                let share = range.share(value);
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
                Some(Number {
                    range,
                    is_real: *is_real,
                    slider,
                })
            }
            _ => None,
        };
        Field {
            name,
            shape: parameter.shape.clone(),
            input,
            given,
            is_wrong: false,
            number,
            _changes: changes,
        }
    }

    /// Someone typed in a field.
    fn read_field(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.fields.iter().position(|field| field.name == name) else {
            return;
        };
        let field = &mut self.fields[at];
        let given = read(&field.shape, &field.input.read(cx).value());
        field.is_wrong = given.is_none();
        let Some(given) = given.filter(|given| *given != field.given) else {
            return cx.notify();
        };
        if let (Some(number), Given::Number(value)) = (&mut field.number, &given) {
            let value = value.parse().unwrap_or(0.);
            if !(number.range.low..=number.range.high).contains(&value) {
                number.range = Range::around(value, number.is_real);
            }
            let share = number.range.share(value);
            number
                .slider
                .update(cx, |slider, cx| slider.set_value(share, window, cx));
            self.swept = Some(at);
        }
        field.given = given;
        self.ask(cx);
    }

    /// Someone moved a slider or the curve, to this share of its range.
    fn slide(&mut self, name: &str, share: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.fields.iter().position(|field| field.name == name) else {
            return;
        };
        let field = &mut self.fields[at];
        let Some(number) = &field.number else { return };
        let words = number.words(number.range.low + share * number.range.size());
        let given = Given::Number(words.clone());
        if given == field.given {
            return;
        }
        self.swept = Some(at);
        field.given = given;
        field.is_wrong = false;
        field
            .input
            .update(cx, |input, cx| input.set_value(words, window, cx));
        self.ask(cx);
    }

    /// Shows more or less around the value.
    fn zoom(&mut self, factor: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.swept.and_then(|at| self.fields.get_mut(at)) else {
            return;
        };
        let (Some(number), Given::Number(value)) = (&mut field.number, &field.given) else {
            return;
        };
        let value: f64 = value.parse().unwrap_or(0.);
        number.range.zoom(value, factor, number.is_real);
        let share = number.range.share(value);
        number
            .slider
            .update(cx, |slider, cx| slider.set_value(share, window, cx));
        self.before = None;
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
        self.session = Arc::default();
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
        let ready = self.ready.clone()?;
        let field = self.swept.filter(|at| *at < self.fields.len());
        let along = field.and_then(|at| {
            let number = self.fields[at].number.as_ref()?;
            Some((at, number.values(), number.is_real))
        });
        Some(Question {
            ready,
            session: self.session.clone(),
            given: self
                .fields
                .iter()
                .map(|field| field.given.clone())
                .collect(),
            along,
        })
    }
}

struct Question {
    ready: Ready,
    session: Arc<Mutex<Option<Session>>>,
    given: Vec<Given>,
    along: Option<(usize, Vec<f64>, bool)>,
}

impl Question {
    fn ask(self) -> Shown {
        let mut session = self.session.lock().unwrap_or_else(|it| it.into_inner());
        let mut ask = |calls: &[Vec<Given>], time| {
            if session.is_none() {
                let command = (self.ready.start)();
                let started = Session::start(command, &self.ready.folder);
                // Linux refuses a file that was only just written now and then.
                let started = started.or_else(|_| {
                    std::thread::sleep(Duration::from_millis(60));
                    Session::start((self.ready.start)(), &self.ready.folder)
                });
                *session = started.ok();
            }
            let Some(running) = session.as_mut() else {
                return (Vec::new(), End::Stopped(None));
            };
            let (answers, end) = running.ask(calls, time);
            if end != End::Done {
                *session = None;
            }
            (answers, end)
        };
        let (mut answers, end) = ask(std::slice::from_ref(&self.given), TIME);
        let answer = match answers.pop() {
            Some(answer) => Ok(answer),
            None => Err(end),
        };
        let can_be_drawn = match &answer {
            Ok(answer) => answer.result.number().is_some(),
            // Others may work.
            Err(end) => *end != End::Late,
        };
        let along = self.along.filter(|_| can_be_drawn);
        let curve = along.map(|(field, values, is_real)| {
            let calls: Vec<_> = values
                .iter()
                .map(|value| {
                    let mut given = self.given.clone();
                    given[field] = Given::Number(words(*value, is_real));
                    given
                })
                .collect();
            let mut points = Vec::new();
            let mut crashes = 0;
            while points.len() < calls.len() {
                let (answers, end) = ask(&calls[points.len()..], TIME_OF_CURVE);
                points.extend(answers.iter().map(|answer| answer.result.number()));
                match end {
                    End::Done => {}
                    End::Stopped(_) if crashes < MOST_CRASHES => {
                        crashes += 1;
                        points.push(None);
                    }
                    _ => points.resize(calls.len(), None),
                }
            }
            Curve {
                field,
                low: values[0],
                high: *values.last().expect("there are always some"),
                is_real,
                points: values.into_iter().zip(points).collect(),
            }
        });
        Shown {
            given: self.given,
            answer: Some(answer),
            curve: curve.filter(|it| it.points.iter().any(|(_, answer)| answer.is_some())),
        }
    }
}

impl Range {
    fn around(value: f64, is_real: bool) -> Self {
        let far = value.abs();
        let (low, high) = match is_real {
            true if far <= 10. => (-10., 10.),
            true => (-2. * far, 2. * far),
            false if value >= 0. => (0., (2. * far).max(20.)),
            false => (-(2. * far).max(20.), (2. * far).max(20.)),
        };
        Self { low, high }
    }

    fn size(&self) -> f64 {
        self.high - self.low
    }

    fn share(&self, value: f64) -> f32 {
        ((value - self.low) / self.size()).clamp(0., 1.) as f32
    }

    /// The value stays where it is.
    fn zoom(&mut self, value: f64, factor: f64, is_real: bool) {
        let low = value - (value - self.low) * factor;
        let high = value + (self.high - value) * factor;
        let (low, high) = match is_real {
            true => (low, high),
            // One that never was below 0 may not take anything below it.
            false if self.low >= 0. => (low.round().max(0.), high.round()),
            false => (low.round(), high.round()),
        };
        let least = if is_real { 1e-6 } else { 4. };
        if (least..1e12).contains(&(high - low)) {
            *self = Self { low, high };
        }
    }
}

impl Number {
    fn words(&self, value: f64) -> String {
        // As many digits as a hand can choose.
        let step = 10f64.powf((self.range.size() / 1000.).log10().ceil());
        match self.is_real {
            true => words((value / step).round() * step, true),
            false => words(value, false),
        }
    }

    fn values(&self) -> Vec<f64> {
        let (low, size) = (self.range.low, self.range.size());
        let steps = match self.is_real {
            false if size < POINTS as f64 => size.round() as usize,
            _ => POINTS - 1,
        };
        let steps = steps.max(1);
        let value = |step: usize| low + size * step as f64 / steps as f64;
        let mut values: Vec<_> = (0..=steps)
            .map(value)
            .map(|it| if self.is_real { it } else { it.round() })
            .collect();
        values.dedup();
        values
    }
}

fn words(value: f64, is_real: bool) -> String {
    match is_real {
        // Without the last digits, which only come from the way there.
        true => {
            let short = format!("{value:.10}");
            let short = short.trim_end_matches('0').trim_end_matches('.');
            if short == "-0" { "0" } else { short }.to_owned()
        }
        false => format!("{:.0}", value.round()),
    }
}

/// What someone typed, if it fits.
fn read(shape: &Shape, written: &str) -> Option<Given> {
    let number = |word: &str| {
        let word = word.trim();
        let mut letters = word.trim_matches('\'').chars();
        if let (true, Some(letter), None) = (word.starts_with('\''), letters.next(), letters.next())
        {
            return Some(u32::from(letter).to_string());
        }
        let is_whole = word.parse::<i128>().is_ok();
        let is_real = word.parse::<f64>().is_ok();
        (is_whole || is_real).then(|| word.trim_start_matches('+').to_owned())
    };
    match shape {
        Shape::Number { .. } => number(written).map(Given::Number),
        Shape::Text { .. } => Some(Given::Text(written.to_owned())),
        Shape::List { .. } => {
            let words = written.split([',', ' ', ';']).filter(|it| !it.is_empty());
            words.map(number).collect::<Option<_>>().map(Given::List)
        }
    }
}

/// A result as code would have it.
fn shown(result: &Result) -> String {
    match result {
        Result::Nothing => String::new(),
        Result::Real(value) => real(*value),
        Result::Whole(value) => value.to_string(),
        Result::Truth(value) => value.to_string(),
        Result::Letter(value) if value.is_ascii_graphic() => {
            format!("'{}' ({value})", char::from(*value))
        }
        Result::Letter(value) => value.to_string(),
        Result::Text(words) => format!("\"{words}\""),
        Result::NullPointer => "NULL".into(),
        Result::List(values) => list(values),
        Result::Other => t("something that can’t be shown here").into(),
        Result::Threw(words) if words.is_empty() => t("It threw an exception.").into(),
        Result::Threw(words) => t!("It threw an exception: {words}", words),
    }
}

fn real(value: f64) -> String {
    let short = format!("{value:.6}");
    let size = value.abs();
    match size == 0. || (1e-4..1e12).contains(&size) {
        true => short.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => pretty(value),
    }
}

fn list(values: &[f64]) -> String {
    let each: Vec<_> = values.iter().map(|value| real(*value)).collect();
    format!("{{{}}}", each.join(", "))
}

impl TryPanel {
    /// The value that the answer on show belongs to.
    fn asked(&self, index: usize) -> Option<&Given> {
        let typed = self.fields.get(index).map(|it| &it.given);
        self.shown.given.get(index).or(typed)
    }

    fn render_answer(&self, look: &Look) -> Div {
        let Some(function) = &self.function else {
            return div();
        };
        let given = (0..self.fields.len()).filter_map(|index| self.asked(index));
        let given = given.map(|given| match given {
            Given::Number(number) => number.clone(),
            Given::Text(words) => format!("\"{words}\""),
            Given::List(values) => format!("{{{}}}", values.join(", ")),
        });
        let call = format!(
            "{}({})",
            function.name,
            given.collect::<Vec<_>>().join(", ")
        );
        let (sign, answer, color) = match &self.shown.answer {
            None => ("", String::new(), look.muted),
            Some(Ok(answer)) => match &answer.result {
                Result::Nothing => ("", String::new(), look.accent),
                threw @ Result::Threw(_) => ("", shown(threw), look.warn),
                result => ("=", shown(result), look.accent),
            },
            Some(Err(End::Late)) => (
                "",
                t("It didn’t end after 3 seconds.").to_owned(),
                look.warn,
            ),
            Some(Err(_)) => ("", t("It crashed with these values.").to_owned(), look.bad),
        };
        let lines = match &self.shown.answer {
            Some(Ok(answer)) => self.lines_after(answer),
            _ => Vec::new(),
        };
        let is_old = self.problem.is_some();
        let size = if sign.is_empty() { 14. } else { 19. };
        column()
            .px(u(14.))
            .pb(u(10.))
            .gap(u(5.))
            .when(is_old, |it| it.opacity(0.45))
            .font(look.code_font.clone())
            .child(text(call, 12.5, look.soft).min_w_0().truncate())
            .when(!answer.is_empty(), |it| {
                let answer = text(format!("{sign} {answer}").trim().to_owned(), size, color);
                it.child(answer.min_w_0().truncate())
            })
            .children(lines.into_iter().map(|(name, value)| {
                row()
                    .gap(u(8.))
                    .child(text(name, 12.5, look.muted).flex_none())
                    .child(text(value, 12.5, look.fg).min_w_0().truncate())
            }))
    }

    /// What else is different after the call.
    fn lines_after(&self, answer: &Answer) -> Vec<(String, String)> {
        let has_pointer = |field: &&Field| match &field.shape {
            Shape::Text { is_string } => !is_string,
            Shape::List { .. } => true,
            Shape::Number { .. } => false,
        };
        let fields = self.fields.iter().filter(has_pointer);
        let mut lines: Vec<_> = fields
            .zip(&answer.changed)
            .filter_map(|(field, now)| {
                let (is_new, now) = match (&field.given, now) {
                    (Given::Text(before), Changed::Text(now)) => {
                        (before != now, format!("\"{now}\""))
                    }
                    (Given::List(before), Changed::List(now)) => {
                        let before = before.iter().map(|it| it.parse().unwrap_or(0.));
                        (before.ne(now.iter().copied()), list(now))
                    }
                    _ => return None,
                };
                is_new.then(|| (format!("{} →", field.name), now))
            })
            .collect();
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
        let input = row()
            .h(u(28.))
            .rounded(u(7.))
            .bg(c(look.field))
            .border_1()
            .border_color(c(edge))
            .font(look.code_font.clone())
            .child(
                Input::new(&field.input)
                    .appearance(false)
                    .flex_1()
                    .text_size(u(12.5)),
            );
        let line = row().px(u(14.)).gap(u(10.)).child(
            text(field.name.clone(), 12.5, color)
                .font(look.code_font.clone())
                .w(u(88.))
                .flex_none()
                .truncate()
                .id(("try-name", index))
                .when(field.number.is_some(), |it| {
                    it.cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.swept = Some(index);
                            this.before = None;
                            this.ask(cx);
                        }))
                }),
        );
        match &field.number {
            Some(number) => line
                .child(Slider::new(&number.slider).flex_1())
                .child(input.w(u(96.)).flex_none()),
            None => line.child(input.flex_1().min_w_0()),
        }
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
        });
        let all = curve
            .points
            .iter()
            .chain(before.iter().flat_map(|it| &it.points));
        let answers: Vec<_> = all
            .filter_map(|(at, answer)| Some((*at, answer.filter(|it| it.is_finite())?)))
            .collect();
        let (low, high) = heights(&answers, now, curve.high - curve.low)?;
        let (low, high) = match high - low {
            0. => (low - 1., high + 1.),
            _ => (low, high),
        };
        let answer = match &self.shown.answer {
            Some(Ok(answer)) => answer.result.number().filter(|it| it.is_finite()),
            _ => None,
        };
        let labels = [(pretty(high), true, true), (pretty(low), true, false)];
        let name = field.name.clone();
        let (accent, faint, line) = (c(look.accent), c(look.muted), c(look.line));
        let (from, to) = (curve.low, curve.high);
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
        let canvas = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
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
                            let number = this.fields.iter().find(|it| it.name == name);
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
        let label = |words: String| {
            text(words, 11., look.hint)
                .font(look.code_font.clone())
                .absolute()
        };
        let labels = labels.map(|(words, _, is_top)| {
            let label = label(words).left(u(6.));
            if is_top {
                label.top(u(4.))
            } else {
                label.bottom(u(4.))
            }
        });
        let is_old = self.problem.is_some();
        let ends = row()
            .justify_between()
            .font(look.code_font.clone())
            .child(text(pretty(from), 11., look.hint))
            .child(text(field.name.clone(), 11., look.muted))
            .child(text(pretty(to), 11., look.hint));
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
                this.zoom(0.99f64.powf(far), window, cx);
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
            .child(ends);
        Some(whole.into_any_element())
    }
}

struct Picture {
    curve: Curve,
    before: Option<Curve>,
    low: f64,
    high: f64,
    now: (f64, Option<f64>),
    colors: [Hsla; 3],
}

impl Picture {
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, zoom: f32) {
        let [accent, faint, line] = self.colors;
        let space = px(14. * zoom);
        let inside = bounds.size.height - space * 2.;
        let across = |value: f64| {
            let share = (value - self.curve.low) / (self.curve.high - self.curve.low);
            bounds.left() + bounds.size.width * share as f32
        };
        let up = |answer: f64| {
            let share = (answer - self.low) / (self.high - self.low);
            bounds.bottom() - space - inside * share as f32
        };
        let thin = px(zoom.max(1.));
        if self.low < 0. && self.high > 0. {
            let zero = Bounds::new(point(bounds.left(), up(0.)), size(bounds.size.width, thin));
            window.paint_quad(fill(zero, line));
        }
        if self.curve.low < 0. && self.curve.high > 0. {
            let zero = Bounds::new(
                point(across(0.), bounds.top()),
                size(thin, bounds.size.height),
            );
            window.paint_quad(fill(zero, line));
        }
        let mut draw = |curve: &Curve, color: Hsla, width: f32| {
            for part in pieces(&curve.points) {
                let mut path = PathBuilder::stroke(px(width * zoom));
                for (index, (value, answer)) in part.iter().enumerate() {
                    let at = point(across(*value), up(*answer));
                    match index {
                        0 => path.move_to(at),
                        _ => path.line_to(at),
                    }
                }
                if part.len() > 1
                    && let Ok(path) = path.build()
                {
                    window.paint_path(path, color);
                }
                // Between two whole numbers is nothing.
                if part.len() == 1 || (!curve.is_real && curve.points.len() < 60) {
                    for (value, answer) in &part {
                        dot(
                            point(across(*value), up(*answer)),
                            2.6 * zoom,
                            color,
                            window,
                        );
                    }
                }
            }
        };
        if let Some(before) = &self.before {
            draw(before, faint.opacity(0.4), 1.5);
        }
        let is_whole = !self.curve.is_real && self.curve.points.len() < 60;
        draw(
            &self.curve,
            accent.opacity(if is_whole { 0.6 } else { 1. }),
            2.,
        );
        let (value, answer) = self.now;
        let x = across(value);
        let mark = Bounds::new(point(x, bounds.top()), size(thin, bounds.size.height));
        window.paint_quad(fill(mark, accent.opacity(0.35)));
        if let Some(answer) = answer {
            let at = point(x, up(answer.clamp(self.low, self.high)));
            dot(at, 9. * zoom, accent.opacity(0.25), window);
            dot(at, 5. * zoom, accent, window);
        }
    }
}

fn dot(at: Point<Pixels>, radius: f32, color: Hsla, window: &mut Window) {
    let radius = px(radius);
    let place = Bounds::new(
        point(at.x - radius, at.y - radius),
        size(radius * 2., radius * 2.),
    );
    window.paint_quad(fill(place, color).corner_radii(radius));
}

/// The parts of a curve between its gaps.
fn pieces(points: &[(f64, Option<f64>)]) -> Vec<Vec<(f64, f64)>> {
    let is_there = |answer: Option<f64>| answer.filter(|it| it.is_finite());
    let parts = points.split(|(_, answer)| is_there(*answer).is_none());
    let parts = parts.filter(|part| !part.is_empty());
    let whole = |part: &[(f64, Option<f64>)]| {
        let points = part.iter();
        points
            .filter_map(|(value, answer)| Some((*value, (*answer)?)))
            .collect()
    };
    parts.map(whole).collect()
}

impl Render for TryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let title = self
            .function
            .as_ref()
            .map_or("", |it| it.full_name.as_str());
        let close = icon_button("close-try", "x", t("Close"), cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(TryEvent::Close)));
        let head = row()
            .h(u(38.))
            .ps(u(14.))
            .pe(u(6.))
            .gap(u(8.))
            .child(icon("flask-conical", 15., look.accent))
            .child(
                text(title.to_owned(), 13.5, look.fg)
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
            .gap(u(6.))
            .pb(u(10.))
            .children(fields.collect::<Vec<_>>());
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
            .child(self.render_answer(&look))
            .child(fields)
            .children(problem)
            .children(curve)
    }
}

/// The least and the greatest answer that the picture has room for. Where a function grows
/// without end far away, such as `exp`, everything else would be one flat line, so what is
/// near the value counts then and the rest leaves the picture.
fn heights(answers: &[(f64, f64)], now: f64, width: f64) -> Option<(f64, f64)> {
    let within = |distance: f64| {
        let near = answers.iter().filter(|it| (it.0 - now).abs() <= distance);
        near.fold(None, |range: Option<(f64, f64)>, it| {
            let (low, high) = range.unwrap_or((it.1, it.1));
            Some((low.min(it.1), high.max(it.1)))
        })
    };
    let mut range = within(width)?;
    for part in [4., 8.] {
        match within(width / part) {
            Some((low, high)) if high > low && range.1 - range.0 > 8. * (high - low) => {
                range = (low, high);
            }
            _ => break,
        }
    }
    Some(range)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn number(is_real: bool) -> Shape {
        Shape::Number {
            type_name: "int".into(),
            is_real,
        }
    }

    #[test]
    fn reads_what_someone_types() {
        let read = |shape: &Shape, words| read(shape, words);
        let is = |words: &str| Some(Given::Number(words.into()));
        assert_eq!(read(&number(false), " 12 "), is("12"));
        assert_eq!(read(&number(false), "'a'"), is("97"));
        assert_eq!(read(&number(true), "-1.5e3"), is("-1.5e3"));
        assert_eq!(read(&number(true), "1."), is("1."));
        assert_eq!(read(&number(true), "1.5x"), None);
        assert_eq!(read(&number(true), ""), None);
        let list = Shape::List {
            element: "int".into(),
            is_vector: false,
        };
        let values = Given::List(vec!["1".into(), "-2".into(), "3".into()]);
        assert_eq!(read(&list, "1, -2 3,"), Some(values));
        assert_eq!(read(&list, ""), Some(Given::List(Vec::new())));
        assert_eq!(read(&list, "1, x"), None);
    }

    #[test]
    fn a_range_has_the_value_in_it() {
        for is_real in [true, false] {
            for value in [-300., -2., 0., 7., 10_000.] {
                let mut range = Range::around(value, is_real);
                for factor in [0.5, 3., 0.01, 0.3] {
                    assert!((range.low..=range.high).contains(&value), "{value}");
                    range.zoom(value, factor, is_real);
                }
            }
        }
        let mut whole = Range::around(5., false);
        whole.zoom(5., 4., false);
        assert_eq!(whole.low, 0.);
    }

    #[test]
    fn what_grows_without_end_leaves_the_picture() {
        let of = |answer: fn(f64) -> f64, now| {
            let steps = (-100..=100).map(|it| f64::from(it) / 10.);
            let answers: Vec<_> = steps.map(|it| (it, answer(it))).collect();
            heights(&answers, now, 20.).expect("there are answers")
        };
        assert!(of(|x| (-1.5 * x).exp(), 1.5).1 < 100.);
        assert_eq!(of(|x| x * x, 0.), (0., 100.));
        assert!(of(|x| (-1.5 * x).exp() * (1.5 * x).cos(), 1.5).1 > 0.5);
        assert_eq!(of(|x| x.max(0.), -5.), (0., 10.));
        assert_eq!(of(|_| 4., 1.), (4., 4.));
        assert_eq!(heights(&[], 0., 1.), None);
    }

    #[test]
    fn gaps_divide_a_curve() {
        let points = [
            (0., Some(1.)),
            (1., Some(2.)),
            (2., None),
            (3., Some(f64::NAN)),
            (4., Some(5.)),
        ];
        assert_eq!(pieces(&points), [vec![(0., 1.), (1., 2.)], vec![(4., 5.)]]);
    }

    #[test]
    fn writes_numbers_short() {
        assert_eq!(words(0.1 + 0.2, true), "0.3");
        assert_eq!(words(-0., true), "0");
        assert_eq!(words(4.6, false), "5");
        assert_eq!(real(2.5), "2.5");
        assert_eq!(list(&[1., -2.25]), "{1, -2.25}");
    }
}
