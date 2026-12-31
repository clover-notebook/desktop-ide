//! The windows for a new pull request or issue, and for merging.

use std::rc::Rc;

use clover_github::topics::{Kind, NewPull, Way};
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::sides::Sides;
use crate::widgets::Titled;
use crate::widgets::medium;
use crate::widgets::{Reachable, column, main_button, paragraph, quiet_button, row, text};

/// Longer lists of branches are searched by typing.
const MOST_CHOICES: usize = 6;

/// What a new topic starts with.
pub struct Start {
    pub kind: Kind,
    pub repository: String,
    pub title: String,
    pub text: String,
    /// The branch with the changes, for a pull request.
    pub from: String,
    pub into: String,
    /// The branches that it can go into.
    pub branches: Vec<String>,
}

struct NewForm {
    start: Start,
    title: Entity<InputState>,
    text: Entity<TextareaState>,
    into: Entity<InputState>,
    is_draft: bool,
    problem: Option<&'static str>,
}

impl NewForm {
    fn finish(&mut self, cx: &mut Context<Self>) -> Option<NewPull> {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let new = NewPull {
            title: value(&self.title),
            text: self.text.read(cx).value().trim().to_owned(),
            from: self.start.from.clone(),
            into: value(&self.into),
            is_draft: self.is_draft,
        };
        self.problem = if new.title.is_empty() {
            Some(t("Give it a title."))
        } else if self.start.kind == Kind::Pull && new.into.is_empty() {
            Some(t("Say which branch the changes should go into."))
        } else {
            None
        };
        cx.notify();
        self.problem.is_none().then_some(new)
    }

    fn render_into(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let typed = self.into.read(cx).value().trim().to_owned();
        let is_known = self.start.branches.contains(&typed);
        let fits = |name: &&String| is_known || name.contains(&typed);
        let branches = self.start.branches.iter().filter(fits).take(MOST_CHOICES);
        let choices = branches.map(|name| {
            let is_on = *name == typed;
            let chosen = name.clone();
            row()
                .id(SharedString::from(format!("into {name}")))
                .role(Role::RadioButton)
                .reachable(cx)
                .aria_label(name.clone())
                .h(u(26.))
                .px(u(9.))
                .max_w(u(240.))
                .rounded(u(7.))
                .border_1()
                .border_color(c(if is_on { look.accent } else { look.line }))
                .child(
                    text(name.clone(), 12.5, if is_on { look.fg } else { look.soft })
                        .min_w_0()
                        .truncate(),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let chosen = chosen.clone();
                    this.into
                        .update(cx, |field, cx| field.set_value(chosen, window, cx));
                    cx.notify();
                }))
        });
        let choices: Vec<_> = choices.collect();
        column()
            .gap(u(7.))
            .child(Input::new(&self.into))
            .child(row().flex_wrap().gap(u(6.)).children(choices))
    }
}

fn part(words: impl Into<SharedString>, field: impl IntoElement, cx: &App) -> Div {
    column()
        .gap(u(5.))
        .child(text(words, 12.5, look(cx).soft))
        .child(field)
}

impl Render for NewForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let is_pull = self.start.kind == Kind::Pull;
        let words = if is_pull {
            t!("From {from} into this branch", from = self.start.from)
        } else {
            String::new()
        };
        let into = is_pull.then(|| part(words, self.render_into(cx), cx));
        let draft = is_pull.then(|| {
            Checkbox::new("draft")
                .label(t("It is a draft: nobody should review or merge it yet"))
                .checked(self.is_draft)
                .on_click(cx.listener(|this, on: &bool, _, cx| {
                    this.is_draft = *on;
                    cx.notify();
                }))
        });
        column()
            .gap(u(14.))
            .children(into)
            .child(part(
                t("Title"),
                Input::new(&self.title).aria_label(t("Title")),
                cx,
            ))
            .child(part(
                if is_pull {
                    t("What changes, and why")
                } else {
                    t("What it is about")
                },
                Textarea::new(&self.text),
                cx,
            ))
            .children(draft)
            .children(
                self.problem
                    .map(|problem| paragraph(problem, 12.5, look.bad)),
            )
    }
}

