//! The window for a task of the project.

use std::path::{Path, PathBuf};

use clover_project::tasks::{Around, Task, When};
use clover_project::{FILE_NAME, inside};
use clover_words::{msg, t};
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::repository_form::part;
use crate::widgets::Titled;
use crate::widgets::{Reachable, column, main_button, paragraph, quiet_button, row, text};

const CHOICES: &[(When, &str)] = &[
    (When::Asked, msg("Only when I ask")),
    (When::BeforeBuild, msg("Before each build")),
    (When::AfterBuild, msg("After each build")),
];

fn explanation(when: When) -> &'static str {
    match when {
        When::Asked => t("Choose it with “Run a task…” in the Build menu."),
        When::BeforeBuild => t(
            "For example, to write a source file. If it fails, nothing is built. For tests, it runs once before all of them. Cells of notebooks build without it.",
        ),
        When::AfterBuild => t(
            "For example, to copy or check the program, whose place is ${program}. If it fails, the program doesn't start. Tests and cells of notebooks run without it.",
        ),
    }
}

struct TaskForm {
    folder: PathBuf,
    /// Its name in the project file, if it is there already.
    before: Option<String>,
    task: Task,
    name: Entity<InputState>,
    command: Entity<InputState>,
    place: Entity<InputState>,
    problem: Option<String>,
}

/// What is wrong with it, before it is saved.
fn check(task: &Task, folder: &Path) -> Result<(), String> {
    if task.name.is_empty() {
        return Err(t("Write a name first.").into());
    }
    if task.command.is_empty() {
        return Err(t("Write the command first.").into());
    }
    if !inside(folder, &task.folder).is_dir() {
        return Err(t!("There is no folder {folder}.", folder = task.folder));
    }
    // Any file will do, to find a place that nobody knows.
    let around = Around {
        project: folder.to_owned(),
        file: Some(folder.join("main.c")),
        line: 1,
        program: (task.when == When::AfterBuild).then(|| folder.join("main")),
    };
    around.fill(&task.command).map(drop)
}

impl TaskForm {
    fn change(
        &mut self,
        change: impl FnOnce(&mut clover_project::Project) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) -> bool {
        // The file can have changed behind this window.
        let changed = clover_project::load(&self.folder).and_then(|mut project| {
            change(&mut project)?;
            clover_project::save(&self.folder, &project)
                .map_err(|error| t!("{FILE_NAME} can't be saved: {error}", FILE_NAME, error))
        });
        self.problem = changed.err();
        cx.notify();
        self.problem.is_none()
    }

    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let task = Task {
            name: value(&self.name),
            command: value(&self.command),
            folder: value(&self.place),
            ..self.task.clone()
        };
        let checked = check(&task, &self.folder);
        let before = self.before.clone();
        self.change(
            |project| {
                checked?;
                project.put_task(before.as_deref(), task)
            },
            cx,
        )
    }

    fn remove(&mut self, cx: &mut Context<Self>) -> bool {
        let name = self.before.clone();
        self.change(
            |project| {
                project
                    .tasks
                    .retain(|task| Some(&task.name) != name.as_ref());
                Ok(())
            },
            cx,
        )
    }

    fn choices(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let options = CHOICES.iter().map(|&(when, words)| {
            let is_on = self.task.when == when;
            row()
                .id(words)
                .role(Role::RadioButton)
                .aria_label(t(words))
                .aria_selected(is_on)
                .reachable(cx)
                .justify_center()
                .h(u(32.))
                .px(u(13.))
                .rounded(u(7.))
                .border_1()
                .border_color(c(if is_on { look.accent } else { look.line }))
                .when(is_on, |option| option.bg(c(look.accent).opacity(0.1)))
                .child(text(t(words), 13., if is_on { look.fg } else { look.soft }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.task.when = when;
                    this.problem = None;
                    cx.notify();
                }))
        });
        row()
            .flex_wrap()
            .gap(u(6.))
            .children(options.collect::<Vec<_>>())
    }
}

