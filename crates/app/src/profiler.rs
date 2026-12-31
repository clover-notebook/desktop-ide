//! Where the last measured program spent its time, or who asked for its memory: a picture of
//! all calls, a list of the functions, and the share of each line after the code. What runs the program is in
//! `workbench/profiler.rs`.

mod curve;
mod view;

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use clover_profile::{Node, Profile};
use clover_settings::commands::Command;
use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::base::input::{LineDecoration, LineDecorationProvider};
use gpui_kit::component::input::{EditorState, Rope};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{prelude::*, *};

use self::curve::Curve;
use self::view::duration;
pub use self::view::{View, size};
use crate::beside;
use crate::coverage::{moved, name_of};
use crate::debug_marks::Place;
use crate::look::{Look, c, look, u, zoom};
use crate::sides::Sides;
use crate::walk::Walk;
use crate::widgets::{Reachable, column, command_button, hint, quiet_button, row, text};

/// With fewer looks, a function can be missing or have twice its share.
const FEW_LOOKS: usize = 40;
/// The height of a call in the picture.
const LEVEL: f32 = 21.;
/// The width of the list beside the picture. Narrower windows show one of them.
const LIST: f32 = 470.;
const ROOM_FOR_BOTH: f32 = 1000.;
/// Lines with less than this share say nothing.
const LEAST_SHARE: f64 = 0.005;

/// A file or a cell as it was when the program was built.
pub struct Source {
    pub path: PathBuf,
    /// The number that a cell keeps when it moves.
    pub cell: Option<u64>,
    /// How many samples were in each line, or bytes for memory.
    pub lines: BTreeMap<u32, u64>,
    /// `None` if someone changed the file since then.
    pub text: Option<Rope>,
}

struct Known {
    path: PathBuf,
    cell: Option<u64>,
    /// The number that a line had at first, with its samples, at the one that it has now.
    lines: BTreeMap<u32, (u32, u64)>,
    text: Option<Rope>,
}

/// A call in the picture. `parent` is another one in the same list.
struct Call {
    function: usize,
    parent: usize,
    level: usize,
    start: u64,
    own: u64,
    total: u64,
}

pub enum MeasuredEvent {
    Open(PathBuf, u32),
}

/// The answer to one question about a program.
#[derive(Default)]
struct Answer {
    view: View,
    /// The whole amount, beside the name of the question. For time, the panel says it apart.
    amount: String,
    /// `None` if there is nothing of it.
    profile: Option<Profile>,
    sources: Vec<Known>,
    /// Where the code of each function is: which of the sources, and its first number.
    places: Vec<Option<(usize, u32)>>,
    /// The first is everything.
    calls: Vec<Call>,
    levels: usize,
    /// The call that fills the picture.
    near: usize,
}

/// What `workbench/profiler.rs` read for one question.
pub struct Found {
    pub view: View,
    pub total: u64,
    pub profile: Option<(Profile, Vec<Source>)>,
}

/// Everything about one run.
#[derive(Default)]
pub struct Run {
    /// Nothing if the program ended before anyone could look.
    pub answers: Vec<Found>,
    pub is_of_memory: bool,
    /// How much memory it had, in parts of the time that it `lasted`.
    pub curve: Vec<u64>,
    pub lasted: Duration,
    /// Some of it is missing.
    pub is_full: bool,
}

