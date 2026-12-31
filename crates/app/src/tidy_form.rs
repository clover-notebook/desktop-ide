//! The window that puts one's own commits in order before others get them.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use clover_git::log::Commit;
use clover_git::program::Repository;
use clover_git::tidy::{Step, Tidied};
use clover_words::{plural, t};
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::repository_form::{buttons, part};
use crate::widgets::{Titled, carried, column, icon, icon_button, paragraph, row, text};

/// Trying an order begins after this pause.
const WAIT: Duration = Duration::from_millis(150);

/// What the window begins with.
pub struct Own {
    /// The newest first.
    pub commits: Vec<Commit>,
    pub messages: HashMap<String, String>,
}

/// One commit in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    id: String,
    /// It becomes a part of the one below, which is older.
    joins: bool,
    is_out: bool,
    /// What someone wrote in place of its message.
    message: Option<String>,
}

/// The commits as they should become, the newest first.
struct Lines {
    lines: Vec<Line>,
    messages: HashMap<String, String>,
}

impl Lines {
    fn new(own: &Own) -> Self {
        let line = |commit: &Commit| Line {
            id: commit.id.clone(),
            joins: false,
            is_out: false,
            message: None,
        };
        Self {
            lines: own.commits.iter().map(line).collect(),
            messages: own.messages.clone(),
        }
    }

    /// The next one below that stays, which another one can become a part of.
    fn below(&self, at: usize) -> Option<usize> {
        (at + 1..self.lines.len()).find(|&line| !self.lines[line].is_out)
    }

    /// What a line becomes a part of in the end.
    fn base(&self, at: usize) -> usize {
        let line = &self.lines[at];
        match self.below(at) {
            Some(below) if line.joins && !line.is_out => self.base(below),
            _ => at,
        }
    }

    fn joins(&self, at: usize) -> bool {
        self.base(at) != at
    }

    /// Everything that becomes one commit with this line, the oldest first.
    fn group(&self, base: usize) -> Vec<usize> {
        let mut group: Vec<_> = (0..=base)
            .filter(|&at| !self.lines[at].is_out && self.base(at) == base)
            .collect();
        group.reverse();
        group
    }

    /// The message that a line will have: the written one, or those of all its parts.
    fn message(&self, at: usize) -> String {
        if let Some(message) = &self.lines[at].message {
            return message.clone();
        }
        let group = match self.lines[at].is_out {
            true => vec![at],
            false => self.group(at),
        };
        let of = |at: usize| self.messages.get(&self.lines[at].id).cloned();
        let messages: Vec<_> = group.into_iter().filter_map(of).collect();
        messages.join("\n\n")
    }

    fn write(&mut self, at: usize, message: &str) {
        let line = &mut self.lines[at];
        line.message = None;
        if self.message(at) != message {
            self.lines[at].message = Some(message.to_owned());
        }
    }

    /// Moves a line to the place of another one.
    fn carry(&mut self, from: usize, to: usize) {
        let line = self.lines.remove(from);
        self.lines.insert(to.min(self.lines.len()), line);
    }

    /// The new commits, the oldest first.
    fn steps(&self) -> Vec<Step> {
        let bases = (0..self.lines.len()).rev();
        let bases = bases.filter(|&at| !self.lines[at].is_out && !self.joins(at));
        let step = |at: usize| {
            let group = self.group(at);
            let is_new = group.len() > 1 || self.lines[at].message.is_some();
            Step {
                message: is_new.then(|| self.message(at)),
                commits: group
                    .into_iter()
                    .map(|at| self.lines[at].id.clone())
                    .collect(),
            }
        };
        bases.map(step).collect()
    }

    fn has_empty_message(&self) -> bool {
        let steps = self.steps();
        let mut messages = steps.iter().filter_map(|step| step.message.as_ref());
        messages.any(|message| message.trim().is_empty())
    }
}

/// A line under the mouse.
#[derive(Clone)]
struct Moving {
    at: usize,
    name: SharedString,
}