/// Asks what a new pull request or issue should say. For an issue, only its title
/// and its text count.
pub fn new(
    start: Start,
    done: impl Fn(NewPull, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, button) = match start.kind {
        Kind::Pull => (
            t!(
                "New pull request in {repository}",
                repository = start.repository
            ),
            t("Create it"),
        ),
        Kind::Issue => (
            t!("New issue in {repository}", repository = start.repository),
            t("Create it"),
        ),
    };
    let mut field = |value: String, example: &'static str| {
        cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(example)
        })
    };
    let (name, into) = (
        field(start.title.clone(), t("In a few words")),
        field(start.into.clone(), "main"),
    );
    let words = start.text.clone();
    let details = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(7, 14)
            .default_value(words)
            .placeholder(t("Markdown works here."))
    });
    let first = name.clone();
    let form = cx.new(|cx| {
        cx.observe(&into, |_, _, cx| cx.notify()).detach();
        NewForm {
            start,
            title: name,
            text: details,
            into,
            is_draft: false,
            problem: None,
        }
    });
    let done = Rc::new(done);
    window.open_dialog(cx, move |dialog, _, cx| {
        let (form, done) = (form.clone(), done.clone());
        let act = {
            let form = form.clone();
            move |window: &mut Window, cx: &mut App| {
                let new = form.update(cx, |form, cx| form.finish(cx));
                let is_done = new.is_some();
                if let Some(new) = new {
                    let done = done.clone();
                    window.defer(cx, move |window, cx| done(new, window, cx));
                }
                is_done
            }
        };
        dialog
            .w(px(620. * zoom(cx)))
            .titled(title.clone())
            .child(form)
            .footer(buttons(button, act, cx))
            .close_button(false)
            // A click beside it or Escape must not throw away a long text.
            .overlay_closable(false)
            .keyboard(false)
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

fn buttons(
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

struct MergeForm {
    ways: Vec<Way>,
    chosen: usize,
    into: String,
}

impl Render for MergeForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let ways = self.ways.iter().enumerate().map(|(at, way)| {
            let is_on = at == self.chosen;
            let (name, words) = match way {
                Way::Merge => (
                    t("Keep every commit"),
                    t("They go in as they are, with one more commit for the merge."),
                ),
                Way::Squash => (
                    t("Make one commit of all"),
                    t("The branch gets a single new commit with everything."),
                ),
                Way::Rebase => (
                    t("One after the other"),
                    t("The commits are put on top of the branch, without a commit for the merge."),
                ),
            };
            column()
                .id(name)
                .role(Role::RadioButton)
                .reachable(cx)
                .aria_label(name)
                .px(u(14.))
                .py(u(10.))
                .gap(u(2.))
                .rounded(u(9.))
                .border_1()
                .border_color(c(if is_on { look.accent } else { look.line }))
                .cursor_pointer()
                .child(text(name, 13.5, look.fg).font_weight(medium()))
                .child(paragraph(words, 12.5, look.muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chosen = at;
                    cx.notify();
                }))
        });
        let ways: Vec<_> = ways.collect();
        let words = t!(
            "The changes go into {into} for everyone. How?",
            into = self.into
        );
        column()
            .gap(u(10.))
            .child(paragraph(words, 13.5, look.soft))
            .children(ways)
    }
}

/// Asks how to merge. GitHub can't take a merge back.
pub fn merge(
    number: u64,
    into: String,
    ways: Vec<Way>,
    done: impl Fn(Way, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let form = cx.new(|_| MergeForm {
        ways,
        chosen: 0,
        into,
    });
    let done = Rc::new(done);
    window.open_dialog(cx, move |dialog, _, cx| {
        let (chosen, done) = (form.clone(), done.clone());
        let act = move |window: &mut Window, cx: &mut App| {
            let form = chosen.read(cx);
            if let Some(way) = form.ways.get(form.chosen).copied() {
                let done = done.clone();
                window.defer(cx, move |window, cx| done(way, window, cx));
            }
            true
        };
        let enter = act.clone();
        dialog
            .w(px(480. * zoom(cx)))
            .titled(t!("Merge #{number}", number))
            .child(form.clone())
            .footer(buttons(t("Merge"), act, cx))
            .close_button(false)
            .on_ok(move |_, window, cx| enter(window, cx))
    });
}