pub struct Measured {
    walk: Walk,
    title: String,
    root: PathBuf,
    is_of_memory: bool,
    is_full: bool,
    curve: Option<Curve>,
    /// The program ended before anyone could look.
    was_short: bool,
    /// Never without any, so that one can always be shown.
    answers: Vec<Answer>,
    shown: usize,
    hovered: Option<usize>,
    by_total: bool,
    shows_list: bool,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl EventEmitter<MeasuredEvent> for Measured {}

impl Default for Measured {
    fn default() -> Self {
        Self {
            walk: Walk::default(),
            title: String::new(),
            root: PathBuf::new(),
            is_of_memory: false,
            is_full: false,
            curve: None,
            was_short: false,
            answers: vec![Answer::default()],
            shown: 0,
            hovered: None,
            by_total: false,
            shows_list: false,
            bounds: Rc::default(),
        }
    }
}

impl Answer {
    fn new(found: Found) -> Self {
        let amount = match found.view {
            View::Time => String::new(),
            View::Often => view::times(found.total),
            _ => view::size(found.total),
        };
        let mut answer = Self {
            view: found.view,
            amount,
            ..Self::default()
        };
        let Some((profile, sources)) = found.profile else {
            return answer;
        };
        let known = sources.into_iter().map(|source| Known {
            path: source.path,
            cell: source.cell,
            lines: source
                .lines
                .into_iter()
                .map(|(line, samples)| (line, (line, samples)))
                .collect(),
            text: source.text,
        });
        answer.sources = known.collect();
        let places = profile.functions.iter().map(|function| {
            let (path, line) = function.place.as_ref()?;
            let source = answer.sources.iter().position(|it| it.path == *path)?;
            Some((source, *line))
        });
        answer.places = places.collect();
        answer.calls = calls_of(&profile.root);
        answer.levels = answer
            .calls
            .iter()
            .map(|call| call.level)
            .max()
            .unwrap_or(0);
        answer.profile = Some(profile);
        answer
    }

    fn share(&self, samples: u64) -> f64 {
        self.profile.as_ref().map_or(0., |it| it.share(samples))
    }

    fn amount(&self, samples: u64) -> String {
        match self.view {
            View::Time => {
                let profile = self.profile.as_ref();
                duration(profile.map_or(Duration::ZERO, |it| it.time(samples)))
            }
            View::Often => view::times(samples),
            _ => view::size(samples),
        }
    }
}

impl Measured {
    fn now(&self) -> &Answer {
        &self.answers[self.shown]
    }

    pub fn is_empty(&self) -> bool {
        !self.was_short && self.answers[0].view == View::Time && self.answers[0].profile.is_none()
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        *self = Self {
            by_total: self.by_total,
            shows_list: self.shows_list,
            ..Self::default()
        };
        cx.notify();
    }

    pub fn show(&mut self, run: Run, title: String, root: PathBuf, cx: &mut Context<Self>) {
        self.clear(cx);
        self.title = title;
        self.root = root;
        self.is_of_memory = run.is_of_memory;
        self.is_full = run.is_full;
        if run.answers.is_empty() {
            self.was_short = true;
            return;
        }
        self.answers = run.answers.into_iter().map(Answer::new).collect();
        self.curve = (run.curve.len() > 1).then(|| Curve {
            most: run.curve.iter().copied().max().unwrap_or(0),
            parts: run.curve,
            lasted: run.lasted,
        });
    }

    fn source_of(&self, path: &Path) -> Option<&Known> {
        let sources = &self.now().sources;
        let known = sources.iter().find(|source| source.path == path)?;
        known.text.is_some().then_some(known)
    }

    fn sources_mut(&mut self) -> impl Iterator<Item = &mut Known> {
        let answers = self.answers.iter_mut();
        answers.flat_map(|answer| answer.sources.iter_mut())
    }

    pub fn has(&self, path: &Path) -> bool {
        self.source_of(path).is_some()
    }

    /// Moves what is known with the lines of a text.
    pub fn follow(&mut self, path: &Path, now: &Rope, cx: &mut Context<Self>) {
        let known = self.sources_mut().filter(|source| source.path == path);
        for known in known {
            let Some(before) = known.text.as_mut().filter(|before| *before != now) else {
                continue;
            };
            known.lines = moved(&known.lines, &before.to_string(), &now.to_string());
            *before = now.clone();
            cx.notify();
        }
    }

    /// The same for the cells of a notebook, whose names say where they are now.
    pub fn follow_cells(&mut self, notebook: &Path, names: &[(u64, String)]) {
        for known in self.sources_mut() {
            let is_inside = known.path.starts_with(notebook);
            if let Some(cell) = known.cell.filter(|_| is_inside) {
                let name = names.iter().find(|(id, _)| *id == cell);
                // One that was removed has no name anymore.
                known.path = notebook.join(name.map_or("", |(_, name)| name));
            }
        }
    }

