//! The window with the options of one program of the project.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_project::{FILE_NAME, Program, inside, join_arguments, split_arguments};
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{prelude::*, *};

use crate::look::{look, u, zoom};
use crate::widgets::Titled;
use crate::widgets::{column, main_button, paragraph, quiet_button, row, text};

/// Gets the new name, or nothing if the program was removed.
type Done = Rc<dyn Fn(Option<String>, &mut App)>;

struct Form {
    folder: PathBuf,
    /// Its name in the project file, if it is there already.
    before: Option<String>,
    program: Program,
    name: Entity<InputState>,
    main: Entity<InputState>,
    arguments: Entity<InputState>,
    input: Entity<InputState>,
    place: Entity<InputState>,
    environment: Entity<InputState>,
    problem: Option<String>,
    done: Done,
}

pub fn open(
    folder: PathBuf,
    before: Option<String>,
    program: Program,
    done: impl Fn(Option<String>, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = match &before {
        Some(name) => t!("Options of {name}", name),
        None => t("A program of this project").to_owned(),
    };
    let is_known = before.is_some();
    let variables = program
        .environment
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>();
    let variables = join_arguments(variables.iter().map(String::as_str));
    let mut field = |value: &str, example: &'static str| {
        let value = value.to_owned();
        cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(example)
        })
    };
    let form = Form {
        name: field(&program.name, "app"),
        main: field(&program.main, "src/main.c"),
        arguments: field(&program.arguments, "--size 20 \"my file.txt\""),
        input: field(&program.input, "data/numbers.txt"),
        place: field(&program.folder, t("The folder of the project")),
        environment: field(&variables, "LEVEL=3 NAME=\"two words\""),
        folder,
        before,
        program,
        problem: None,
        done: Rc::new(done),
    };
    let first = form.arguments.clone();
    let form = cx.new(|_| form);
    window.open_dialog(cx, move |dialog, _, cx| {
        let (save, enter, remove) = (form.clone(), form.clone(), form.clone());
        let mut buttons = row().w_full().gap(u(8.)).pt(u(6.));
        if is_known {
            buttons = buttons.child(quiet_button("remove", "", t("Remove"), cx).on_click(
                move |_, window, cx| {
                    if remove.update(cx, |form, cx| form.remove(cx)) {
                        window.close_dialog(cx);
                    }
                },
            ));
        }
        let cancel = quiet_button("cancel", "", t("Cancel"), cx)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let keep = main_button("keep", "", t("Save"), cx).on_click(move |_, window, cx| {
            if save.update(cx, |form, cx| form.save(cx)) {
                window.close_dialog(cx);
            }
        });
        dialog
            .w(px(560. * zoom(cx)))
            .titled(title.clone())
            .child(form.clone())
            .footer(buttons.child(div().flex_1()).child(cancel).child(keep))
            .close_button(false)
            .on_ok(move |_, _, cx| enter.update(cx, |form, cx| form.save(cx)))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

impl Form {
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let written = Written {
            name: value(&self.name),
            main: value(&self.main),
            arguments: value(&self.arguments),
            input: value(&self.input),
            folder: value(&self.place),
            environment: value(&self.environment),
        };
        let before = self.before.clone();
        let saved = written.check(&self.folder, &self.program).and_then(|new| {
            let name = new.name.clone();
            self.change_project(|project| {
                if before.as_ref() != Some(&name) && project.program(&name).is_some() {
                    return Err(t!("There is already a program called “{name}”.", name));
                }
                project.put(before.as_deref(), new);
                Ok(())
            })
            .map(|()| name)
        });
        self.finish(saved.map(Some), cx)
    }

    fn remove(&mut self, cx: &mut Context<Self>) -> bool {
        let name = self.before.clone().unwrap_or_default();
        let removed = self.change_project(|project| {
            project.remove(&name);
            Ok(())
        });
        self.finish(removed.map(|()| None), cx)
    }

    /// Reads the file again, because it can have changed behind this window.
    fn change_project(
        &self,
        change: impl FnOnce(&mut clover_project::Project) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut project = clover_project::load(&self.folder)?;
        change(&mut project)?;
        clover_project::save(&self.folder, &project)
            .map_err(|error| t!("{FILE_NAME} can't be saved: {error}", FILE_NAME, error))
    }

    fn finish(&mut self, result: Result<Option<String>, String>, cx: &mut Context<Self>) -> bool {
        match result {
            Ok(name) => {
                let done = self.done.clone();
                cx.defer(move |cx| done(name, cx));
                true
            }
            Err(problem) => {
                self.problem = Some(problem);
                cx.notify();
                false
            }
        }
    }
}

/// What the fields say.
struct Written {
    name: String,
    main: String,
    arguments: String,
    input: String,
    folder: String,
    environment: String,
}

impl Written {
    /// The program, or what is wrong. Fields that this window doesn't know stay.
    fn check(self, folder: &Path, old: &Program) -> Result<Program, String> {
        if self.name.is_empty() {
            return Err(t("Give the program a name.").into());
        }
        // Windows writes paths with backslashes, but the file goes everywhere.
        let slashes = |path: String| match cfg!(windows) {
            true => path.replace('\\', "/"),
            false => path,
        };
        let (main, input, place) = (
            slashes(self.main),
            slashes(self.input),
            slashes(self.folder),
        );
        // The project knows by itself what its programs are made of.
        let is_ours = old.target.is_empty();
        if is_ours && (main.is_empty() || !inside(folder, &main).is_file()) {
            return Err(t("Say which file has main, from the folder of the project.").into());
        }
        if !input.is_empty() && !inside(folder, &input).is_file() {
            return Err(t!(
                "There is no file {input} to read the input from.",
                input
            ));
        }
        if !place.is_empty() && !inside(folder, &place).is_dir() {
            return Err(t!("There is no folder {place} to run in.", place));
        }
        split_arguments(&self.arguments)?;
        let mut environment = std::collections::BTreeMap::new();
        for variable in split_arguments(&self.environment)? {
            match variable.split_once('=') {
                Some((name, value)) if !name.is_empty() => {
                    environment.insert(name.to_owned(), value.to_owned());
                }
                _ => {
                    return Err(t!(
                        "Write environment variables as NAME=value. “{variable}” isn't one.",
                        variable
                    ));
                }
            }
        }
        Ok(Program {
            name: self.name,
            main,
            target: old.target.clone(),
            arguments: self.arguments,
            input,
            folder: place,
            environment,
            other: old.other.clone(),
        })
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx);
        let field = |words: &'static str, about: &'static str, input: &Entity<InputState>| {
            column()
                .flex_1()
                .min_w_0()
                .gap(u(5.))
                .child(text(words, 13., look.fg))
                .child(Input::new(input).aria_label(words))
                .when(!about.is_empty(), |field| {
                    field.child(paragraph(about, 12., look.muted))
                })
        };
        column()
            .gap(u(14.))
            .child(
                row()
                    .items_start()
                    .gap(u(12.))
                    .child(field(t("Name"), "", &self.name))
                    .map(|row| match self.program.target.as_str() {
                        "" => row.child(field(t("File with main"), "", &self.main)),
                        // Only the project decides what it is made of.
                        target => row.child(
                            column()
                                .flex_1()
                                .gap(u(5.))
                                .child(text(t("Built by the project as"), 13., look.fg))
                                .child(text(target.to_owned(), 13., look.muted).py(u(7.))),
                        ),
                    }),
            )
            .child(field(
                t("Arguments"),
                t("What the program gets in argv, written as in a terminal."),
                &self.arguments,
            ))
            .child(field(
                t("Read the input from a file"),
                t("The program reads this file as if it were typed. Leave it empty to type yourself."),
                &self.input,
            ))
            .child(
                row()
                    .items_start()
                    .gap(u(12.))
                    .child(field(t("Run in this folder"), "", &self.place))
                    .child(field(t("Environment variables"), "", &self.environment)),
            )
            .child(paragraph(
                t!("Kept in {FILE_NAME}, which also works in the web version.", FILE_NAME),
                12.,
                look.hint,
            ))
            .children(
                self.problem
                    .clone()
                    .map(|problem| paragraph(problem, 13., look.bad)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn checks_what_was_written() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("main.c"), "").unwrap();
        let check = |main: &str, arguments: &str, environment: &str| {
            let written = Written {
                name: "app".into(),
                main: main.into(),
                arguments: arguments.into(),
                input: String::new(),
                folder: String::new(),
                environment: environment.into(),
            };
            written.check(folder.path(), &Program::default())
        };
        let program = check("main.c", "-n 3", "A=1 B=\"x y=z\"").unwrap();
        assert_eq!(program.environment["B"], "x y=z");
        assert_eq!(program.arguments, "-n 3");
        for (main, arguments, environment) in
            [("no.c", "", ""), ("main.c", "\"", ""), ("main.c", "", "A")]
        {
            assert!(check(main, arguments, environment).is_err());
        }
    }
}
