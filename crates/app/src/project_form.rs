//! The window for a new project: what it is, where it goes and what it starts with.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_templates::{Kind, Wish};
use clover_toolchain::language::Language;
use clover_words::t;
use clover_workspace::names;
use gpui_kit::component::WindowExt;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::preferences::settings;
use crate::repository_form::{browse, buttons, has_something, part};
use crate::session::Habits;
use crate::widgets::Titled;
use crate::widgets::medium;
use crate::widgets::{Reachable, column, icon, paragraph, quiet_button, row, text};

/// The answer of the window.
pub enum Choice {
    Make {
        wish: Wish,
        folder: PathBuf,
        habits: Habits,
    },
    FromGitHub,
}

type Done = Rc<dyn Fn(Choice, &mut Window, &mut App)>;

struct ProjectForm {
    kind: Kind,
    name: Entity<InputState>,
    parent: Entity<InputState>,
    habits: Habits,
    problem: Option<String>,
    done: Done,
}

fn sign(kind: Kind) -> (&'static str, &'static str, &'static str) {
    match kind {
        Kind::Program => (
            "square-terminal",
            t("Program"),
            t("Runs in the terminal. The usual start."),
        ),
        Kind::Game => (
            "gamepad-2",
            t("Game or graphics"),
            t("A window with raylib, ready to draw."),
        ),
        Kind::App => (
            "app-window",
            t("App with buttons"),
            t("A window with Dear ImGui, ready for more."),
        ),
        Kind::Library => ("boxes", t("Library"), t("Code that other projects use.")),
        Kind::Notebook => (
            "notebook-text",
            t("Notebook"),
            t("Code, notes and charts on one page."),
        ),
    }
}

/// Where the project would go, or why it can't.
fn place(name: &str, parent: &str) -> Result<PathBuf, String> {
    let (name, parent) = (name.trim(), Path::new(parent.trim()));
    if name.is_empty() {
        return Err(t("Give your project a name.").into());
    }
    if let Some(problem) = names::problem(name) {
        return Err(problem.into());
    }
    if !parent.is_absolute() {
        return Err(t("Write the whole path of the folder.").into());
    }
    let folder = parent.join(name);
    if has_something(&folder) {
        return Err(t!(
            "There is already something in {folder}. Choose another name.",
            folder = folder.display()
        ));
    }
    Ok(folder)
}

impl ProjectForm {
    fn choice(&mut self, cx: &mut Context<Self>) -> Option<Choice> {
        let name = self.name.read(cx).value();
        let folder = match place(&name, &self.parent.read(cx).value()) {
            Ok(folder) => folder,
            Err(problem) => {
                self.problem = Some(problem);
                cx.notify();
                return None;
            }
        };
        let options = &settings(cx).build.options;
        let habits = self.habits.clone();
        let wish = Wish {
            kind: self.kind,
            name: name.trim().to_owned(),
            language: match habits.is_cpp {
                true => Language::Cpp,
                false => Language::C,
            },
            has_example: habits.has_example,
            has_tests: habits.has_tests,
            uses_cmake: habits.uses_cmake,
            c_standard: options.c_standard,
            cpp_standard: options.cpp_standard,
        };
        Some(Choice::Make {
            wish,
            folder,
            habits,
        })
    }

    fn card(
        &self,
        id: &'static str,
        (sign, title, detail): (&'static str, &'static str, &'static str),
        is_on: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let look = look(cx);
        let hover = c(look.hover);
        let accent = look.accent;
        row()
            .id(id)
            .items_start()
            .gap(u(11.))
            .p(u(12.))
            .h(u(80.))
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .rounded(u(10.))
            .border_1()
            .border_color(c(if is_on { accent } else { look.line }))
            .when(is_on, |card| card.bg(c(accent).opacity(0.1)))
            .when(!is_on, |card| card.hover(move |style| style.bg(hover)))
            .aria_label(title)
            .child(icon(sign, 17., if is_on { accent } else { look.soft }))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(u(3.))
                    .child(text(title, 13., look.fg).font_weight(medium()))
                    .child(paragraph(detail, 12., look.muted)),
            )
    }

    fn kinds(&self, cx: &mut Context<Self>) -> Div {
        let mut cards: Vec<AnyElement> = Kind::ALL
            .into_iter()
            .map(|kind| {
                let sign = sign(kind);
                self.card(sign.1, sign, self.kind == kind, cx)
                    .role(Role::RadioButton)
                    .reachable(cx)
                    .aria_selected(self.kind == kind)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.kind = kind;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let github = (
            "folder-git-2",
            t("From GitHub"),
            t("Your repositories, and everybody's."),
        );
        let done = self.done.clone();
        cards.push(
            self.card("github", github, false, cx)
                .role(Role::Button)
                .reachable(cx)
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let done = done.clone();
                    window.defer(cx, move |window, cx| done(Choice::FromGitHub, window, cx));
                })
                .into_any_element(),
        );
        let mut lines = column().gap(u(9.));
        while !cards.is_empty() {
            let rest = cards.split_off(cards.len().min(3));
            lines = lines.child(row().w_full().gap(u(9.)).children(cards));
            cards = rest;
        }
        lines
    }