    pub fn renamed(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        for known in self.sources_mut() {
            if let Ok(rest) = known.path.strip_prefix(from) {
                known.path = match rest.as_os_str().is_empty() {
                    true => to.to_owned(),
                    false => to.join(rest),
                };
            }
        }
        cx.notify();
    }

    /// Where a function is now. Its line is only missing after someone changed it.
    fn place_of(&self, function: usize) -> Option<(&Path, Option<u32>)> {
        let (source, first) = self.now().places.get(function).copied().flatten()?;
        let source = &self.now().sources[source];
        let now = source.lines.iter().find(|(_, (line, _))| *line == first);
        Some((&source.path, now.map(|(line, _)| *line)))
    }

    /// Opens the code of a call. For one of a library, that is where the project called it.
    fn open_call(&self, mut call: usize, cx: &mut Context<Self>) {
        while call != 0 && self.place_of(self.now().calls[call].function).is_none() {
            call = self.now().calls[call].parent;
        }
        if call != 0 {
            self.open(self.now().calls[call].function, cx);
        }
    }

    fn open_function(&self, function: usize, cx: &mut Context<Self>) {
        let calls = self.now().calls.iter().enumerate().skip(1);
        let of_it = calls.filter(|(_, call)| call.function == function);
        if let Some((longest, _)) = of_it.max_by_key(|(_, call)| call.total) {
            self.open_call(longest, cx);
        }
    }

    fn open(&self, function: usize, cx: &mut Context<Self>) {
        if let Some((path, line)) = self.place_of(function) {
            cx.emit(MeasuredEvent::Open(path.to_owned(), line.unwrap_or(1)));
        }
    }

    /// As people know it: the code of a cell is in `main`, but nobody wrote that.
    fn name(&self, function: usize) -> String {
        let Some(known) = self
            .now()
            .profile
            .as_ref()
            .map(|it| &it.functions[function])
        else {
            return String::new();
        };
        let source = self.now().places[function].map(|(source, _)| &self.now().sources[source]);
        match source.filter(|source| source.cell.is_some() && known.name == "main") {
            Some(source) => name_of(&self.root, &source.path).0,
            None => known.name.clone(),
        }
    }

    /// Behind its name: the file with the line, or the library.
    fn origin(&self, function: usize) -> String {
        let Some(known) = self
            .now()
            .profile
            .as_ref()
            .map(|it| &it.functions[function])
        else {
            return String::new();
        };
        match (self.place_of(function), &known.library) {
            (Some((path, line)), _) => {
                let (name, _) = name_of(&self.root, path);
                line.map_or(name.clone(), |line| format!("{name}:{line}"))
            }
            // One without a name is called like its library.
            (None, Some(library)) if *library != known.name => library.clone(),
            _ => String::new(),
        }
    }

    /// The part of the picture that a call fills, from 0 to 1. Nothing if it is outside.
    fn range_of(&self, call: &Call) -> Option<Range<f64>> {
        let near = &self.now().calls[self.now().near];
        let (from, length) = (near.start as f64, near.total as f64);
        let start = (call.start as f64 - from) / length;
        let end = ((call.start + call.total) as f64 - from) / length;
        (end > 0. && start < 1.).then(|| start.max(0.)..end.min(1.))
    }

    fn call_at(&self, position: Point<Pixels>) -> Option<usize> {
        let bounds = self.bounds.get();
        if !bounds.contains(&position) || self.now().calls.is_empty() {
            return None;
        }
        let across = f64::from((position.x - bounds.left()) / bounds.size.width);
        let height = bounds.size.height / self.now().levels as f32;
        let level = ((position.y - bounds.top()) / height) as usize;
        let mut calls = self.now().calls.iter().enumerate();
        let found = calls.find(|(_, call)| {
            call.level == level + 1
                && self
                    .range_of(call)
                    .is_some_and(|range| range.contains(&across))
        });
        found.map(|(index, _)| index)
    }

