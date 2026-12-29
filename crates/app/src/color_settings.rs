//! The user's own colors for the theme in use.

use clover_settings::colors::{CHOICES, hard_to_read};
use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::{prelude::*, *};

use crate::look::{self, c, look, u};
use crate::preferences::{Preferences, change, settings};
use crate::widgets::{column, icon_button, paragraph, quiet_button, row, text};

pub struct ColorSettings {
    /// In the order of the choices.
    pickers: Vec<Entity<ColorPickerState>>,
    _events: Vec<Subscription>,
}

impl ColorSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut events = vec![
            cx.observe_global_in::<Preferences>(window, |this, window, cx| {
                this.follow(window, cx);
                cx.notify();
            }),
        ];
        let pickers = CHOICES.iter().map(|&(key, _)| {
            let picker = cx.new(|cx| ColorPickerState::new(window, cx));
            events.push(
                cx.subscribe(&picker, move |_, _, event: &ColorPickerEvent, cx| {
                    let ColorPickerEvent::Change(Some(color)) = event else {
                        return;
                    };
                    let color = Some(Color(Rgba::from(*color).into()));
                    set(key, color, cx);
                }),
            );
            picker
        });
        let pickers = pickers.collect();
        let mut this = Self {
            pickers,
            _events: events,
        };
        this.follow(window, cx);
        this
    }

    /// Shows the colors in use, also after another theme was chosen.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (_, palette) = settings(cx).palette(look::system_is_dark(cx));
        for (picker, (key, _)) in self.pickers.iter().zip(CHOICES) {
            // The button has the chosen accent, and text a more readable one.
            let key = if key == "accent" { "solid" } else { key };
            let Some(color) = palette.get(key) else {
                continue;
            };
            picker.update(cx, |picker, cx| {
                let shown = picker.value().map(|shown| u32::from(Rgba::from(shown)));
                // Setting the same color again would disturb someone who drags.
                if shown != Some(color.0) {
                    picker.set_value(c(color), window, cx);
                }
            });
        }
    }
}

/// Changes a color of the theme in use, or takes it back.
fn set(key: &str, color: Option<Color>, cx: &mut App) {
    let theme = &settings(cx).theme(look::system_is_dark(cx)).id;
    change(cx, |values| values.set_color(theme, key, color));
}

impl Render for ColorSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let theme = settings(cx).theme(look::system_is_dark(cx));
        let own = settings(cx).appearance.theme_colors.get(&theme.id).cloned();
        let own = own.unwrap_or_default();
        let hard = hard_to_read(&look.palette);
        let choices = self
            .pickers
            .iter()
            .zip(CHOICES)
            .map(|(picker, (key, name))| {
                row()
                    .w(u(190.))
                    .h(u(34.))
                    .gap(u(10.))
                    .child(
                        // The background color would be invisible without a frame.
                        div()
                            .p(px(1.))
                            .rounded(u(8.))
                            .border_1()
                            .border_color(c(look.line))
                            .child(ColorPicker::new(picker).accessibility_label(t(name))),
                    )
                    .child(text(t(name), 13., look.fg))
                    .when(own.contains_key(key), |line| {
                        line.child(
                            icon_button(key, "rotate-ccw", t("Back to the color of the theme"), cx)
                                .size(u(22.))
                                .on_click(move |_, _, cx| set(key, None, cx)),
                        )
                    })
            });
        let about = t!(
            "These change {name}. Every theme keeps its own.",
            name = theme.name
        );
        let id = theme.id.clone();
        column()
            .w_full()
            .gap(u(10.))
            .child(
                row()
                    .h(u(30.))
                    .child(text(about, 13., look.muted))
                    .child(div().flex_1())
                    .when(!own.is_empty(), |line| {
                        let button = quiet_button("reset-colors", "rotate-ccw", t("Reset all"), cx);
                        line.child(button.on_click(move |_, _, cx| {
                            change(cx, |values| {
                                values.appearance.theme_colors.remove(&id);
                            });
                        }))
                    }),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap_x(u(16.))
                    .gap_y(u(4.))
                    .children(choices),
            )
            .when(!hard.is_empty(), |list| {
                let names = hard.join(", ");
                list.child(paragraph(
                    t!("Hard to read on this background: {names}.", names),
                    12.5,
                    look.warn,
                ))
            })
    }
}
