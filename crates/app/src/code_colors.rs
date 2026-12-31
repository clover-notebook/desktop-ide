//! Shows colors that are written in code in their own color, and the window that changes
//! one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use clover_settings::themes::Color as Paint;
use clover_values::colors::{self, About, Shade};
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{
    EditorState, Input, InputEvent, InputState, Rope, TextDecoration, TextDecorationCollection,
};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::{prelude::*, *};

use crate::ask::tell;
use crate::look::{Look, c, look, u, zoom};
use crate::preferences::{Preferences, settings};
use crate::repository_form::{buttons, part};
use crate::sides::Sides;
use crate::widgets::{Titled, column, row, text};

/// How long nobody types before the colors are looked for.
const PAUSE: Duration = Duration::from_millis(150);
/// Longer texts are data, and reading them again would be felt.
const LARGEST: usize = 1_000_000;
/// A table with thousands of colors would only slow the editor down.
const MOST: usize = 3000;

/// The marks of every open editor, which move with its text.
#[derive(Default)]
struct Shown(HashMap<EntityId, TextDecorationCollection>);

impl Global for Shown {}

/// What is known about the file or notebook of an editor.
pub type Ask = Rc<dyn Fn(&App) -> About>;

fn paint(shade: Shade) -> Paint {
    let part = |value: f64| (value.clamp(0., 1.) * 255.).round() as u32;
    Paint(
        part(shade.red) << 24 | part(shade.green) << 16 | part(shade.blue) << 8 | part(shade.alpha),
    )
}

/// The color itself, with letters that can be read on it.
fn style(shade: Shade, look: &Look) -> HighlightStyle {
    let paint = paint(shade);
    let behind = look.palette.bg.mix(paint, shade.alpha as f32);
    let (light, dark) = (Paint(0xffff_ffff), Paint(0x0000_00ff));
    let is_dark = behind.contrast(light) > behind.contrast(dark);
    HighlightStyle {
        color: Some(c(if is_dark { light } else { dark })),
        background_color: Some(c(paint)),
        ..Default::default()
    }
}

/// Keeps the colors in an editor visible.
pub fn follow(editor: &Entity<EditorState>, ask: Ask, cx: &mut App) {
    let marks = editor.update(cx, |editor, cx| {
        editor.create_decorations_collection(Vec::new(), cx)
    });
    let id = editor.entity_id();
    cx.default_global::<Shown>().0.insert(id, marks.clone());
    cx.observe_release(editor, move |_, cx| {
        cx.default_global::<Shown>().0.remove(&id);
    })
    .detach();
    // Another look drops the one that waits.
    let reading = Rc::new(RefCell::new(None::<Task<()>>));
    let read = move |editor: &Entity<EditorState>, pause: Duration, cx: &mut App| {
        if !settings(cx).editor.show_colors {
            reading.borrow_mut().take();
            return marks.set(Vec::new(), cx);
        }
        let weak = editor.downgrade();
        let (marks, ask) = (marks.clone(), ask.clone());
        let work = cx.spawn(async move |cx| {
            cx.background_executor().timer(pause).await;
            let text = weak.read_with(cx, |editor, _| editor.text().clone());
            let Ok(text) = text else { return };
            if text.len() > LARGEST {
                return cx.update(|cx| marks.set(Vec::new(), cx));
            }
            let about = cx.update(|cx| ask(cx));
            let read = text.clone();
            let found = cx
                .background_executor()
                .spawn(async move { colors::find(&read.to_string(), about) })
                .await;
            cx.update(|cx| {
                // With another text, the next look at it is already waiting.
                let is_same = weak.read_with(cx, |editor, _| *editor.text() == text);
                if !is_same.unwrap_or(false) {
                    return;
                }
                let look = look(cx);
                let all = found.into_iter().take(MOST);
                let all = all.map(|it| TextDecoration::new(it.range, style(it.shade, look)));
                marks.set(all.collect(), cx);
            });
        });
        *reading.borrow_mut() = Some(work);
    };
    read(editor, Duration::ZERO, cx);
    let again = read.clone();
    cx.subscribe(editor, move |editor, event, cx| {
        if matches!(event, InputEvent::Change) {
            read(&editor, PAUSE, cx);
        }
    })
    .detach();
    // The theme and the setting.
    let weak = editor.downgrade();
    editor.update(cx, |_, cx| {
        let was_shown = std::cell::Cell::new(settings(cx).editor.show_colors);
        let look_again = {
            let (weak, again) = (weak.clone(), again.clone());
            move |cx: &mut App| {
                let (weak, again) = (weak.clone(), again.clone());
                cx.defer(move |cx| {
                    if let Some(editor) = weak.upgrade() {
                        again(&editor, Duration::ZERO, cx);
                    }
                });
            }
        };
        let theme = look_again.clone();
        cx.observe_global::<Look>(move |_, cx| theme(cx)).detach();
        cx.observe_global::<Preferences>(move |_, cx| {
            let is_shown = settings(cx).editor.show_colors;
            if was_shown.replace(is_shown) != is_shown {
                look_again(cx);
            }
        })
        .detach();
    });
}