    fn hover(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let hovered = position.and_then(|position| self.call_at(position));
        if self.hovered != hovered {
            self.hovered = hovered;
            cx.notify();
        }
    }

    /// Goes nearer to a call, or away from the one that is near already.
    fn approach(&mut self, call: usize, cx: &mut Context<Self>) {
        let answer = &mut self.answers[self.shown];
        answer.near = match call == answer.near {
            true => answer.calls[call].parent,
            false => call,
        };
        cx.notify();
    }

    fn render_head(&self, is_wide: bool, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let profile = self.now().profile.as_ref();
        let command = match self.is_of_memory {
            true => Command::RunMemory,
            false => Command::RunProfiled,
        };
        let about = profile.filter(|_| !self.is_of_memory).map(|profile| {
            let looks = profile.looks;
            row()
                .gap(u(8.))
                .child(text(self.title.clone(), 13., look.fg))
                .child(text(
                    t!("worked for {duration}", duration = duration(profile.worked)),
                    12.5,
                    look.soft,
                ))
                .when(profile.looks < FEW_LOOKS, |line| {
                    let words = t!(
                        "Only {looks} looks at it, so this is rough. Let it work for longer.",
                        looks
                    );
                    line.child(text(words, 12.5, look.warn))
                })
                .when(self.is_full, |line| {
                    let words = t("It ran for very long. This is only its beginning.");
                    line.child(text(words, 12.5, look.warn))
                })
        });
        let of_memory = (self.is_of_memory && !self.was_short).then(|| {
            let views = self.answers.iter().enumerate();
            row()
                .gap(u(4.))
                .child(text(self.title.clone(), 13., look.fg).pe(u(8.)))
                .children(views.map(|(index, answer)| self.render_view(index, answer, cx)))
                .when(self.is_full, |line| {
                    let words = t("It asked in too many ways, so some are missing.");
                    line.child(text(words, 12.5, look.warn))
                })
        });
        let short = self.was_short.then(|| {
            let words = match self.is_of_memory {
                true => t!("{title} asked for no memory.", title = self.title),
                false => t!("{title} ended too soon to measure anything. Give it more to do, for example the same work many times.", title = self.title),
            };
            text(words, 12.5, look.warn).min_w_0().truncate()
        });
        let is_near = self.now().near != 0;
        let choose = |id: &'static str, words: &'static str, is_list: bool| {
            let is_on = self.shows_list == is_list;
            div()
                .id(id)
                .role(Role::Button)
                .reachable(cx)
                .aria_label(words)
                .px(u(8.))
                .py(u(3.))
                .rounded(u(5.))
                .when(is_on, |it| it.bg(c(look.pick)))
                .child(text(words, 12.5, if is_on { look.fg } else { look.muted }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shows_list = is_list;
                    cx.notify();
                }))
        };
        row()
            .flex_none()
            .h(u(34.))
            .px(u(16.))
            .gap(u(16.))
            .children(about)
            .children(of_memory)
            .children(short)
            .child(div().flex_1())
            .when(is_near, |line| {
                line.child(
                    quiet_button("whole-profile", "undo-2", t("Show everything"), cx).on_click(
                        cx.listener(|this, _, _, cx| {
                            let shown = this.shown;
                            this.answers[shown].near = 0;
                            cx.notify();
                        }),
                    ),
                )
            })
            .when(!is_wide && profile.is_some(), |line| {
                line.child(choose("show-calls", t("Calls"), false))
                    .child(choose("show-functions", t("Functions"), true))
            })
            .child(command_button("rotate-ccw", command, cx))
            .child(command_button("trash", Command::ClearProfile, cx))
    }