impl Render for Moving {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        carried(self.name.clone(), cx)
    }
}

struct TidyForm {
    git: Repository,
    own: Vec<Commit>,
    lines: Lines,
    selected: usize,
    message: Entity<TextareaState>,
    /// What came out. Nothing while it is being worked out.
    tidied: Option<Result<Tidied, String>>,
    thinking: Option<Task<()>>,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl TidyForm {
    /// Works out the new commits. That changes nothing in the repository.
    fn think(&mut self, cx: &mut Context<Self>) {
        self.tidied = None;
        cx.notify();
        if self.lines.has_empty_message() {
            self.thinking = None;
            self.tidied = Some(Err(t("Each commit needs a message.").into()));
            return;
        }
        let (git, own, steps) = (self.git.clone(), self.own.clone(), self.lines.steps());
        self.thinking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WAIT).await;
            let work = cx
                .background_executor()
                .spawn(async move { git.plan_tidy(&own, &steps) });
            let tidied = work.await.map_err(|problem| problem.to_string());
            let _ = this.update(cx, |this, cx| {
                this.tidied = Some(tidied);
                cx.notify();
            });
        }));
    }

    fn select(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = at.min(self.lines.lines.len().saturating_sub(1));
        let words = self.lines.message(self.selected);
        self.message.update(cx, |message, cx| {
            if message.value() != words {
                message.set_value(words, window, cx);
            }
        });
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    fn carry(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        if from == to || to >= self.lines.lines.len() {
            return;
        }
        self.lines.carry(from, to);
        self.select(to, window, cx);
        self.think(cx);
    }

    fn change(
        &mut self,
        at: usize,
        change: impl FnOnce(&mut Line),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        change(&mut self.lines.lines[at]);
        // The message that matters now is the one of the whole.
        self.select(self.lines.base(at), window, cx);
        self.think(cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.selected;
        // Alt moves lines of the code, also from here.
        let is_moving = event.keystroke.modifiers.shift;
        match event.keystroke.key.as_str() {
            "up" if is_moving => self.carry(at, at.saturating_sub(1), window, cx),
            "down" if is_moving => self.carry(at, at + 1, window, cx),
            "up" => self.select(at.saturating_sub(1), window, cx),
            "down" => self.select(at + 1, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn subject(&self, at: usize) -> String {
        let message = self.lines.message(at);
        let subject = message.trim_start().lines().next().unwrap_or_default();
        subject.to_owned()
    }

    fn render_line(&self, at: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let line = &self.lines.lines[at];
        let commit = self.own.iter().find(|commit| commit.id == line.id);
        let (joins, is_out) = (self.lines.joins(at), line.is_out);
        let is_selected = at == self.selected;
        let own = || commit.map_or(String::new(), |commit| commit.subject.clone());
        let subject: SharedString = if joins || is_out {
            own().into()
        } else {
            self.subject(at).into()
        };
        let last = self.lines.lines.len() - 1;
        let can_join = !is_out && self.lines.below(at).is_some();
        let button = |id: &'static str, name: &'static str, words: &'static str, is_on: bool| {
            let color = if is_on { look.accent } else { look.muted };
            icon_button((id, at), "", words, cx)
                .child(icon(name, 14., color))
                .tab_stop(false)
        };
        let accent = c(look.accent);
        row()
            .id(("commit", at))
            .role(Role::ListBoxOption)
            .aria_label(subject.clone())
            .h(u(34.))
            .pl(u(if joins { 30. } else { 10. }))
            .pr(u(4.))
            .gap(u(8.))
            .rounded(u(7.))
            .when(is_selected, |line| line.bg(c(look.pick)))
            .when(!is_selected, |line| {
                line.hover(|line| line.bg(c(look.hover)))
            })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.select(at, window, cx);
            }))
            .on_drag(
                Moving {
                    at,
                    name: subject.clone(),
                },
                |moving, _, _, cx| cx.new(|_| moving.clone()),
            )
            .drag_over::<Moving>(move |style, _, _, _| style.bg(accent.opacity(0.18)))
            .on_drop(cx.listener(move |this, moving: &Moving, window, cx| {
                this.carry(moving.at, at, window, cx);
            }))
            .child(icon(
                match (is_out, joins) {
                    (true, _) => "circle-slash",
                    (_, true) => "arrow-down-to-dot",
                    _ => "git-commit-horizontal",
                },
                15.,
                if is_out { look.muted } else { look.accent },
            ))
            .child(
                text(
                    subject,
                    13.,
                    if is_out || joins { look.muted } else { look.fg },
                )
                .when(is_out, |words| words.line_through())
                .flex_1()
                .min_w_0()
                .truncate(),
            )
            .when(can_join, |line| {
                let words = match joins {
                    true => t("Keep it as a commit of its own"),
                    false => t("Make it a part of the commit below"),
                };
                line.child(
                    button("join", "arrow-down-to-dot", words, joins).on_click(cx.listener(
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.change(at, |line| line.joins = !joins, window, cx);
                        },
                    )),
                )
            })
            .child({
                let words = if is_out {
                    t("Keep it")
                } else {
                    t("Leave it out")
                };
                button("out", "trash", words, is_out).on_click(cx.listener(
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.change(at, |line| line.is_out = !is_out, window, cx);
                    },
                ))
            })
            .child(
                button("up", "arrow-up", t("Move up"), false)
                    .when(at == 0, |button| button.invisible())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.carry(at, at.saturating_sub(1), window, cx);
                    })),
            )
            .child(
                button("down", "arrow-down", t("Move down"), false)
                    .when(at == last, |button| button.invisible())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.carry(at, at + 1, window, cx);
                    })),
            )
    }

    /// What the button would do, or why it can't.
    fn meaning(&self) -> (String, bool) {
        let count = self.lines.steps().len();
        match &self.tidied {
            None => (t("Trying this order…").into(), false),
            Some(Err(why)) => (why.clone(), true),
            Some(Ok(tidied)) if !tidied.changes_something() => (
                t("Drag a commit to another place, make it a part of the one below, or write a better message.").into(),
                false,
            ),
            Some(Ok(tidied)) => {
                let before = self.own.len();
                let becomes = plural(
                    count,
                    "It becomes {count} commit.",
                    "They become {count} commits.",
                    &[],
                );
                let files = match tidied.keeps_files {
                    true => t("Your files stay exactly as they are."),
                    false => t("Your files lose what the left out commits brought."),
                };
                let becomes = if count == before { String::new() } else { becomes + " " };
                (becomes + files, false)
            }
        }
    }

    fn finish(&self) -> Option<Tidied> {
        let tidied = self.tidied.as_ref()?.as_ref().ok()?;
        tidied.changes_something().then(|| tidied.clone())
    }
}