/// Whether the cursor is on a color, so that something can be done with it.
pub fn is_at_cursor(editor: &Entity<EditorState>, cx: &App) -> bool {
    let Some(marks) = cx
        .try_global::<Shown>()
        .and_then(|shown| shown.0.get(&editor.entity_id()))
    else {
        return false;
    };
    let cursor = editor.read(cx).cursor();
    let mut all = marks.get_ranges(cx).into_iter();
    all.any(|range| range.start <= cursor && cursor <= range.end)
}

/// The window for the color at the cursor.
pub fn change(editor: &Entity<EditorState>, about: About, window: &mut Window, cx: &mut App) {
    let read = editor.read(cx);
    let (before, cursor) = (read.text().clone(), read.cursor());
    let code = before.to_string();
    let Some(color) = colors::at(&code, cursor, about) else {
        return tell(t("Put the cursor on a color first."), window, cx);
    };
    let form = cx.new(|cx| ColorForm::new(code, color, about, window, cx));
    let editor = editor.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, editor, before) = (form.clone(), editor.clone(), before.clone());
            move |window: &mut Window, cx: &mut App| {
                let form = form.read(cx);
                put(
                    &editor,
                    &before,
                    form.color.range.clone(),
                    form.code_now(),
                    window,
                    cx,
                );
                true
            }
        };
        dialog
            .w(px(440. * zoom(cx)))
            .titled(t("Change the color"))
            .child(form.clone())
            .footer(buttons(t("Change"), act.clone(), cx))
            .close_button(false)
            .on_ok(move |_, window, cx| act(window, cx))
    });
}

fn put(
    editor: &Entity<EditorState>,
    before: &Rope,
    range: std::ops::Range<usize>,
    code: String,
    window: &mut Window,
    cx: &mut App,
) {
    editor.update(cx, |editor, cx| {
        if editor.text() != before {
            return tell(t("The code changed meanwhile. Ask again."), window, cx);
        }
        let start = range.start;
        editor.set_selected_range(range, cx);
        editor.replace(code, window, cx);
        // On the color, so that it can be changed again.
        editor.set_selected_range(start..start, cx);
    });
}

/// What each slider changes.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Hue,
    Saturation,
    Lightness,
    Opacity,
}

impl Part {
    fn label(self) -> &'static str {
        match self {
            Self::Hue => t("Hue"),
            Self::Saturation => t("Saturation"),
            Self::Lightness => t("Lightness"),
            Self::Opacity => t("Opacity"),
        }
    }

    fn get(self, color: Hsla) -> f32 {
        match self {
            Self::Hue => color.h,
            Self::Saturation => color.s,
            Self::Lightness => color.l,
            Self::Opacity => color.a,
        }
    }

    fn with(self, mut color: Hsla, value: f32) -> Hsla {
        *match self {
            Self::Hue => &mut color.h,
            Self::Saturation => &mut color.s,
            Self::Lightness => &mut color.l,
            Self::Opacity => &mut color.a,
        } = value;
        color
    }
}

struct ColorForm {
    code: String,
    color: colors::Color,
    about: About,
    now: Hsla,
    sliders: Vec<(Part, Entity<SliderState>)>,
    /// `#ff8800`, for a color from elsewhere.
    words: Entity<InputState>,
    _changes: Vec<Subscription>,
}

fn written(color: Hsla, has_alpha: bool) -> String {
    let color = Rgba::from(color);
    let part = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    let (red, green, blue) = (part(color.r), part(color.g), part(color.b));
    let mut text = format!("#{red:02x}{green:02x}{blue:02x}");
    if has_alpha {
        text += &format!("{:02x}", part(color.a));
    }
    text
}