    /// The button for one of the questions, with the answer in one number.
    fn render_view(&self, index: usize, answer: &Answer, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = look(cx).clone();
        let is_on = self.shown == index;
        let view = answer.view;
        let hover = c(look.hover);
        row()
            .id(("profile-view", index))
            .role(Role::Button)
            .reachable(cx)
            .aria_label(format!("{}, {}", view.name(), answer.amount))
            .flex_none()
            .px(u(8.))
            .py(u(3.))
            .gap(u(6.))
            .rounded(u(5.))
            .map(|it| match is_on {
                true => it.bg(c(look.pick)),
                false => it.hover(move |style| style.bg(hover)),
            })
            .child(text(
                view.name(),
                12.5,
                if is_on { look.fg } else { look.muted },
            ))
            .child(text(answer.amount.clone(), 12., look.hint))
            .tooltip(hint(view.meaning()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.shown = index;
                this.hovered = None;
                cx.notify();
            }))
    }

    /// What is known about the call under the mouse.
    fn render_about(&self, cx: &App) -> Div {
        let look = look(cx).clone();
        let line = row().flex_none().h(u(26.)).px(u(16.)).gap(u(10.));
        let Some(call) = self.hovered.and_then(|index| self.now().calls.get(index)) else {
            let words = self.now().view.help();
            return line.child(text(words, 12., look.hint).min_w_0().truncate());
        };
        let own = match call.own == call.total {
            true => t("all by itself").to_owned(),
            false => t!(
                "{percent} by itself",
                percent = percent(self.now().share(call.own))
            ),
        };
        let answer = self.now();
        let share = percent(answer.share(call.total));
        let words = answer.view.share(share, answer.amount(call.total), own);
        line.child(text(self.name(call.function), 12.5, look.fg))
            .child(text(words, 12., look.soft))
            .child(text(self.origin(call.function), 12., look.hint))
    }

    fn render_picture(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let place = self.bounds.clone();
        let height = self.now().levels as f32 * LEVEL;
        let draw = canvas(
            move |bounds, _, _| place.set(bounds),
            move |bounds, (), window, cx| {
                this.update(cx, |this, cx| this.draw(bounds, window, cx));
            },
        );
        div()
            .id("profile-calls")
            .role(Role::Image)
            .aria_label(self.now().view.meaning())
            .size_full()
            .overflow_y_scrollbar()
            .child(
                div()
                    .id("profile-picture")
                    .mx(u(16.))
                    .h(u(height))
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.hover(Some(event.position), cx);
                    }))
                    .on_hover(cx.listener(|this, is_inside: &bool, _, cx| {
                        if !is_inside {
                            this.hover(None, cx);
                        }
                    }))
                    .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                        let Some(call) = this.call_at(event.position()) else {
                            return;
                        };
                        if event.click_count() == 2 {
                            // The first click went nearer or away.
                            this.open_call(call, cx);
                        } else {
                            this.approach(call, cx);
                        }
                    }))
                    .child(draw.size_full()),
            )
            .into_any_element()
    }

    fn draw(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let look = look(cx).clone();
        let height = bounds.size.height / self.now().levels as f32;
        let size = px(11.5 * zoom(cx));
        let shown = window.content_mask().bounds;
        let near = &self.now().calls[self.now().near];
        for (index, call) in self.now().calls.iter().enumerate().skip(1) {
            let Some(range) = self.range_of(call) else {
                continue;
            };
            let top = bounds.top() + height * (call.level - 1) as f32;
            if top > shown.bottom() || top + height < shown.top() {
                continue;
            }
            let left = bounds.left() + bounds.size.width * range.start as f32;
            let width = bounds.size.width * (range.end - range.start) as f32;
            if width < px(1.) {
                continue;
            }
            let gap = px(1.);
            let place = Bounds::new(
                point(left, top),
                gpui_kit::size((width - gap).max(px(1.)), height - gap),
            );
            let is_hovered = self.hovered == Some(index);
            let is_same = self
                .hovered
                .is_some_and(|hovered| self.now().calls[hovered].function == call.function);
            let is_above = call.level < near.level;
            let color = self.color_of(call.function, &look);
            let strength = match (is_hovered, is_same, is_above) {
                (true, ..) => 0.62,
                (_, true, _) => 0.52,
                (_, _, true) => 0.16,
                _ => 0.38,
            };
            window.paint_quad(
                fill(place, c(color).opacity(strength)).corner_radii(px(3.).min(width / 3.)),
            );
            if width < px(28.) {
                continue;
            }
            let words: SharedString = self.name(call.function).into();
            let ink = if is_above { look.muted } else { look.fg };
            let run = TextRun {
                len: words.len(),
                font: look.code_font.clone(),
                color: c(ink),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window
                .text_system()
                .clone()
                .shape_line(words, size, &[run], None);
            let inner = Bounds::new(
                place.origin + point(px(6.), px(0.)),
                gpui_kit::size(place.size.width - px(9.), place.size.height),
            );
            window.with_content_mask(Some(ContentMask { bounds: inner }), |window| {
                let _ = shaped.paint(
                    inner.origin,
                    inner.size.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            });
        }
    }

    /// The same for all calls of a function. What isn't from the project stays gray.
    fn color_of(&self, function: usize, look: &Look) -> Color {
        let known = self
            .now()
            .profile
            .as_ref()
            .map(|it| &it.functions[function]);
        match known {
            Some(known) if known.library.is_none() => color_for(&self.name(function), look),
            _ => look.muted,
        }
    }

    fn render_list(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let count = self
            .now()
            .profile
            .as_ref()
            .map_or(0, |it| it.functions.len());
        let sort = |id: &'static str, words: &'static str, tip: &'static str, by_total: bool| {
            let is_on = self.by_total == by_total;
            row()
                .id(id)
                .role(Role::Button)
                .reachable(cx)
                .aria_label(tip)
                .flex_none()
                .w(u(if by_total { 84. } else { 130. }))
                .at_end()
                .child(text(words, 12., if is_on { look.fg } else { look.muted }))
                .tooltip(hint(tip))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.by_total = by_total;
                    cx.notify();
                }))
        };
        let head = row()
            .flex_none()
            .h(u(26.))
            .px(u(16.))
            .gap(u(10.))
            .child(text(t("Function"), 12., look.muted).flex_1())
            .child(sort(
                "sort-own",
                t("Itself"),
                self.now().view.sorts_own(),
                false,
            ))
            .child(sort(
                "sort-total",
                t("With calls"),
                self.now().view.sorts_total(),
                true,
            ));
        let list = uniform_list(
            "profile-functions",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| {
                let order = this.order();
                range
                    .map(|index| this.render_function(index, order[index], cx))
                    .collect()
            }),
        )
        .track_scroll(&self.walk.scroll)
        .size_full();
        column()
            .size_full()
            .child(head)
            .child(self.walk.around(list, count, |_| true, window, cx))
            .into_any_element()
    }

    fn order(&self) -> Vec<usize> {
        let functions = self
            .now()
            .profile
            .as_ref()
            .map(|it| it.functions.as_slice());
        let functions = functions.unwrap_or_default();
        let mut order: Vec<_> = (0..functions.len()).collect();
        if self.by_total {
            order.sort_by_key(|&index| Reverse(functions[index].total));
        }
        order
    }

    fn render_function(&self, index: usize, function: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let known = &self
            .now()
            .profile
            .as_ref()
            .expect("the list is of it")
            .functions[function];
        let (own, total) = (self.now().share(known.own), self.now().share(known.total));
        let name = self.name(function);
        let color = self.color_of(function, &look);
        let hover = c(look.hover);
        let label = t!(
            "{name}, {percent} itself, {total} with calls",
            name,
            percent = percent(own),
            total = percent(total)
        );
        let line = row()
            .id(("measured", function))
            .role(Role::Button)
            .aria_label(label)
            .w_full()
            .h(u(26.))
            .px(u(16.))
            .gap(u(10.))
            .hover(move |style| style.bg(hover))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(u(9.))
                    .child(
                        div()
                            .flex_none()
                            .size(u(9.))
                            .rounded(u(2.5))
                            .bg(c(color).opacity(0.75)),
                    )
                    .child(text(name, 12.5, look.fg).min_w_0().truncate())
                    .child(
                        text(self.origin(function), 12., look.hint)
                            .flex_none()
                            .max_w(u(150.))
                            .truncate(),
                    ),
            )
            .child(
                row()
                    .flex_none()
                    .w(u(130.))
                    .gap(u(9.))
                    .child(
                        div()
                            .flex_1()
                            .h(u(5.))
                            .rounded(u(3.))
                            .overflow_hidden()
                            .bg(c(look.hover))
                            .child(
                                div()
                                    .h_full()
                                    .rounded(u(3.))
                                    .w(relative(own as f32))
                                    .bg(c(heat(own, &look))),
                            ),
                    )
                    .child(text(percent(own), 12.5, look.soft).w(u(44.)).text_end()),
            )
            .child(text(percent(total), 12.5, look.muted).w(u(84.)).text_end())
            .tooltip(hint(t!(
                "{duration} itself, {total} with what it called",
                duration = self.now().amount(known.own),
                total = self.now().amount(known.total)
            )))
            .on_click(cx.listener(move |this, _, _, cx| this.open_function(function, cx)));
        self.walk.line(index, line, cx).into_any_element()
    }
}