impl Render for TidyForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let lines: Vec<_> = (0..self.lines.lines.len())
            .map(|at| self.render_line(at, cx))
            .collect();
        let at = self.selected;
        let is_out = self.lines.lines[at].is_out;
        let base = self.lines.base(at);
        let below = if is_out {
            paragraph(t("Its change won't be in the history."), 12.5, look.muted)
        } else if base != at {
            let words = clover_words::t!(
                "It becomes a part of “{subject}”.",
                subject = self.subject(base)
            );
            paragraph(words, 12.5, look.muted)
        } else {
            part(
                t("Message"),
                Textarea::new(&self.message).aria_label(t("Message")),
                cx,
            )
        };
        let (words, is_bad) = self.meaning();
        column()
            .gap(u(12.))
            .child(paragraph(
                t("Only commits that no server has yet are here, so nobody else notices. The newest is at the top."),
                12.5,
                look.muted,
            ))
            .child(
                column()
                    .id("commits")
                    .role(Role::ListBox)
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::on_key))
                    .track_scroll(&self.scroll)
                    .max_h(u(300.))
                    .overflow_y_scroll()
                    .p(u(4.))
                    .gap(u(1.))
                    .rounded(u(9.))
                    .border_1()
                    .border_color(c(look.line))
                    .children(lines),
            )
            .child(div().min_h(u(128.)).child(below))
            .child(paragraph(
                words,
                12.5,
                if is_bad { look.bad } else { look.muted },
            ))
    }
}