impl Render for TaskForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let code = look.code_font.family.clone();
        column()
            .gap(u(16.))
            .child(part(t("Name"), Input::new(&self.name).aria_label(t("Name")), cx))
            .child(
                part(
                    t("Command, as in a terminal"),
                    Input::new(&self.command).aria_label(t("Command, as in a terminal")).font_family(code),
                    cx,
                )
                .child(paragraph(
                    t("${file} is the open file, ${fileDirname} its folder, ${fileBasenameNoExtension} its name without the ending and ${workspaceFolder} the folder of the project. The names are those of VS Code."),
                    12.,
                    look.muted,
                )),
            )
            .child(
                part(t("When it runs"), self.choices(cx), cx)
                    .child(paragraph(explanation(self.task.when), 12., look.muted)),
            )
            .child(part(t("In this folder"), Input::new(&self.place).aria_label(t("In this folder")), cx))
            .child(paragraph(t!("Kept in {FILE_NAME}.", FILE_NAME), 12., look.hint))
            .children(
                self.problem
                    .clone()
                    .map(|problem| paragraph(problem, 13., look.bad)),
            )
    }
}

/// A new task has no name in the project yet.
pub fn open(
    folder: PathBuf,
    before: Option<String>,
    task: Task,
    window: &mut Window,
    cx: &mut App,
) {
    let mut field = |value: &str, example: &'static str| {
        let value = value.to_owned();
        cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(example)
        })
    };
    let is_new = before.is_none();
    let form = TaskForm {
        name: field(&task.name, t("Generate the tables")),
        command: field(&task.command, "python tools/tables.py > src/tables.h"),
        place: field(&task.folder, t("The folder of the project")),
        folder,
        before,
        task,
        problem: None,
    };
    let first = form.name.clone();
    let form = cx.new(|_| form);
    window.open_dialog(cx, move |dialog, _, cx| {
        let (save, enter, remove) = (form.clone(), form.clone(), form.clone());
        let mut buttons = row().w_full().gap(u(8.)).pt(u(6.));
        if !is_new {
            let button = quiet_button("remove", "", t("Remove"), cx);
            buttons = buttons.child(button.on_click(move |_, window, cx| {
                if remove.update(cx, |form, cx| form.remove(cx)) {
                    window.close_dialog(cx);
                }
            }));
        }
        let cancel = quiet_button("cancel", "", t("Cancel"), cx)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let words = if is_new { t("Add") } else { t("Save") };
        let keep = main_button("keep", "", words, cx).on_click(move |_, window, cx| {
            if save.update(cx, |form, cx| form.save(cx)) {
                window.close_dialog(cx);
            }
        });
        dialog
            .w(px(600. * zoom(cx)))
            .titled(if is_new {
                t("New task")
            } else {
                t("Change the task")
            })
            .child(form.clone())
            .footer(buttons.child(div().flex_1()).child(cancel).child(keep))
            .close_button(false)
            .on_ok(move |_, _, cx| enter.update(cx, |form, cx| form.save(cx)))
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
    fn checks_before_saving() {
        let folder = tempfile::tempdir().unwrap();
        let check = |name: &str, command: &str, place: &str, when| {
            let task = Task {
                name: name.into(),
                command: command.into(),
                folder: place.into(),
                when,
                ..Task::default()
            };
            check(&task, folder.path())
        };
        assert_eq!(check("a", "b ${file} $HOME", "", When::Asked), Ok(()));
        assert_eq!(check("a", "${program}", "", When::AfterBuild), Ok(()));
        assert!(check("a", "${program}", "", When::BeforeBuild).is_err());
        assert!(check("", "b", "", When::Asked).is_err());
        assert!(check("a", "", "", When::Asked).is_err());
        assert!(check("a", "b", "nowhere", When::Asked).is_err());
        assert!(check("a", "${nothing}", "", When::Asked).is_err());
    }
}