impl Render for Measured {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let page = column().size_full();
        if self.is_empty() {
            let words = t(
                "The profiler shows where a program spends its time, or which functions ask for its memory.",
            );
            return page
                .items_center()
                .justify_center()
                .gap(u(12.))
                .child(text(words, 13., look.muted))
                .child(
                    row().gap(u(8.)).children(
                        [
                            ("start-profiler", Command::RunProfiled),
                            ("start-memory", Command::RunMemory),
                        ]
                        .map(|(id, command)| {
                            quiet_button(id, "play", command.label(), cx).on_click(
                                move |_, window, cx| {
                                    let run = crate::preferences::Do(command);
                                    window.dispatch_action(Box::new(run), cx);
                                },
                            )
                        }),
                    ),
                );
        }
        let width = f32::from(window.viewport_size().width) / zoom(cx);
        let is_wide = width >= ROOM_FOR_BOTH;
        let page = page.child(self.render_head(is_wide, cx));
        let page = page.children(self.curve.as_ref().map(|curve| curve.render(cx)));
        if self.now().profile.is_none() {
            let words = (!self.was_short).then(|| self.now().view.nothing());
            let words = words.map(|words| text(words, 13., look.muted));
            return page.child(
                column()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .children(words),
            );
        }
        let picture = (is_wide || !self.shows_list).then(|| {
            column()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(div().flex_1().min_h_0().child(self.render_picture(cx)))
                .child(self.render_about(cx))
        });
        let list = (is_wide || self.shows_list).then(|| {
            div()
                .h_full()
                .when(is_wide, |it| {
                    it.flex_none()
                        .w(u(LIST))
                        .border_start()
                        .border_color(c(look.line))
                })
                .when(!is_wide, |it| it.flex_1().min_w_0())
                .child(self.render_list(window, cx))
        });
        page.child(
            row()
                .flex_1()
                .min_h_0()
                .items_start()
                .children(picture)
                .children(list),
        )
    }
}

