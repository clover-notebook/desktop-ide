//! The windows for a new repository on GitHub, and for where to put a copy of one.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_github::repositories::{Wish, allowed_name};
use clover_words::t;
use clover_workspace::files::free_name;
use gpui_kit::component::WindowExt;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{prelude::*, *};

use crate::ask::no_file_window;
use crate::github::GitHub;
use crate::look::{c, look, u, zoom};
use crate::sides::Sides;
use crate::widgets::Titled;
use crate::widgets::{Reachable, column, main_button, paragraph, quiet_button, row, text};

struct NewForm {
    /// Has the organizations, maybe only a moment after the form opened.
    github: Entity<GitHub>,
    owner: usize,
    name: Entity<InputState>,
    description: Entity<InputState>,
    is_private: bool,
    has_readme: bool,
    problem: Option<&'static str>,
}

impl NewForm {
    fn wish(&mut self, cx: &mut Context<Self>) -> Option<Wish> {
        let name = allowed_name(&self.name.read(cx).value());
        if name.is_empty() {
            self.problem = Some(t("Give it a name with letters or digits."));
            cx.notify();
            return None;
        }
        Some(Wish {
            owner: self.github.read(cx).owners().get(self.owner)?.clone(),
            name,
            description: self.description.read(cx).value().trim().to_owned(),
            is_private: self.is_private,
            has_readme: self.has_readme,
        })
    }
}

/// Asks what a new repository should be like. One for the open project stays empty
/// at first, because the commits come from here.
pub fn new(
    project: Option<&str>,
    github: Entity<GitHub>,
    done: impl Fn(Wish, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = match project {
        Some(_) => t("Put this project on GitHub"),
        None => t("New repository"),
    };
    let name = allowed_name(project.unwrap_or_default());
    github.update(cx, |github, cx| {
        if github.repositories().is_none() && !github.is_loading() {
            github.load(cx);
        }
    });
    let form = NewForm {
        github: github.clone(),
        owner: 0,
        name: cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(name)
                .placeholder("my-project")
        }),
        description: cx
            .new(|cx| InputState::new(window, cx).placeholder(t("What it is, in a line"))),
        is_private: true,
        has_readme: project.is_none(),
        problem: None,
    };
    let first = form.name.clone();
    let form = cx.new(|cx| {
        cx.observe(&github, |_, _, cx| cx.notify()).detach();
        form
    });
    let done = Rc::new(done);
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let wish = form.update(cx, |form, cx| form.wish(cx));
                let is_done = wish.is_some();
                if let Some(wish) = wish {
                    let done = done.clone();
                    window.defer(cx, move |window, cx| done(wish, window, cx));
                }
                is_done
            }
        };
        let enter = act.clone();
        dialog
            .w(px(500. * zoom(cx)))
            .titled(title)
            .child(form.clone())
            .footer(buttons(t("Create"), act, cx))
            .close_button(false)
            .on_ok(move |_, window, cx| enter(window, cx))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

pub fn buttons(
    words: &'static str,
    act: impl Fn(&mut Window, &mut App) -> bool + 'static,
    cx: &App,
) -> Div {
    row()
        .at_end()
        .gap(u(8.))
        .pt(u(6.))
        .child(
            quiet_button("cancel", "", t("Cancel"), cx)
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            main_button("done", "", words, cx).on_click(move |_, window, cx| {
                if act(window, cx) {
                    window.close_dialog(cx);
                }
            }),
        )
}

pub fn part(words: impl Into<SharedString>, field: impl IntoElement, cx: &App) -> Div {
    column()
        .gap(u(5.))
        .child(text(words, 12.5, look(cx).soft))
        .child(field)
}

impl Render for NewForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let owners = self
            .github
            .read(cx)
            .owners()
            .into_iter()
            .enumerate()
            .map(|(index, owner)| {
                let is_on = index == self.owner;
                row()
                    .id(("owner", index))
                    .role(Role::RadioButton)
                    .reachable(cx)
                    .aria_label(owner.clone())
                    .h(u(28.))
                    .px(u(10.))
                    .rounded(u(7.))
                    .border_1()
                    .border_color(c(if is_on { look.accent } else { look.line }))
                    .child(text(
                        owner.clone(),
                        12.5,
                        if is_on { look.fg } else { look.soft },
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.owner = index;
                        cx.notify();
                    }))
            });
        let owners: Vec<_> = owners.collect();
        let given = self.name.read(cx).value().trim().to_owned();
        let real = allowed_name(&given);
        let other = (real != given && !real.is_empty()).then(|| {
            let words = t!("GitHub will call it {real}.", real);
            paragraph(words, 12., look.muted)
        });
        let private = Checkbox::new("private")
            .label(t("Private: only you, and people you invite, can see it"))
            .checked(self.is_private)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.is_private = *on;
                cx.notify();
            }));
        column()
            .gap(u(14.))
            .when(owners.len() > 1, |form| {
                form.child(part(
                    t("Owner"),
                    row().flex_wrap().gap(u(6.)).children(owners),
                    cx,
                ))
            })
            .child(
                part(t("Name"), Input::new(&self.name).aria_label(t("Name")), cx).children(other),
            )
            .child(part(
                t("Description"),
                Input::new(&self.description).aria_label(t("Description")),
                cx,
            ))
            .child(private)
            .children(
                self.problem
                    .map(|problem| paragraph(problem, 12.5, look.bad)),
            )
    }
}

