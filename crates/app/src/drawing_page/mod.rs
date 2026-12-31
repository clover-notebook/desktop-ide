//! The memory of a program as a drawing, with a timeline of its steps. `crates/debug`
//! reads and arranges the memory, and `debugger/recording.rs` has the steps.

mod picture;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use clover_debug::drawn::layout::{CardKind, Drawing, Item, arrange};
use clover_debug::drawn::svg::{Colors, svg};
use clover_words::{plural, t};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::{prelude::*, *};

use crate::debugger::Debugger;
use crate::debugger::recording::{MOST_STEPS, Progress};
use crate::look::{c, look, u, zoom};
use crate::notebook::{cell_of, file_of};
use crate::save_file::save_file;
use crate::sheet::Sheet;
use crate::widgets::{
    Reachable, column, hint, icon, icon_button, main_button, paragraph, row, text,
};

/// How long a step stays while the recording plays.
const STAY: Duration = Duration::from_millis(700);
/// Below this size, letters are hard to read.
const READABLE: f32 = 0.8;
const AROUND: f32 = 20.;
/// Room for the buttons in the corner.
const BELOW: f32 = 64.;
const SPEEDS: [f32; 4] = [0.5, 1., 2., 8.];

pub enum DrawingEvent {
    Record,
    /// A recording is complete.
    Finished,
    /// Shows a line in the code.
    Open(PathBuf, u32),
}

pub struct DrawingPage {
    debugger: Entity<Debugger>,
    /// Which start of a program the steps belong to.
    start: u64,
    step: usize,
    /// How many steps there were when this looked last.
    count: usize,
    was_going: bool,
    drawing: Rc<Drawing>,
    /// The step in the drawing, or none if it has to be arranged again.
    drawn: Option<usize>,
    sheet: Sheet,
    /// Where the picture was put. As long as nobody moves it, it follows the steps.
    put: Option<((f32, f32), f32)>,
    /// Also if the letters are small then.
    shows_all: bool,
    largest: (f32, f32),
    drag: Option<Point<Pixels>>,
    /// The item under the pointer.
    hovered: Option<usize>,
    speed: usize,
    playing: Option<Task<()>>,
    slider: Entity<SliderState>,
    focus: FocusHandle,
    _events: [Subscription; 2],
}

impl EventEmitter<DrawingEvent> for DrawingPage {}

impl Focusable for DrawingPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DrawingPage {
    pub fn new(debugger: Entity<Debugger>, cx: &mut Context<Self>) -> Self {
        let slider = cx.new(|_| SliderState::new().min(0.).max(1.).step(1.));
        let events = [
            cx.observe(&debugger, |this, _, cx| this.follow(cx)),
            cx.subscribe(&slider, |this, _, event, cx| {
                if let SliderEvent::Change(value) = event {
                    this.playing = None;
                    this.go_to(value.end().round().max(0.) as usize, cx);
                }
            }),
        ];
        let mut page = Self {
            debugger,
            start: 0,
            step: 0,
            count: 0,
            was_going: false,
            drawing: Rc::default(),
            drawn: None,
            sheet: Sheet::default(),
            put: None,
            shows_all: false,
            largest: (0., 0.),
            drag: None,
            hovered: None,
            speed: 1,
            playing: None,
            slider,
            focus: cx.focus_handle(),
            _events: events,
        };
        page.follow(cx);
        page
    }