/// All calls below this one, each after the one that called it.
fn calls_of(root: &Node) -> Vec<Call> {
    let mut calls = Vec::new();
    let mut open = vec![(root, 0, 0, 0)];
    while let Some((node, parent, level, start)) = open.pop() {
        let index = calls.len();
        calls.push(Call {
            function: node.function,
            parent,
            level,
            start,
            own: node.own,
            total: node.total,
        });
        let mut start = start;
        for child in &node.children {
            open.push((child, index, level + 1, start));
            start += child.total;
        }
    }
    calls
}

fn color_for(name: &str, look: &Look) -> Color {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    let colors = [
        look.number,
        look.string,
        look.func,
        look.type_,
        look.keyword,
        look.accent,
    ];
    colors[(hasher.finish() % colors.len() as u64) as usize]
}

fn heat(share: f64, look: &Look) -> Color {
    match share {
        0.3.. => look.bad,
        0.1.. => look.warn,
        _ => look.muted,
    }
}

fn percent(share: f64) -> String {
    match share * 100. {
        share if share >= 9.95 => format!("{share:.0}%"),
        share if share >= 0.05 => format!("{share:.1}%"),
        _ => "0%".to_owned(),
    }
}

struct Marks {
    measured: Entity<Measured>,
    place: Place,
}