impl ColorForm {
    fn new(
        code: String,
        color: colors::Color,
        about: About,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let now = c(paint(color.shade));
        let mut parts = vec![Part::Hue, Part::Saturation, Part::Lightness];
        if color.has_alpha {
            parts.push(Part::Opacity);
        }
        let mut changes = Vec::new();
        let sliders = parts.into_iter().map(|part| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(1.)
                    .step(0.001)
                    .default_value(part.get(now))
            });
            changes.push(
                cx.subscribe_in(&slider, window, move |this, _, event, window, cx| {
                    if let SliderEvent::Change(value) = event {
                        this.now = part.with(this.now, value.end());
                        this.write_words(window, cx);
                        cx.notify();
                    }
                }),
            );
            (part, slider)
        });
        let sliders = sliders.collect();
        let words =
            cx.new(|cx| InputState::new(window, cx).default_value(written(now, color.has_alpha)));
        changes.push(
            cx.subscribe_in(&words, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read_words(window, cx);
                }
            }),
        );
        Self {
            code,
            color,
            about,
            now,
            sliders,
            words,
            _changes: changes,
        }
    }

    fn write_words(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = written(self.now, self.color.has_alpha);
        self.words
            .update(cx, |field, cx| field.set_value(text, window, cx));
    }

    /// Someone wrote a color. While it is unfinished, nothing changes.
    fn read_words(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.words.read(cx).value().trim().to_owned();
        // What a slider wrote comes back here, a little rounded.
        if text == written(self.now, self.color.has_alpha) {
            return;
        }
        let with_sign = format!("#{}", text.trim_start_matches('#'));
        let Some(mut read) = Paint::parse(&with_sign).map(c) else {
            return;
        };
        if !self.color.has_alpha {
            read.a = 1.;
        }
        self.now = read;
        for (part, slider) in &self.sliders {
            let value = part.get(read);
            slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
        cx.notify();
    }

    fn code_now(&self) -> String {
        let now = Rgba::from(self.now);
        let shade = Shade {
            red: now.r.into(),
            green: now.g.into(),
            blue: now.b.into(),
            alpha: now.a.into(),
        };
        // Moving the sliders back must not change a digit.
        if written(self.now, true) == written(c(paint(self.color.shade)), true) {
            return self.code[self.color.range.clone()].to_owned();
        }
        self.color.write(&self.code, shade, self.about)
    }

    fn render_slider(&self, part: Part, slider: &Entity<SliderState>, cx: &App) -> Div {
        let look = look(cx);
        // Between these, the colors go straight from one to the other.
        let steps = match part {
            Part::Hue => 6,
            Part::Lightness => 2,
            Part::Saturation | Part::Opacity => 1,
        };
        let color = |step: usize| {
            let value = step as f32 / steps as f32;
            match part {
                // Always all of them, also when the color is gray now.
                Part::Hue => hsla(value, 1., 0.5, 1.),
                Part::Opacity => part.with(self.now, value),
                _ => part.with(self.now, value).alpha(1.),
            }
        };
        let track = (0..steps).map(|step| {
            div()
                .flex_1()
                .h_full()
                .when(step == 0, |it| it.rounded_l(u(5.)))
                .when(step + 1 == steps, |it| it.rounded_r(u(5.)))
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(color(step), 0.),
                    linear_color_stop(color(step + 1), 1.),
                ))
        });
        let value = part.get(self.now);
        let value = match part {
            Part::Hue => format!("{:.0}°", value * 360.),
            _ => format!("{:.0} %", value * 100.),
        };
        row()
            .gap(u(12.))
            .child(text(part.label(), 12.5, look.soft).w(u(96.)).flex_none())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h(u(24.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .h(u(10.))
                            .flex()
                            .children(track),
                    )
                    .child(Slider::new(slider).flex_1().bg(transparent_black())),
            )
            .child(
                text(value, 12., look.muted)
                    .w(u(44.))
                    .flex_none()
                    .text_right(),
            )
    }
}

impl Render for ColorForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let before = c(paint(self.color.shade));
        let half = |color: Hsla, words: &'static str| {
            let shown = Rgba::from(color);
            let shade = Shade {
                red: shown.r.into(),
                green: shown.g.into(),
                blue: shown.b.into(),
                alpha: shown.a.into(),
            };
            let letters = style(shade, &look).color.unwrap_or_default();
            div()
                .flex_1()
                .h_full()
                .bg(color)
                .p(u(10.))
                .text_size(u(11.5))
                .text_color(letters.opacity(0.8))
                .child(words)
        };
        let sliders = self.sliders.iter();
        column()
            .gap(u(16.))
            .child(
                div()
                    .flex()
                    .h(u(76.))
                    .rounded(u(10.))
                    .border_1()
                    .border_color(c(look.edge))
                    .bg(c(look.bg))
                    .child(half(before, t("Before")).rounded_l(u(9.)))
                    .child(half(self.now, t("After")).rounded_r(u(9.))),
            )
            .child(
                column()
                    .gap(u(8.))
                    .children(sliders.map(|(part, slider)| self.render_slider(*part, slider, cx))),
            )
            .child(part(
                t("Or write it, such as #ff8800"),
                Input::new(&self.words)
                    .aria_label(t("Or write it, such as #ff8800"))
                    .font_family(look.code_font.family.clone()),
                cx,
            ))
            .child(part(
                t("In your code"),
                div()
                    .ps(u(12.))
                    .pe(u(12.))
                    .py(u(9.))
                    .rounded(u(8.))
                    .bg(c(look.hover))
                    .font(look.code_font.clone())
                    .text_size(u(12.5))
                    .text_color(c(look.fg))
                    .child(self.code_now()),
                cx,
            ))
    }
}
