//! The window with the settings of a project, which its file keeps.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_language::advice::{FILE_NAME as FILE_OF_ADVICE, Topic};
use clover_project::{Build, FILE_NAME, Project, inside, join_arguments, split_arguments};
use clover_toolchain::options::{CStandard, CppStandard, Optimization, Options, Strictness};
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::{prelude::*, *};

use crate::look::{look, u, zoom};
use crate::preferences::settings;
use crate::repository_form::{buttons, part};
use crate::sides::Sides;
use crate::widgets::Titled;
use crate::widgets::menu_item;
use crate::widgets::{column, paragraph, row};

/// What a project wants to be told about its code, which is in a file of its own.
pub struct Advice {
    /// `None` when only a person can change the file.
    pub topics: Option<Vec<Topic>>,
    pub save: Rc<SaveTopics>,
}

type SaveTopics = dyn Fn(&[Topic], &mut Window, &mut App);

struct Form {
    folder: PathBuf,
    build: Build,
    include: Entity<TextareaState>,
    defines: Entity<TextareaState>,
    link: Entity<InputState>,
    options: Entity<InputState>,
    /// The tool that builds the programs of the project, if it isn't the app.
    tool: Option<&'static str>,
    topics: Option<Vec<Topic>>,
    problem: Option<String>,
}

/// A row of choices, of which the first is to follow the user.
struct Choice<T: 'static> {
    words: &'static str,
    all: &'static [T],
    label: fn(T) -> &'static str,
    detail: fn(T) -> Option<&'static str>,
    of: fn(&mut Build) -> &mut Option<T>,
    of_user: fn(&Options) -> T,
}

fn lines(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.map(str::to_owned).collect()
}

/// What the fields say.
struct Written {
    build: Build,
    include: String,
    defines: String,
    link: String,
    options: String,
}

impl Written {
    /// Changes the project, or says what is wrong.
    fn put(self, folder: &Path, project: &mut Project) -> Result<(), String> {
        let mut include = lines(&self.include);
        if cfg!(windows) {
            // The file goes everywhere, and only Windows reads backslashes.
            for path in &mut include {
                *path = path.replace('\\', "/");
            }
        }
        if let Some(missing) = include.iter().find(|path| !inside(folder, path).is_dir()) {
            return Err(t!("There is no folder {missing} for #include.", missing));
        }
        // What the project does by itself needs no line in its file.
        if include != project.include_folders(folder) {
            project.include = Some(include);
        }
        project.set_defines(&lines(&self.defines))?;
        project.build = Build {
            link: split_arguments(&self.link)?,
            options: split_arguments(&self.options)?,
            ..self.build
        };
        Ok(())
    }
}

impl Form {
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let written = Written {
            build: self.build.clone(),
            include: self.include.read(cx).value().to_string(),
            defines: self.defines.read(cx).value().to_string(),
            link: self.link.read(cx).value().to_string(),
            options: self.options.read(cx).value().to_string(),
        };
        // The file can have changed behind this window.
        let saved = clover_project::load(&self.folder).and_then(|mut project| {
            let before = project.clone();
            written.put(&self.folder, &mut project)?;
            if project == before {
                return Ok(());
            }
            clover_project::save(&self.folder, &project)
                .map_err(|error| t!("{FILE_NAME} can't be saved: {error}", FILE_NAME, error))
        });
        self.problem = saved.err();
        cx.notify();
        self.problem.is_none()
    }

    fn choice<T: Copy + PartialEq>(&self, choice: Choice<T>, cx: &mut Context<Self>) -> Div {
        let usual = (choice.of_user)(&settings(cx).build.options);
        let chosen = *(choice.of)(&mut self.build.clone());
        let usual = t!(
            "As in your settings: {value}",
            value = (choice.label)(usual)
        );
        let words = match chosen {
            Some(value) => (choice.label)(value).to_owned(),
            None => usual.clone(),
        };
        let form = cx.entity();
        let button = Button::new(choice.words)
            .outline()
            .w_full()
            .justify_between()
            .dropdown_caret(true)
            .text_size(u(13.))
            .label(words)
            .dropdown_menu(move |menu, _, _| {
                let item = |words: String, value: Option<T>| {
                    let form = form.clone();
                    menu_item(words)
                        .checked(chosen == value)
                        .on_click(move |_, _, cx| {
                            form.update(cx, |form, cx| {
                                *(choice.of)(&mut form.build) = value;
                                cx.notify();
                            });
                        })
                };
                let first = menu
                    .scrollable(true)
                    .item(item(usual.clone(), None))
                    .separator();
                choice.all.iter().fold(first, |menu, &value| {
                    let label = (choice.label)(value);
                    let words = match (choice.detail)(value) {
                        Some(detail) => format!("{label}: {detail}"),
                        None => label.to_owned(),
                    };
                    menu.item(item(words, Some(value)))
                })
            });
        part(choice.words, button, cx)
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
    }
}