/// Shows in this editor from now on which lines took long.
pub fn follow(
    measured: &Entity<Measured>,
    editor: &Entity<EditorState>,
    place: Place,
    cx: &mut App,
) {
    let marks = Rc::new(Marks {
        measured: measured.clone(),
        place,
    });
    editor.update(cx, |editor, cx| {
        editor.create_line_decorations_collection(marks, cx);
    });
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let measured = self.measured.read(cx);
        if measured.now().sources.is_empty() {
            return Vec::new();
        }
        let path = self.place.path(cx);
        let Some(source) = path.as_deref().and_then(|path| measured.source_of(path)) else {
            return Vec::new();
        };
        let look = look(cx);
        let shown = source
            .lines
            .range(rows.start as u32 + 1..rows.end as u32 + 1);
        let shown = shown.map(|(number, (_, samples))| (number, measured.now().share(*samples)));
        shown
            .filter(|(_, share)| *share >= LEAST_SHARE)
            .map(|(number, share)| {
                let color = c(look.bad).opacity(0.04 + 0.2 * share as f32);
                LineDecoration::new(*number as usize - 1).with_background(color)
            })
            .collect()
    }
}

struct Shared(Entity<Measured>);

impl Global for Shared {}

/// For the editors of cells, which know nothing of the window.
pub fn share(measured: &Entity<Measured>, cx: &mut App) {
    cx.set_global(Shared(measured.clone()));
}

/// Puts an editor into this, so that it shows the share of each line.
pub fn around(
    view: AnyElement,
    editor: &Entity<EditorState>,
    path: Option<PathBuf>,
    is_quiet: bool,
    cx: &App,
) -> AnyElement {
    let measured = cx.try_global::<Shared>().map(|shared| shared.0.clone());
    let path = path.filter(|_| !is_quiet);
    let Some((measured, path)) = measured.zip(path) else {
        return view;
    };
    if !measured.read(cx).has(&path) {
        return view;
    }
    beside::around(view, editor, move |rows, cx| {
        let read = measured.read(cx);
        let Some(source) = read.source_of(&path) else {
            return Vec::new();
        };
        let look = look(cx);
        let shown = source
            .lines
            .range(rows.start as u32 + 1..rows.end as u32 + 1);
        let shown =
            shown.map(|(number, (_, samples))| (number, *samples, read.now().share(*samples)));
        shown
            .filter(|(_, _, share)| *share >= LEAST_SHARE)
            .map(|(number, samples, share)| {
                let words = format!("{}, {}", percent(share), read.now().amount(samples));
                (*number as usize - 1, words, c(heat(share, look)))
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn calls_are_below_and_beside_each_other() {
        let node = |function, own, total, children| Node {
            function,
            own,
            total,
            children,
        };
        let inside = node(3, 4, 4, vec![]);
        let children = vec![node(1, 2, 6, vec![inside]), node(2, 3, 3, vec![])];
        let calls = calls_of(&node(0, 1, 10, children));
        let mut places: Vec<_> = calls
            .iter()
            .map(|call| {
                (
                    call.function,
                    call.level,
                    call.start,
                    calls[call.parent].function,
                )
            })
            .collect();
        places.sort_unstable();
        assert_eq!(
            places,
            [(0, 0, 0, 0), (1, 1, 0, 0), (2, 1, 6, 0), (3, 2, 0, 1)]
        );
    }

    #[test]
    fn numbers_are_short() {
        let shares = [0.423, 0.0998, 0.0123, 0.0001].map(percent);
        assert_eq!(shares, ["42%", "10%", "1.2%", "0%"]);
    }
}