    /// The debugger has other steps, or more of them.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let debugger = self.debugger.read(cx);
        let (start, recording) = (debugger.starts(), debugger.recording());
        let (count, is_going) = (recording.steps.len(), recording.is_going());
        let has_ended = std::mem::replace(&mut self.was_going, is_going) && !is_going;
        let is_broken = recording.progress == Progress::Broken;
        let was_last = self.step + 1 >= self.count;
        if self.start != start {
            self.start = start;
            self.step = 0;
            self.playing = None;
            self.largest = (0., 0.);
            self.put = None;
            self.shows_all = false;
            self.sheet.needs_fit = true;
        }
        self.count = count;
        self.drawn = None;
        let last = count.saturating_sub(1);
        self.step = match () {
            // A whole run is watched from its start, and a crash where it happened.
            () if has_ended && !is_broken => 0,
            () if has_ended || is_going || was_last => last,
            () => self.step.min(last),
        };
        if has_ended && count > 0 {
            cx.emit(DrawingEvent::Finished);
            if !is_broken {
                self.go_to(0, cx);
            }
        }
        cx.notify();
    }

    fn go_to(&mut self, step: usize, cx: &mut Context<Self>) {
        let step = step.min(self.count.saturating_sub(1));
        if self.count == 0 || self.debugger.read(cx).recording().is_going() {
            return;
        }
        self.step = step;
        self.hovered = None;
        self.debugger
            .update(cx, |debugger, cx| debugger.mark_step(Some(step), cx));
        cx.notify();
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        if self.playing.take().is_some() {
            return cx.notify();
        }
        if self.step + 1 >= self.count {
            self.go_to(0, cx);
        }
        self.playing = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(speed) = this.read_with(cx, |this, _| SPEEDS[this.speed]) else {
                    return;
                };
                cx.background_executor().timer(STAY.div_f32(speed)).await;
                let goes_on = this.update(cx, |this, cx| {
                    this.go_to(this.step + 1, cx);
                    this.step + 1 < this.count
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.playing = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Someone chose a step, so it no longer plays.
    fn step_to(&mut self, step: usize, cx: &mut Context<Self>) {
        self.playing = None;
        self.go_to(step, cx);
    }

    fn arrange(&mut self, cx: &App) {
        if self.drawn == Some(self.step) {
            return;
        }
        self.drawn = Some(self.step);
        let steps = &self.debugger.read(cx).recording().steps;
        let before = self.step.checked_sub(1).and_then(|step| steps.get(step));
        let before = before.map(|step| &*step.moment);
        self.drawing = match steps.get(self.step) {
            Some(step) => Rc::new(arrange(&step.moment, before)),
            None => Rc::default(),
        };
        self.hovered = self.hovered.filter(|&it| it < self.drawing.items.len());
        self.largest = (
            self.largest.0.max(self.drawing.width),
            self.largest.1.max(self.drawing.height),
        );
    }

    /// Whether the picture was put at another place.
    fn put(&mut self, cx: &App) -> bool {
        let is_as_put = self.put == Some((self.sheet.corner, self.sheet.scale));
        if self.count == 0 || !(self.sheet.needs_fit || is_as_put || self.put.is_none()) {
            return false;
        }
        if self.sheet.needs_fit {
            // Someone asked for it, or this is the first time.
            self.shows_all = self.put.is_some();
        }
        let before = (self.sheet.corner, self.sheet.scale);
        let (width, height) = self.largest;
        self.sheet.fit((0., 0., width, height), cx);
        if self.sheet.needs_fit {
            // It has no size yet.
            return false;
        }
        if !self.shows_all && self.sheet.scale < READABLE {
            self.sheet.scale = READABLE;
            let view = self.sheet.view_size(cx);
            let start = |size: f32, view: f32| match size + 2. * AROUND <= view {
                true => (size - view) / 2.,
                false => -AROUND,
            };
            self.sheet.corner = (start(width, view.0), start(height, view.1));
            // The function that runs stays in view.
            let mut cards = self.drawing.cards.iter();
            if let Some(card) = cards.find(|card| card.kind == CardKind::Running) {
                let lowest = card.y + card.height + BELOW - view.1;
                if lowest > self.sheet.corner.1 {
                    self.sheet.corner.1 = lowest.min(card.y - AROUND);
                }
            }
        }
        let now = (self.sheet.corner, self.sheet.scale);
        self.put = Some(now);
        now != before
    }

    fn item_at(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let (x, y) = self.sheet.inside(position, cx);
        let has = |item: &Item| {
            let (right, bottom) = (item.x + item.width, item.y + item.height);
            !item.about.is_empty() && x >= item.x && x < right && y >= item.y && y < bottom
        };
        self.drawing.items.iter().rposition(has)
    }

    /// The place of the function whose card is under the pointer.
    fn function_at(&self, position: Point<Pixels>, cx: &App) -> Option<(PathBuf, u32)> {
        let (x, y) = self.sheet.inside(position, cx);
        let card = self.drawing.cards.iter().find(|card| {
            x >= card.x && x < card.x + card.width && y >= card.y && y < card.y + card.height
        })?;
        let steps = &self.debugger.read(cx).recording().steps;
        let area = steps.get(self.step)?.moment.areas.get(card.area?)?;
        Some((area.file.clone(), area.line))
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.drag = Some(event.position);
        if event.click_count == 2
            && let Some((file, line)) = self.function_at(event.position, cx)
        {
            self.drag = None;
            cx.emit(DrawingEvent::Open(file, line));
        }
    }

    fn follow_pointer(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
        }
        if let Some(before) = self.drag {
            self.sheet.pull(event.position - before, cx);
            self.drag = Some(event.position);
            self.hovered = None;
            return cx.notify();
        }
        let hovered = self.item_at(event.position, cx);
        if hovered != self.hovered {
            self.hovered = hovered;
            cx.notify();
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if !self.focus.is_focused(window)
            || modifiers.control
            || modifiers.platform
            || modifiers.alt
        {
            return;
        }
        match event.keystroke.key.as_str() {
            // With Shift, the arrows move the picture.
            "left" if !modifiers.shift => self.step_to(self.step.saturating_sub(1), cx),
            "right" if !modifiers.shift => self.step_to(self.step + 1, cx),
            "home" => self.step_to(0, cx),
            "end" => self.step_to(self.count, cx),
            "space" => self.play(cx),
            key if self.sheet.on_key(key, cx) => {}
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Where the step is, such as `list.c:12`, and its code.
    fn place(&self, cx: &App) -> Option<(String, String)> {
        let recording = self.debugger.read(cx).recording();
        let step = recording.steps.get(self.step)?;
        let name = |path: &Path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let place = match cell_of(&step.file) {
            Some((_, cell)) => t!(
                "Cell {cell}, line {line}",
                cell = cell + 1,
                line = step.line
            ),
            None => format!("{}:{}", name(file_of(&step.file)), step.line),
        };
        let code = recording.code(step).unwrap_or_default();
        Some((place, code.trim().to_owned()))
    }

    /// Saves the step that is shown as a picture, in the colors of the window.
    fn save(&self, window: &mut Window, cx: &mut Context<Self>) {
        let steps = &self.debugger.read(cx).recording().steps;
        let (Some(step), Some((place, code))) = (steps.get(self.step), self.place(cx)) else {
            return;
        };
        let file = file_of(&step.file).to_owned();
        let look = look(cx);
        let css = |color: clover_settings::themes::Color| color.css();
        let colors = Colors {
            background: css(look.bg),
            card: css(look.panel),
            field: css(look.field),
            line: css(look.line),
            text: css(look.fg),
            soft: css(look.soft),
            muted: css(look.muted),
            accent: css(look.accent),
            pointer: css(look.func),
            value: css(look.number),
            string: css(look.string),
            warning: css(look.warn),
            bad: css(look.bad),
        };
        let number = self.step + 1;
        let count = t!("Step {step} of {count}", step = number, count = self.count);
        let title = format!("{place}  {code}");
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let name = format!("{stem} {number}");
        let folder = file.parent().unwrap_or(Path::new("")).to_owned();
        let picture = svg(&self.drawing, title.trim(), &count, &colors);
        save_file(
            &name,
            "memory",
            "svg",
            &folder,
            move |_| Ok(picture.into_bytes()),
            window,
            cx,
        );
    }

    fn render_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let is_going = self.was_going;
        let last = self.count.saturating_sub(1);
        self.slider.update(cx, |slider, cx| {
            let most = last.max(1) as f32;
            if slider.max_value() != most {
                slider.set_max(most, window, cx);
            }
            if slider.value().end() != self.step as f32 {
                slider.set_value(self.step as f32, window, cx);
            }
        });
        let is_playing = self.playing.is_some();
        let button = |id: &'static str, sign: &'static str, about: &'static str, is_on: bool| {
            icon_button(id, sign, about, cx).when(!is_on, |it| it.opacity(0.35))
        };
        let can_go_back = self.step > 0 && !is_going;
        let can_go_on = self.step < last && !is_going;
        let first = button(
            "drawing-first",
            "skip-back",
            t("First step (Home)"),
            can_go_back,
        );
        let before = button(
            "drawing-before",
            "step-back",
            t("Step before (←)"),
            can_go_back,
        );
        let play = match is_playing {
            true => button("drawing-play", "pause", t("Pause (Space)"), true),
            false => button(
                "drawing-play",
                "play",
                t("Play (Space)"),
                last > 0 && !is_going,
            ),
        };
        let next = button(
            "drawing-next",
            "step-forward",
            t("Next step (→)"),
            can_go_on,
        );
        let end = button(
            "drawing-last",
            "skip-forward",
            t("Last step (End)"),
            can_go_on,
        );
        let step = self.step;
        let hover = c(look.hover);
        let go = |to: usize| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| this.step_to(to, cx))
        };
        let count = match (is_going, self.count) {
            (true, count) => t!("Recording step {count}", count),
            (_, count) => t!("Step {step} of {count}", step = step + 1, count),
        };
        let speed = row()
            .id("drawing-speed")
            .role(Role::Button)
            .reachable(cx)
            .aria_label(t("Speed"))
            .flex_none()
            .justify_center()
            .w(u(42.))
            .h(u(26.))
            .rounded(u(6.))
            .tooltip(hint(t("How fast it plays")))
            .hover(move |style| style.bg(hover))
            .child(text(format!("{}×", SPEEDS[self.speed]), 12.5, look.muted))
            .on_click(cx.listener(|this, _, _, cx| {
                this.speed = (this.speed + 1) % SPEEDS.len();
                cx.notify();
            }));
        let again = icon_button(
            "drawing-again",
            "circle-dot-dashed",
            t("Record a new run"),
            cx,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawingEvent::Record)));
        let save = icon_button(
            "drawing-save",
            "download",
            t("Save this step as a picture (SVG)"),
            cx,
        )
        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        let place = self.place(cx).map(|(place, code)| {
            row()
                .id("drawing-place")
                .min_w_0()
                .gap(u(10.))
                .px(u(14.))
                .h(u(30.))
                .border_t_1()
                .border_color(c(look.line))
                .child(text(place, 12., look.muted).flex_none())
                .child(
                    text(code, 12.5, look.fg)
                        .font(look.code_font.clone())
                        .min_w_0()
                        .truncate(),
                )
        });
        column()
            .flex_none()
            .border_b_1()
            .border_color(c(look.line))
            .child(
                row()
                    .h(u(40.))
                    .px(u(10.))
                    .gap(u(2.))
                    .child(first.on_click(go(0)))
                    .child(before.on_click(go(step.saturating_sub(1))))
                    .child(play.on_click(cx.listener(|this, _, _, cx| {
                        if this.count > 1 && !this.was_going {
                            this.play(cx);
                        }
                    })))
                    .child(next.on_click(go(step + 1)))
                    .child(end.on_click(go(last)))
                    .child(
                        div().flex_1().min_w(u(60.)).px(u(12.)).child(
                            Slider::new(&self.slider)
                                .accessibility_label(t("Step"))
                                .disabled(is_going || last == 0),
                        ),
                    )
                    .child(text(count, 12.5, look.muted).flex_none())
                    .child(speed)
                    .child(again)
                    .when(!is_going, |bar| bar.child(save)),
            )
            .children(place)
    }

    /// What isn't in the drawing.
    fn note(&self, cx: &App) -> Option<String> {
        let debugger = self.debugger.read(cx);
        let recording = debugger.recording();
        let step = recording.steps.get(self.step)?;
        let mut notes = Vec::new();
        if step.moment.left_out > 0 {
            let count = step.moment.left_out;
            notes.push(plural(
                count,
                "{count} function that waits is left out.",
                "{count} functions that wait are left out.",
                &[],
            ));
        }
        if step.moment.is_cut {
            notes.push(t("There is more in the memory than fits here.").to_owned());
        }
        if self.step + 1 == self.count {
            match recording.progress {
                Progress::Full => notes.push(t!(
                    "The recording ends here: it keeps at most {MOST_STEPS} steps.",
                    MOST_STEPS
                )),
                Progress::Broken if debugger.state().is_some() => {
                    notes.push(t("The program stopped here.").to_owned());
                }
                Progress::Broken => notes.push(t("The program was stopped here.").to_owned()),
                _ => {}
            }
        }
        (!notes.is_empty()).then(|| notes.join(" "))
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let state = self.debugger.read(cx).state();
        if state.is_some() {
            let words = match self.was_going {
                true => t("Recording…"),
                false => t("The memory shows here when the program stops."),
            };
            return row()
                .flex_1()
                .justify_center()
                .child(text(words, 13., look.muted));
        }
        let about = t(
            "Record a run to see every step of your program: its variables, what its \
                     pointers lead to, and memory that nobody frees. You can go back and forth \
                     as you like.",
        );
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(u(14.))
            .p(u(24.))
            .child(icon("waypoints", 30., look.accent))
            .child(text(t("Watch the memory"), 16., look.fg).font_weight(FontWeight::SEMIBOLD))
            .child(
                paragraph(about, 13., look.muted)
                    .max_w(u(400.))
                    .text_center(),
            )
            .child(
                main_button("drawing-record", "circle-dot-dashed", t("Record a run"), cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawingEvent::Record))),
            )
            .child(
                paragraph(
                    t("It also follows a program that you debug: each stop becomes a step."),
                    12.,
                    look.hint,
                )
                .max_w(u(400.))
                .text_center(),
            )
    }

    /// The whole value under the pointer.
    fn render_hint(&self, cx: &App) -> Option<Div> {
        let look = look(cx);
        let item = self.drawing.items.get(self.hovered?)?;
        let bounds = self.sheet.bounds.get();
        let view = self.sheet.view(bounds, cx);
        let at = view.at((item.x, item.y + item.height)) - bounds.origin;
        let left = at.x.min(bounds.size.width - px(180. * zoom(cx)));
        let lines = item
            .about
            .lines()
            .map(|line| paragraph(line.to_owned(), 12., look.fg).font(look.code_font.clone()));
        Some(
            column()
                .absolute()
                .left(left.max(px(4.)))
                .top(at.y + px(5. * zoom(cx)))
                .max_w(u(420.))
                .px(u(9.))
                .py(u(5.))
                .rounded(u(7.))
                .bg(look.floating())
                .border_1()
                .border_color(c(look.line))
                .children(lines),
        )
    }

    fn render_picture(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let this = cx.entity();
        let bounds = self.sheet.bounds.clone();
        let draw = canvas(
            {
                let this = this.clone();
                move |now, _, cx| {
                    bounds.set(now);
                    this.update(cx, |this, cx| {
                        if this.put(cx) {
                            cx.notify();
                        }
                    });
                }
            },
            move |bounds, (), window, cx| {
                this.update(cx, |this, cx| this.draw(bounds, window, cx));
            },
        );
        let note = self.note(cx).map(|note| {
            row()
                .absolute()
                .right(u(12.))
                .bottom(u(12.))
                .max_w(relative(0.6))
                .px(u(10.))
                .py(u(6.))
                .gap(u(8.))
                .rounded(u(9.))
                .bg(c(look.panel))
                .border_1()
                .border_color(c(look.line))
                .child(icon("info", 13., look.muted))
                .child(paragraph(note, 12., look.muted).min_w_0())
        });
        let words = t!(
            "The memory at step {step} of {count}, with {cards} blocks",
            step = self.step + 1,
            count = self.count,
            cards = self.drawing.cards.len()
        );
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .id("drawing")
                    .role(Role::Image)
                    .aria_label(words)
                    .track_focus(&self.focus)
                    .size_full()
                    .map(|area| match self.drag {
                        Some(_) => area.cursor_grabbing(),
                        None => area.cursor_grab(),
                    })
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
                    .on_mouse_move(cx.listener(|this, event, _, cx| {
                        this.follow_pointer(event, cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.drag = None;
                            cx.notify();
                        }),
                    )
                    .on_scroll(cx.listener(|this, event, _, cx| {
                        cx.stop_propagation();
                        this.hovered = None;
                        this.sheet.scroll(event, cx);
                        cx.notify();
                    }))
                    .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                        this.sheet.zoom_at(event.position, 1. + event.delta, cx);
                        cx.notify();
                    }))
                    .child(draw.size_full()),
            )
            .child(self.sheet.controls(|this: &mut Self| &mut this.sheet, cx))
            .children(note)
            .children(self.render_hint(cx))
    }
}

impl Render for DrawingPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.arrange(cx);
        let page = column().size_full().on_key_down(cx.listener(Self::on_key));
        match self.count {
            0 => page.track_focus(&self.focus).child(self.render_empty(cx)),
            _ => page
                .child(self.render_bar(window, cx))
                .child(self.render_picture(cx)),
        }
    }
}