pub fn open(
    git: Repository,
    own: Own,
    done: impl Fn(Tidied, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let lines = Lines::new(&own);
    let first = lines.message(0);
    let message = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(4, 4)
            .default_value(first)
    });
    let form = cx.new(|cx| {
        cx.subscribe(&message, |this: &mut TidyForm, message, event, cx| {
            if matches!(event, InputEvent::Change) {
                let words = message.read(cx).value().to_string();
                let at = this.selected;
                if this.lines.base(at) == at && this.lines.message(at) != words {
                    this.lines.write(at, &words);
                    this.think(cx);
                }
            }
        })
        .detach();
        let mut form = TidyForm {
            git,
            own: own.commits,
            lines,
            selected: 0,
            message,
            tidied: None,
            thinking: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        };
        form.think(cx);
        form
    });
    let focus = form.read(cx).focus.clone();
    let done = Rc::new(done);
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let tidied = form.read(cx).finish();
                let is_done = tidied.is_some();
                if let Some(tidied) = tidied {
                    let done = done.clone();
                    window.defer(cx, move |window, cx| done(tidied, window, cx));
                }
                is_done
            }
        };
        dialog
            .w(px(660. * zoom(cx)))
            .titled(t("Tidy up your commits"))
            .child(form.clone())
            .footer(buttons(t("Tidy up"), act.clone(), cx))
            .close_button(false)
            .on_ok(move |_, window, cx| act(window, cx))
    });
    window.defer(cx, move |window, cx| window.focus(&focus, cx));
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    /// The newest first, as in the window.
    fn lines(names: &[&str]) -> Lines {
        let commit = |name: &&str| Commit {
            id: (*name).into(),
            parents: Vec::new(),
            author: String::new(),
            when: 0,
            names: Vec::new(),
            subject: (*name).into(),
        };
        let message = |name: &&str| ((*name).to_owned(), format!("Add {name}"));
        Lines::new(&Own {
            commits: names.iter().map(commit).collect(),
            messages: names.iter().map(message).collect(),
        })
    }

    fn short(lines: &Lines) -> Vec<(String, Option<String>)> {
        let steps = lines.steps().into_iter();
        steps
            .map(|step| (step.commits.join("+"), step.message))
            .collect()
    }

    #[test]
    fn begins_with_what_is_there() {
        let lines = lines(&["c", "b", "a"]);
        assert_eq!(
            short(&lines),
            [("a".into(), None), ("b".into(), None), ("c".into(), None)]
        );
    }

    #[test]
    fn joins_with_the_one_below() {
        let mut lines = lines(&["d", "c", "b", "a"]);
        lines.lines[0].joins = true;
        lines.lines[1].joins = true;
        assert_eq!((lines.base(0), lines.base(1)), (2, 2));
        let all = "Add b\n\nAdd c\n\nAdd d";
        assert_eq!(lines.message(2), all);
        assert_eq!(
            short(&lines),
            [("a".into(), None), ("b+c+d".into(), Some(all.into()))]
        );
        // One that is left out is no commit that another one can become a part of.
        lines.lines[2].is_out = true;
        assert_eq!(short(&lines)[0].0, "a+c+d");
        // The last one has nothing below.
        lines.lines[3].joins = true;
        assert!(!lines.joins(3));
    }

    #[test]
    fn keeps_what_someone_wrote() {
        let mut lines = lines(&["b", "a"]);
        lines.write(1, "Better");
        lines.carry(1, 0);
        assert_eq!(
            short(&lines),
            [("b".into(), None), ("a".into(), Some("Better".into()))]
        );
        lines.write(0, "Add a");
        assert_eq!(lines.lines[0].message, None);
        lines.write(0, " \n");
        assert!(lines.has_empty_message());
    }
}