struct PlaceForm {
    folder: Entity<InputState>,
    problem: Option<String>,
}

impl PlaceForm {
    fn place(&mut self, cx: &mut Context<Self>) -> Option<PathBuf> {
        let folder = PathBuf::from(self.folder.read(cx).value().trim());
        self.problem = if !folder.is_absolute() {
            Some(t("Write the whole path of the folder.").into())
        } else if has_something(&folder) {
            Some(t("There is already something in this folder. Choose another name.").into())
        } else {
            None
        };
        cx.notify();
        self.problem.is_none().then_some(folder)
    }
}

/// Lets someone choose a folder and writes it into a field, with `inside` for what
/// will be made in it.
pub fn browse(
    field: &Entity<InputState>,
    inside: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let answer = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    let field = field.clone();
    window
        .spawn(cx, async move |cx| {
            let answer = answer.await;
            let _ = cx.update(|window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(parent) = paths.first() {
                        let folder = match inside {
                            Some(name) => parent.join(name),
                            None => parent.clone(),
                        };
                        let folder = folder.display().to_string();
                        field.update(cx, |field, cx| field.set_value(folder, window, cx));
                    }
                }
                Ok(Err(error)) => no_file_window(&error, window, cx),
                _ => {}
            });
        })
        .detach();
}

/// A folder that isn't empty, or a file.
pub fn has_something(place: &Path) -> bool {
    match place.read_dir() {
        Ok(mut inside) => inside.next().is_some(),
        Err(_) => place.exists(),
    }
}

/// What a new folder is asked for.
pub struct Question {
    pub title: String,
    /// The usual name of the folder.
    pub name: String,
    pub detail: Option<String>,
    /// The words on the button.
    pub act: &'static str,
}

/// Asks for the new folder that a project comes into. `parent` is only proposed.
pub fn place(
    question: Question,
    parent: &Path,
    done: impl Fn(PathBuf, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let Question {
        title,
        name,
        detail,
        act: words,
    } = question;
    let folder = free_name(&parent.join(&name)).display().to_string();
    let form = cx.new(|cx| PlaceForm {
        folder: cx.new(|cx| InputState::new(window, cx).default_value(folder)),
        problem: None,
    });
    let first = form.read(cx).folder.clone();
    let done = Rc::new(done);
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let folder = form.update(cx, |form, cx| form.place(cx));
                let is_done = folder.is_some();
                if let Some(folder) = folder {
                    let done = done.clone();
                    window.defer(cx, move |window, cx| done(folder, window, cx));
                }
                is_done
            }
        };
        let (enter, name) = (act.clone(), name.clone());
        let look = look(cx);
        let read = form.read(cx);
        let (problem, browsed) = (read.problem.clone(), read.folder.clone());
        let field =
            row()
                .gap(u(8.))
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&read.folder).aria_label(t("Into this new folder"))),
                )
                .child(quiet_button("browse", "folder", t("Choose…"), cx).on_click(
                    move |_, window, cx| browse(&browsed, Some(name.clone()), window, cx),
                ));
        dialog
            .w(px(560. * zoom(cx)))
            .titled(title.clone())
            .child(
                column()
                    .gap(u(10.))
                    .children(
                        detail
                            .clone()
                            .map(|detail| paragraph(detail, 13., look.soft)),
                    )
                    .child(part(t("Into this new folder"), field, cx))
                    .children(problem.map(|problem| paragraph(problem, 12.5, look.bad))),
            )
            .footer(buttons(words, act, cx))
            .close_button(false)
            .on_ok(move |_, window, cx| enter(window, cx))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::fs;

    use super::*;

    #[test]
    fn only_takes_empty_folders() {
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join("été");
        assert!(!has_something(&place));
        fs::create_dir(&place).unwrap();
        assert!(!has_something(&place));
        fs::write(place.join("a.c"), "").unwrap();
        assert!(has_something(&place));
        assert!(has_something(&place.join("a.c")));
    }
}
