//! The window that asks what belongs to a program before it goes to other people.

use std::rc::Rc;

use clover_parcel::{Content, Needs};
use clover_words::{plural, t};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable, WindowExt};
use gpui_kit::{prelude::*, *};

use crate::ask::failed;
use crate::look::{look, u, zoom};
use crate::profiler::size;
use crate::repository_form::{buttons, part};
use crate::widgets::{Titled, column, icon, paragraph, quiet_button, row, text};

/// What is known about a program that was just built.
pub struct Found {
    pub name: String,
    pub contents: Vec<Content>,
    pub needs: Needs,
    /// Libraries whose license comes along.
    pub licensed: Vec<String>,
}

struct ParcelForm {
    name: Entity<InputState>,
    found: Found,
    chosen: Vec<bool>,
}

/// What the person decided: a name, and what comes along.
pub struct Choice {
    pub name: String,
    pub contents: Vec<String>,
}

/// A few names in one line. More of them help nobody.
fn short_list(names: &[String]) -> String {
    const MOST: usize = 5;
    let mut words = names[..names.len().min(MOST)].join(", ");
    if names.len() > MOST {
        words += &t!(" and {more} more", more = names.len() - MOST);
    }
    words
}

impl ParcelForm {
    fn choice(&self, cx: &App) -> Result<Choice, String> {
        let name = self.name.read(cx).value().trim().to_owned();
        if let Some(problem) = clover_workspace::names::problem(&name) {
            return Err(problem.into());
        }
        let chosen = self.found.contents.iter().zip(&self.chosen);
        Ok(Choice {
            name,
            contents: chosen
                .filter(|it| *it.1)
                .map(|it| it.0.name.clone())
                .collect(),
        })
    }

    fn render_contents(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let lines = self.found.contents.iter().enumerate().map(|(index, it)| {
            let files = plural(it.files, "{count} file", "{count} files", &[]);
            let facts = match it.is_folder {
                true => format!("{files}, {}", size(it.bytes)),
                false => size(it.bytes),
            };
            let used = it
                .is_used
                .then(|| text(t("Named in your code"), 12., look.accent).flex_shrink_0());
            row()
                .gap(u(10.))
                .h(u(28.))
                .child(
                    Checkbox::new(("content", index))
                        .small()
                        .checked(self.chosen[index])
                        .on_click(cx.listener(move |this, is_on: &bool, _, cx| {
                            this.chosen[index] = *is_on;
                            cx.notify();
                        })),
                )
                .child(icon(
                    if it.is_folder { "folder" } else { "file" },
                    15.,
                    look.muted,
                ))
                .child(text(it.name.clone(), 13., look.fg).min_w_0().truncate())
                .child(text(facts, 12., look.muted).flex_shrink_0())
                .child(div().flex_1())
                .children(used)
        });
        div()
            .id("contents")
            .max_h(u(250.))
            .overflow_y_scroll()
            .children(lines.collect::<Vec<_>>())
    }
}

impl Render for ParcelForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let has_all = self.chosen.iter().all(|it| *it);
        let all = (self.chosen.len() > 1).then(|| {
            let words = if has_all { t("None") } else { t("All") };
            quiet_button("all-contents", "", words, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.chosen.fill(!has_all);
                    cx.notify();
                },
            ))
        });
        let contents = match self.found.contents.is_empty() {
            true => paragraph(
                t("Beside its code, this project has no files that a program could open."),
                12.5,
                look.muted,
            )
            .into_any_element(),
            false => column()
                .gap(u(5.))
                .child(
                    row()
                        .justify_between()
                        .child(text(
                            t("Files that the program opens while it runs"),
                            12.5,
                            look.soft,
                        ))
                        .children(all),
                )
                .child(self.render_contents(cx))
                .into_any_element(),
        };
        let mut notes = Vec::new();
        let libraries = &self.found.needs.libraries;
        if !libraries.is_empty() {
            let names = libraries.iter().filter_map(|path| path.file_name());
            let names: Vec<_> = names.map(|it| it.to_string_lossy().into_owned()).collect();
            let list = short_list(&names);
            notes.push(t!("Libraries that come along: {list}", list));
        }
        if !self.found.licensed.is_empty() {
            let list = short_list(&self.found.licensed);
            notes.push(t!(
                "The licenses of {list} come along, as they ask for.",
                list
            ));
        }
        if !self.found.needs.missing.is_empty() {
            let list = short_list(&self.found.needs.missing);
            notes.push(t!("The other computer needs these itself: {list}", list));
        }
        let system = match std::env::consts::OS {
            "windows" => "Windows",
            "macos" => "macOS",
            _ => "Linux",
        };
        notes.push(t!(
            "It starts on computers with {system}. For other systems, pack it on one of them.",
            system
        ));
        let notes = notes
            .into_iter()
            .map(|words| paragraph(words, 12.5, look.muted));
        column()
            .gap(u(16.))
            .child(part(
                t("Name of the program"),
                Input::new(&self.name).aria_label(t("Name of the program")),
                cx,
            ))
            .child(contents)
            .child(column().gap(u(6.)).children(notes.collect::<Vec<_>>()))
    }
}

pub fn open(
    found: Found,
    done: impl Fn(Choice, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let done = Rc::new(done);
    let name = cx.new(|cx| InputState::new(window, cx).default_value(found.name.clone()));
    let first = name.clone();
    let form = cx.new(|_| ParcelForm {
        name,
        chosen: found.contents.iter().map(|it| it.is_used).collect(),
        found,
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let choice = match form.read(cx).choice(cx) {
                    Ok(choice) => choice,
                    Err(problem) => {
                        failed(problem, window, cx);
                        return false;
                    }
                };
                let done = done.clone();
                window.defer(cx, move |window, cx| done(choice, window, cx));
                true
            }
        };
        let enter = act.clone();
        dialog
            .w(px(600. * zoom(cx)))
            .titled(t("Pack the program for others"))
            .child(form.clone())
            .footer(buttons(t("Save as ZIP file…"), act, cx))
            .on_ok(move |_, window, cx| enter(window, cx))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |name, cx| name.focus(window, cx));
    });
}