impl Form {
    fn render_topics(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let words = t!(
            "What Clang-Tidy says about code without mistakes. Without a choice, only what is nearly always right. Kept in {FILE_OF_ADVICE}, which other editors read too.",
            FILE_OF_ADVICE
        );
        let Some(chosen) = &self.topics else {
            let words = t!(
                "{FILE_OF_ADVICE} has comments between its rules, or a special form. Change it by hand.",
                FILE_OF_ADVICE
            );
            return part(t("Advice"), paragraph(words, 12., look.muted), cx);
        };
        let one = |topic: Topic, cx: &mut Context<Self>| {
            let is_on = chosen.contains(&topic);
            let box_ = Checkbox::new(topic.label())
                .checked(is_on)
                .label(topic.label())
                .on_click(cx.listener(move |form, on: &bool, _, cx| {
                    if let Some(chosen) = &mut form.topics {
                        chosen.retain(|known| *known != topic);
                        chosen.extend(on.then_some(topic));
                        // To compare them with those before.
                        chosen.sort_by_key(|topic| *topic as usize);
                    }
                    cx.notify();
                }));
            column()
                .flex_1()
                .flex_basis(px(0.))
                .min_w_0()
                .gap(u(2.))
                .child(box_)
                .child(paragraph(topic.detail(), 12., look.muted).ps(u(24.)))
        };
        let mut lines = column().gap(u(10.));
        for topics in Topic::ALL.chunks(3) {
            let line = row().items_start().gap(u(14.));
            lines = lines.child(line.children(topics.iter().map(|&topic| one(topic, cx))));
        }
        part(t("Advice"), lines, cx).child(paragraph(words, 12., look.muted))
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let half = |words: &'static str, about: &'static str, field: AnyElement, cx: &App| {
            part(words, field, cx)
                .flex_1()
                .flex_basis(px(0.))
                .min_w_0()
                .child(paragraph(about, 12., look.muted))
        };
        let pair = || row().items_start().gap(u(14.));
        let languages = pair()
            .child(self.choice(
                Choice {
                    words: t("Standard of C"),
                    all: CStandard::ALL,
                    label: CStandard::label,
                    detail: |_| None,
                    of: |build| &mut build.c_standard,
                    of_user: |options| options.c_standard,
                },
                cx,
            ))
            .child(self.choice(
                Choice {
                    words: t("Standard of C++"),
                    all: CppStandard::ALL,
                    label: CppStandard::label,
                    detail: |_| None,
                    of: |build| &mut build.cpp_standard,
                    of_user: |options| options.cpp_standard,
                },
                cx,
            ));
        let programs = pair()
            .child(self.choice(
                Choice {
                    words: t("Warnings"),
                    all: Strictness::ALL,
                    label: Strictness::label,
                    detail: |level| Some(level.detail()),
                    of: |build| &mut build.strictness,
                    of_user: |options| options.strictness,
                },
                cx,
            ))
            .child(self.choice(
                Choice {
                    words: t("Speed of programs"),
                    all: Optimization::ALL,
                    label: Optimization::label,
                    detail: |_| None,
                    of: |build| &mut build.optimization,
                    of_user: |options| options.optimization,
                },
                cx,
            ));
        let tool = self.tool.map(|tool| {
            paragraph(
                t!("{tool} decides how its programs are built. What you choose here is for files that belong to none of them.", tool),
                12.5,
                look.warn,
            )
        });
        let kept = t!(
            "Everything else is kept in {FILE_NAME}. Both files are for everybody who opens the project.",
            FILE_NAME
        );
        column()
            .gap(u(16.))
            .children(tool)
            .child(languages)
            .child(programs)
            .child(
                pair()
                    .child(half(
                        t("Folders for #include"),
                        t("One on each line, from the folder of the project."),
                        Textarea::new(&self.include).into_any_element(),
                        cx,
                    ))
                    .child(half(
                        t("Macros"),
                        t("One on each line, as NAME or NAME=value."),
                        Textarea::new(&self.defines).into_any_element(),
                        cx,
                    )),
            )
            .child(
                pair()
                    .child(half(
                        t("Libraries to link"),
                        t("Those of your system. The page Libraries has more."),
                        Input::new(&self.link)
                            .aria_label(t("Libraries to link"))
                            .into_any_element(),
                        cx,
                    ))
                    .child(half(
                        t("Other compiler options"),
                        t("Written as in a terminal."),
                        Input::new(&self.options)
                            .aria_label(t("Other compiler options"))
                            .into_any_element(),
                        cx,
                    )),
            )
            .child(self.render_topics(cx))
            .child(match &self.problem {
                Some(problem) => paragraph(problem.clone(), 12.5, look.bad),
                None => paragraph(kept, 12.5, look.hint),
            })
    }
}

