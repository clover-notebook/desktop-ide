//! Shows where everything is, one part of the window after the other. The rest is
//! darker and waits, so nothing changes by accident.

mod place;
mod steps;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use clover_settings::commands::Command;
use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::component::FocusTrapElement;
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u, zoom};
use crate::preferences::shortcut;
use crate::sides::Sides;
use crate::widgets::{column, icon, icon_button, logo, main_button, paragraph, quiet_button};
use crate::widgets::{row, text};
use place::Scene;
use steps::STEPS;

pub use steps::{Opens, Spot};

/// How long the light takes from one part to the next at normal speed.
const MOVE: Duration = Duration::from_millis(220);

/// Where the parts are in the picture that is being drawn. It only exists while
/// the tour is open.
#[derive(Clone, Default)]
struct Spots(Rc<RefCell<HashMap<Spot, Bounds<Pixels>>>>);

impl Global for Spots {}

pub fn is_open(cx: &App) -> bool {
    cx.has_global::<Spots>()
}

/// Tells the tour where the element is that gets this as a child.
pub fn mark(spot: Spot, cx: &App) -> Option<impl IntoElement + use<>> {
    let spots = cx.try_global::<Spots>()?.clone();
    let note = move |bounds: Bounds<Pixels>, _: &mut Window, _: &mut App| {
        spots.0.borrow_mut().insert(spot, bounds);
    };
    let note = canvas(note, |_, _, _, _| {});
    Some(note.absolute().top_0().left_0().size_full())
}

pub enum TourEvent {
    /// Another stop, which may need a panel.
    Moved,
    End,
    /// It ends with this.
    Run(Command),
}

/// The way of the light, kept from one picture to the next.
#[derive(Default)]
struct Movement {
    index: usize,
    from: Option<Scene>,
    started: Option<Instant>,
    shown: Scene,
}

impl Movement {
    /// What to draw now, and whether it still moves.
    fn scene(&mut self, index: usize, to: Scene, time: Duration) -> (Scene, bool) {
        if self.index != index {
            self.index = index;
            // Nothing was lit at the end, so there is nothing to come from.
            let from = std::mem::take(&mut self.shown);
            self.from = (!from.boxes.is_empty() && !to.boxes.is_empty()).then_some(from);
            self.started = Some(Instant::now());
        }
        let passed = self.started.map(|started| started.elapsed());
        self.shown = match (&self.from, passed) {
            (Some(from), Some(passed)) if passed < time => {
                from.towards(&to, passed.as_secs_f32() / time.as_secs_f32())
            }
            _ => {
                self.from = None;
                to
            }
        };
        (self.shown.clone(), self.from.is_some())
    }
}

pub struct Tour {
    index: usize,
    focus: FocusHandle,
    next: FocusHandle,
    movement: Rc<RefCell<Movement>>,
}

impl EventEmitter<TourEvent> for Tour {}