    fn languages(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let is_cpp = self.habits.is_cpp || self.kind.is_only_cpp();
        let options = [(false, "C"), (true, "C++")].map(|(cpp, words)| {
            let is_on = is_cpp == cpp;
            let is_possible = cpp || !self.kind.is_only_cpp();
            let color = match (is_on, is_possible) {
                (true, _) => look.fg,
                (false, true) => look.soft,
                (false, false) => look.hint,
            };
            row()
                .id(words)
                .role(Role::RadioButton)
                .reachable(cx)
                .aria_label(words)
                .aria_selected(is_on)
                .justify_center()
                .h(u(32.))
                .w(u(56.))
                .rounded(u(7.))
                .border_1()
                .border_color(c(if is_on { look.accent } else { look.line }))
                .when(is_on, |option| option.bg(c(look.accent).opacity(0.1)))
                .child(text(words, 13., color))
                .when(is_possible, |option| {
                    option.on_click(cx.listener(move |this, _, _, cx| {
                        this.habits.is_cpp = cpp;
                        cx.notify();
                    }))
                })
        });
        row().gap(u(6.)).children(options)
    }

    fn check(
        &self,
        id: &'static str,
        words: &'static str,
        of: fn(&mut Habits) -> &mut bool,
        cx: &mut Context<Self>,
    ) -> Checkbox {
        let mut habits = self.habits.clone();
        Checkbox::new(id)
            .label(words)
            .checked(*of(&mut habits))
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                *of(&mut this.habits) = *on;
                cx.notify();
            }))
    }

    /// What the choices mean, in a line.
    fn meaning(&self) -> &'static str {
        match (self.kind, self.habits.uses_cmake) {
            (Kind::Notebook, _) => {
                t("Clover Notebook runs it, and so does the one in the browser.")
            }
            (_, false) => t("Clover Notebook builds it by itself, with nothing to set up."),
            (Kind::Game | Kind::App, true) => t(
                "It also opens in CLion, VS Code and Visual Studio. CMake downloads the libraries at the first build.",
            ),
            (_, true) => t("It also opens in CLion, VS Code and Visual Studio."),
        }
    }
}

impl Render for ProjectForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let parent = self.parent.clone();
        let folder = row()
            .gap(u(8.))
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&self.parent).aria_label(t("In this folder"))),
            )
            .child(
                quiet_button("browse", "folder", t("Choose…"), cx)
                    .on_click(move |_, window, cx| browse(&parent, None, window, cx)),
            );
        let is_code = self.kind.is_code();
        let checks = row()
            .flex_wrap()
            .gap_x(u(22.))
            .gap_y(u(10.))
            .child(self.check("example", t("Example code"), |it| &mut it.has_example, cx))
            .when(is_code, |line| {
                line.child(self.check("tests", t("Tests"), |it| &mut it.has_tests, cx))
            })
            .child(self.check("git", t("Git repository"), |it| &mut it.has_git, cx))
            .when(is_code, |line| {
                line.child(self.check("cmake", t("CMake project"), |it| &mut it.uses_cmake, cx))
            });
        column()
            .gap(u(16.))
            .child(self.kinds(cx))
            .child(
                row()
                    .items_end()
                    .gap(u(12.))
                    .child(
                        part(t("Name"), Input::new(&self.name).aria_label(t("Name")), cx).flex_1(),
                    )
                    .child(part(t("Language"), self.languages(cx), cx).flex_none()),
            )
            .child(part(t("In this folder"), folder, cx))
            .child(checks)
            .child(match &self.problem {
                Some(problem) => paragraph(problem.clone(), 12.5, look.bad),
                None => paragraph(self.meaning(), 12.5, look.muted),
            })
    }
}

/// `parent` is only proposed.
pub fn open(
    parent: &Path,
    habits: Habits,
    done: impl Fn(Choice, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let done: Done = Rc::new(done);
    let parent = parent.display().to_string();
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("my-project"));
    let parent = cx.new(|cx| InputState::new(window, cx).default_value(parent));
    let first = name.clone();
    let form = cx.new(|cx| {
        // A complaint is about what was written before.
        for field in [&name, &parent] {
            cx.subscribe(
                field,
                |form: &mut ProjectForm, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) && form.problem.take().is_some() {
                        cx.notify();
                    }
                },
            )
            .detach();
        }
        ProjectForm {
            kind: Kind::Program,
            name,
            parent,
            habits,
            problem: None,
            done: done.clone(),
        }
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let choice = form.update(cx, |form, cx| form.choice(cx));
                let is_done = choice.is_some();
                if let Some(choice) = choice {
                    let done = done.clone();
                    window.defer(cx, move |window, cx| done(choice, window, cx));
                }
                is_done
            }
        };
        let enter = act.clone();
        dialog
            .w(px(780. * zoom(cx)))
            .titled(t("New project"))
            .child(form.clone())
            .footer(buttons(t("Create project"), act, cx))
            .on_ok(move |_, window, cx| enter(window, cx))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn says_why_a_place_does_not_work() {
        let folder = tempfile::tempdir().unwrap();
        let parent = folder.path().display().to_string();
        let new = folder.path().join("été 2");
        assert_eq!(place(" été 2 ", &parent), Ok(new.clone()));
        // An empty folder is as good as none.
        std::fs::create_dir(&new).unwrap();
        assert_eq!(place("été 2", &parent), Ok(new.clone()));
        std::fs::write(new.join("a.c"), "").unwrap();
        for (name, parent) in [
            ("été 2", parent.as_str()),
            ("", &parent),
            ("a/b", &parent),
            ("..", &parent),
            ("new", "somewhere"),
        ] {
            assert!(place(name, parent).is_err(), "{name} in {parent}");
        }
    }
}