pub fn open(
    folder: PathBuf,
    project: &Project,
    tool: Option<&'static str>,
    advice: Advice,
    done: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let mut area = |text: String, example: &'static str| {
        cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 6)
                .default_value(text)
                .placeholder(example)
        })
    };
    let include = area(project.include_folders(&folder).join("\n"), "include");
    let defines = area(project.written_defines().join("\n"), "DEBUG\nMAX_ITEMS=64");
    let mut field = |words: &[String], example: &'static str| {
        let text = join_arguments(words.iter().map(String::as_str));
        cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(text)
                .placeholder(example)
        })
    };
    let link = field(&project.build.link, "sqlite3 curl");
    let options = field(&project.build.options, "-pthread -Wno-unused");
    let form = cx.new(|cx| {
        // A complaint is about what was written before.
        let changed = |form: &mut Form, event: &InputEvent, cx: &mut Context<Form>| {
            if matches!(event, InputEvent::Change) && form.problem.take().is_some() {
                cx.notify();
            }
        };
        for area in [&include, &defines] {
            cx.subscribe(area, move |form: &mut Form, _, event, cx| {
                changed(form, event, cx);
            })
            .detach();
        }
        for field in [&link, &options] {
            cx.subscribe(field, move |form: &mut Form, _, event, cx| {
                changed(form, event, cx);
            })
            .detach();
        }
        Form {
            folder,
            build: project.build.clone(),
            include,
            defines,
            link,
            options,
            tool,
            topics: advice.topics.clone(),
            problem: None,
        }
    });
    let (done, advice) = (Rc::new(done), Rc::new(advice));
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done, advice) = (form.clone(), done.clone(), advice.clone());
            move |window: &mut Window, cx: &mut App| {
                let is_saved = form.update(cx, |form, cx| form.save(cx));
                let topics = form.read(cx).topics.clone();
                if is_saved
                    && topics != advice.topics
                    && let Some(topics) = topics
                {
                    let save = advice.save.clone();
                    window.defer(cx, move |window, cx| save(&topics, window, cx));
                }
                if is_saved {
                    let done = done.clone();
                    cx.defer(move |cx| done(cx));
                }
                is_saved
            }
        };
        let enter = act.clone();
        dialog
            .w(px(680. * zoom(cx)))
            .titled(t("Settings of this project"))
            .child(form.clone())
            .footer(buttons(t("Save"), act, cx))
            .on_ok(move |_, window, cx| enter(window, cx))
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn puts_what_was_written_in_the_project() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["include", "lib/list"] {
            std::fs::create_dir_all(folder.path().join(name)).unwrap();
        }
        let written = |include: &str, defines: &str, options: &str| Written {
            build: Build {
                c_standard: Some(CStandard::C11),
                ..Build::default()
            },
            include: include.into(),
            defines: defines.into(),
            link: "sqlite3 z".into(),
            options: options.into(),
        };
        let mut project = Project::default();
        let first = written("include\n", "A\n\n B=2 ", "-pthread '-DX=a b'");
        first.put(folder.path(), &mut project).unwrap();
        assert_eq!(project.include, None);
        assert_eq!(project.written_defines(), ["A", "B=2"]);
        assert_eq!(project.build.c_standard, Some(CStandard::C11));
        assert_eq!(project.build.link, ["sqlite3", "z"]);
        assert_eq!(project.build.options, ["-pthread", "-DX=a b"]);

        let second = written("include\nlib/list", "", "");
        second.put(folder.path(), &mut project).unwrap();
        assert_eq!(project.include.as_ref().unwrap().len(), 2);
        assert_eq!(project.defines, None);
        // Nobody wants the usual folder back that they took away.
        written("", "", "")
            .put(folder.path(), &mut project)
            .unwrap();
        assert_eq!(project.include, Some(Vec::new()));

        for (include, defines, options) in [("no", "", ""), ("", "1", ""), ("", "", "\"")] {
            let wrong = written(include, defines, options);
            assert!(wrong.put(folder.path(), &mut project).is_err());
        }
    }
}