impl Tour {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(Spots::default());
        cx.on_release(|_, cx| {
            cx.remove_global::<Spots>();
        })
        .detach();
        let next = cx.focus_handle().tab_stop(true);
        window.focus(&next, cx);
        Self {
            index: 0,
            focus: cx.focus_handle(),
            next,
            movement: Rc::default(),
        }
    }

    /// What this stop needs open.
    pub fn opens(&self) -> Option<Opens> {
        STEPS[self.index].opens
    }

    fn go(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let index = if forward {
            (self.index + 1).min(STEPS.len() - 1)
        } else {
            self.index.saturating_sub(1)
        };
        if index != self.index {
            self.index = index;
            // The button with the keyboard may be gone at the next stop.
            window.focus(&self.next, cx);
            cx.emit(TourEvent::Moved);
            cx.notify();
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(TourEvent::End),
            "right" | "down" | "pagedown" => self.go(true, window, cx),
            "left" | "up" | "pageup" => self.go(false, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_card(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = look(cx).clone();
        let step = &STEPS[self.index];
        let is_last = self.index + 1 == STEPS.len();
        let words = step.words(step.keys.and_then(|command| shortcut(command, cx)));
        let count = t!(
            "{index} of {all}",
            index = self.index + 1,
            all = STEPS.len()
        );
        let close = icon_button("end-tour", "x", t("End the tour"), cx)
            .tab_index(0)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(TourEvent::End)));
        let back = (self.index > 0).then(|| {
            quiet_button("back", "arrow-left", t("Back"), cx)
                .tab_index(0)
                .on_click(cx.listener(|this, _, window, cx| this.go(false, window, cx)))
        });
        let next = main_button(
            "next",
            "",
            if is_last {
                t("Start coding")
            } else {
                t("Next")
            },
            cx,
        )
        .track_focus(&self.next)
        .when(!is_last, |next| {
            next.child(icon("arrow-right", 14., look.on_solid))
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            if is_last {
                cx.emit(TourEvent::End);
            } else {
                this.go(true, window, cx);
            }
        }));
        let part = (self.index + 1) as f32 / STEPS.len() as f32;
        let progress = div()
            .w_full()
            .h(u(3.))
            .rounded(u(2.))
            .bg(c(look.line))
            .child(
                div()
                    .h_full()
                    .w(relative(part))
                    .rounded(u(2.))
                    .bg(c(look.accent)),
            );
        column()
            .id("tour-card")
            .occlude()
            .w(u(350.))
            .max_w_full()
            .p(u(16.))
            .pt(u(10.))
            .rounded(u(13.))
            .bg(look.floating())
            .border_1()
            .border_color(c(look.line))
            .shadow_lg()
            .role(Role::Dialog)
            .aria_label(format!("{}. {words}", t(step.title)))
            .child(
                row()
                    .justify_between()
                    .me(u(-6.))
                    .child(text(count, 11.5, look.muted))
                    .child(close),
            )
            .child(text(t(step.title), 15.5, look.fg).font_weight(FontWeight::SEMIBOLD))
            .child(paragraph(words, 13., look.soft).mt(u(5.)))
            .when(is_last, |card| card.child(tutorials(&look, cx)))
            .child(progress.mt(u(15.)).mb(u(13.)))
            .child(row().at_end().gap(u(8.)).children(back).child(next))
    }
}

/// Both open a new file, which is why they are blue here as on the start page.
fn tutorials(look: &Look, cx: &mut Context<Tour>) -> Div {
    let tutorial = |words: &'static str, command: Command, cx: &mut Context<Tour>| {
        let hover = c(look.hover);
        let fg = c(look.fg);
        row()
            .id(command.id())
            .tab_index(0)
            .gap(u(10.))
            .h(u(36.))
            .px(u(11.))
            .rounded(u(8.))
            .border_1()
            .border_color(c(look.line))
            .hover(move |style| style.bg(hover))
            .focus_visible(move |style| style.border_color(fg))
            .role(Role::Button)
            .aria_label(words)
            .child(icon("graduation-cap", 16., blue(look)))
            .child(text(words, 13., look.fg))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(TourEvent::Run(command))))
    };
    column()
        .mt(u(12.))
        .gap(u(7.))
        .child(tutorial(t("Source file tutorial"), Command::Tutorial, cx))
        .child(tutorial(
            t("Notebook tutorial"),
            Command::NotebookTutorial,
            cx,
        ))
}

/// The color of what helps people who are lost.
pub fn blue(look: &Look) -> Color {
    Color(if look.dark { 0x6cb6_ffff } else { 0x0b69_c7ff })
}

