//! The user's own colors for the theme in use.

use std::collections::BTreeMap;

use clover_settings::colors::{CHOICES, hard_to_read};
use clover_settings::themes::Color;
use clover_settings::vscode::{self, Found};
use clover_words::t;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::{prelude::*, *};

use crate::ask::{failed, no_file_window};
use crate::look::{self, c, look, u};
use crate::preferences::{Preferences, change, settings};
use crate::sides::Sides;
use crate::widgets::{Reachable, column, icon_button, paragraph, quiet_button, row, text};

pub struct ColorSettings {
    /// In the order of the choices.
    pickers: Vec<Entity<ColorPickerState>>,
    /// Themes for VS Code to choose from, once someone asked for them.
    themes: Option<Vec<Found>>,
    /// The person's own colors of a theme, from before one of those took their place.
    before: Option<(String, BTreeMap<String, String>)>,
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
            themes: None,
            before: None,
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

impl ColorSettings {
    fn look_for_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = cx
            .background_executor()
            .spawn(async { std::env::home_dir().map(|home| vscode::installed(&home)) });
        cx.spawn_in(window, async move |this, cx| {
            let found = search.await.unwrap_or_default();
            let _ = this.update_in(cx, |this, window, cx| {
                // Without VS Code on this computer there is only the file to choose.
                if found.is_empty() {
                    this.choose_file(window, cx);
                } else {
                    this.themes = Some(found);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = match answer.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    let _ = cx.update(|window, cx| no_file_window(&error, window, cx));
                    None
                }
                _ => None,
            };
            let Some(path) = path else {
                return;
            };
            let reading = cx
                .background_executor()
                .spawn(async move { vscode::of_file(&path) });
            let found = reading.await;
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(new) => {
                    if let [theme] = &new[..] {
                        this.take(theme, cx);
                    }
                    let themes = this.themes.get_or_insert_default();
                    themes.retain(|theme| new.iter().all(|new| new.name != theme.name));
                    themes.splice(0..0, new);
                    cx.notify();
                }
                Err(problem) => failed(problem, window, cx),
            });
        })
        .detach();
    }

    /// Gives the theme in use these colors.
    fn take(&mut self, theme: &Found, cx: &mut Context<Self>) {
        let id = settings(cx).theme(look::system_is_dark(cx)).id.clone();
        if self.before.as_ref().is_none_or(|(theme, _)| *theme != id) {
            let own = settings(cx).appearance.theme_colors.get(&id).cloned();
            self.before = Some((id.clone(), own.unwrap_or_default()));
        }
        let colors = theme.colors.clone();
        change(cx, |values| {
            values.appearance.theme_colors.insert(id, colors);
        });
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        let Some((id, own)) = self.before.take() else {
            return;
        };
        change(cx, |values| {
            let all = &mut values.appearance.theme_colors;
            match own.is_empty() {
                true => all.remove(&id),
                false => all.insert(id, own),
            };
        });
    }

    /// The themes that were found, each in its own colors.
    fn themes(&self, own: &BTreeMap<String, String>, cx: &mut Context<Self>) -> Option<Div> {
        let look = look(cx).clone();
        let themes = self.themes.as_ref()?;
        let tiles = themes.iter().enumerate().map(|(index, theme)| {
            let color = |key: &str| {
                let color = theme.colors.get(key).and_then(|text| Color::parse(text));
                color.unwrap_or(look.fg)
            };
            let dots = ["keyword", "type", "fn", "string"].map(|key| {
                div()
                    .size(u(8.))
                    .rounded_full()
                    .flex_none()
                    .bg(c(color(key)))
            });
            let is_used = *own == theme.colors;
            let edge = if is_used { look.accent } else { look.line };
            row()
                .id(("vscode-theme", index))
                .role(Role::Button)
                .reachable(cx)
                .aria_label(theme.name.clone())
                .h(u(32.))
                .px(u(11.))
                .gap(u(5.))
                .rounded(u(8.))
                .border_1()
                .border_color(c(edge))
                .bg(c(color("bg")))
                .cursor_pointer()
                .child(
                    div()
                        .pe(u(4.))
                        .child(text(theme.name.clone(), 13., color("fg"))),
                )
                .children(dots)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let theme = this.themes.as_ref().and_then(|themes| themes.get(index));
                    if let Some(theme) = theme.cloned() {
                        this.take(&theme, cx);
                    }
                }))
        });
        let choose = quiet_button("choose-theme", "folder-open", t("Choose a file…"), cx)
            .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx)));
        let list = div()
            .id("vscode-themes")
            .max_h(u(230.))
            .overflow_y_scroll()
            .child(row().flex_wrap().gap(u(8.)).children(tiles));
        let end = row().gap(u(8.)).child(choose).when_some(
            self.before.as_ref().filter(|(_, before)| before != own),
            |line, _| {
                let button = quiet_button("theme-before", "undo-2", t("Back to before"), cx);
                line.child(button.on_click(cx.listener(|this, _, _, cx| this.go_back(cx))))
            },
        );
        Some(column().w_full().gap(u(10.)).child(list).child(end))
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
        let themes = self.themes(&own, cx);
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
                    .when(self.themes.is_none(), |line| {
                        let words = t("From a VS Code theme…");
                        let button = quiet_button("vscode-themes", "palette", words, cx);
                        line.child(button.on_click(
                            cx.listener(|this, _, window, cx| this.look_for_themes(window, cx)),
                        ))
                    })
                    .when(!own.is_empty(), |line| {
                        let button = quiet_button("reset-colors", "rotate-ccw", t("Reset all"), cx);
                        line.child(button.on_click(move |_, _, cx| {
                            change(cx, |values| {
                                values.appearance.theme_colors.remove(&id);
                            });
                        }))
                    }),
            )
            .children(themes)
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