impl Render for Tour {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut card = self.render_card(cx).into_any_element();
        let spots = cx.global::<Spots>().clone();
        let movement = self.movement.clone();
        let index = self.index;
        let (zoom, accent) = (zoom(cx), c(look(cx).accent));
        let time = match cx.reduce_motion() {
            true => Duration::ZERO,
            false => MOVE.mul_f32(look(cx).motion),
        };
        let place = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            // Everything else was placed before this, in the same picture.
            let found = std::mem::take(&mut *spots.0.borrow_mut());
            let step = &STEPS[index];
            let parts = step.show.iter().filter_map(|choices| {
                choices.iter().find_map(|spot| {
                    let room = if spot.is_large() { 0. } else { 4. * zoom };
                    place::lit(*found.get(spot)?, px(room), bounds.size)
                })
            });
            let boxes = place::joined(parts);
            let space = bounds.size.map(AvailableSpace::Definite);
            let size = card.layout_as_root(space, window, cx);
            let gap = px(14. * zoom);
            let origin = place::card(&boxes, size, bounds.size, gap, step.beside);
            let to = Scene {
                boxes,
                card: origin,
            };
            let (scene, moves) = movement.borrow_mut().scene(index, to, time);
            if moves {
                window.request_animation_frame();
            }
            card.prepaint_at(scene.card, window, cx);
            (card, scene.boxes)
        };
        let draw = move |bounds: Bounds<Pixels>,
                         (mut card, boxes): (AnyElement, Vec<Bounds<Pixels>>),
                         window: &mut Window,
                         cx: &mut App| {
            let radius = px(8. * zoom);
            if let Some(shade) = shade(bounds, &boxes, radius) {
                window.paint_path(shade, rgba(0x0508_0f99));
            }
            for lit in boxes {
                let ring = outline(lit, accent, BorderStyle::Solid);
                let ring = ring.corner_radii(radius).border_widths(px(2. * zoom));
                window.paint_quad(ring);
            }
            card.paint(window, cx);
        };
        div()
            .track_focus(&self.focus)
            .key_context("Tour")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_key_down(cx.listener(Self::on_key))
            .child(canvas(place, draw).size_full())
            .focus_trap("tour", &self.focus)
    }
}

/// The whole window without the parts that are lit.
fn shade(window: Bounds<Pixels>, lit: &[Bounds<Pixels>], radius: Pixels) -> Option<Path> {
    let mut path = PathBuilder::fill();
    rounded(&mut path, window, px(0.));
    for part in lit {
        // A path that is inside another one cuts a hole.
        rounded(&mut path, *part, radius);
    }
    path.build().ok()
}

fn rounded(path: &mut PathBuilder, area: Bounds<Pixels>, radius: Pixels) {
    let radius = radius.min(area.size.width / 2.).min(area.size.height / 2.);
    let (left, top, right, bottom) = (area.left(), area.top(), area.right(), area.bottom());
    path.move_to(point(left + radius, top));
    path.line_to(point(right - radius, top));
    path.curve_to(point(right, top + radius), point(right, top));
    path.line_to(point(right, bottom - radius));
    path.curve_to(point(right - radius, bottom), point(right, bottom));
    path.line_to(point(left + radius, bottom));
    path.curve_to(point(left, bottom - radius), point(left, bottom));
    path.line_to(point(left, top + radius));
    path.curve_to(point(left + radius, top), point(left, top));
    path.close();
}

/// Offers the tour in a corner at the first start, without taking the keyboard.
pub fn invitation(
    accept: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    decline: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    let question = t(
        "Would you like a short tour of where everything is? You can also take it later, from this page.",
    );
    let answers = row()
        .mt(u(13.))
        .gap(u(8.))
        .child(main_button("take-tour", "", t("Show me around"), cx).on_click(accept))
        .child(quiet_button("no-tour", "", t("No, thanks"), cx).on_click(decline));
    row()
        .id("invitation")
        .occlude()
        .items_start()
        .gap(u(14.))
        .w(u(370.))
        .p(u(16.))
        .rounded(u(13.))
        .bg(look.floating())
        .border_1()
        .border_color(c(look.line))
        .shadow_lg()
        .child(logo(30., cx))
        .child(
            column()
                .flex_1()
                .min_w_0()
                .child(
                    text(t("Welcome to Clover Notebook"), 14.5, look.fg)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(paragraph(question, 12.5, look.soft).mt(u(4.)))
                .child(answers),
        )
}
