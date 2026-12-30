//! The programs of a project: which one Run starts, what it gets, and keeping it
//! whole when files move.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use clover_language::advice::Topic;
use clover_project::builds::{self, Repaired};
use clover_project::includes::Move;
use clover_project::{FILE_NAME, Program, Project, inside, within};
use clover_settings::commands::Command;
use clover_words::{all_of, plural, t};

use clover_toolchain::language;
use clover_workspace::files::new_path;
use clover_workspace::text;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use super::advice::topics;
use super::run::Target;
use crate::ask::{failed, tell, warn};
use crate::builder::System;
use crate::look::{c, look, u};
use crate::preferences::{Do, settings};
use crate::widgets::menu_item;
use crate::{program_form, project_settings};

/// How many letters of a program's name fit beside Run.
const LONGEST: usize = 24;

impl Workbench {
    pub(super) fn has_chosen_program(&self, cx: &App) -> bool {
        self.chosen_target(cx).is_some() || self.chosen_name().is_some()
    }

    fn chosen_name(&self) -> Option<&String> {
        self.session.programs.get(self.folder.as_ref()?)
    }

    /// The program that someone chose beside Run, if the project still has it.
    pub(super) fn chosen_program(&mut self, cx: &App) -> Result<Option<Target>, String> {
        if let Some(target) = self.chosen_target(cx) {
            return Ok(Some(target));
        }
        let (Some(folder), Some(name)) = (self.folder.clone(), self.chosen_name().cloned()) else {
            return Ok(None);
        };
        let project = clover_project::load(&folder)?;
        let Some(program) = project.program(&name) else {
            self.session.programs.remove(&folder);
            return Ok(None);
        };
        if !program.target.is_empty() {
            return Ok(Some(Target {
                program: Some(name),
                ..Target::of_tool(&folder, &program.target)
            }));
        }
        let main = inside(&folder, &program.main);
        if !main.is_file() {
            return Err(t!(
                "“{name}” starts in {main}, which doesn't exist. Change it in the menu beside Run.",
                name,
                main = program.main
            ));
        }
        Ok(Some(Target {
            main,
            program: Some(name),
            built_as: None,
        }))
    }

    pub(super) fn choose_to_run(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        match name {
            Some(name) => self.session.programs.insert(folder, name),
            None => self.session.programs.remove(&folder),
        };
        self.choose_target(None, cx);
        self.save_session(cx);
        cx.notify();
    }

    /// The menu beside Run.
    pub(super) fn render_programs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let folder = self.folder.clone()?;
        let look = look(cx).clone();
        let chosen = self.chosen_name().cloned();
        let target = self.chosen_target(cx).and_then(|target| target.built_as);
        let is_file = chosen.is_none() && target.is_none();
        let words = target.or(chosen.clone()).or_else(|| {
            let open = self.open_program(cx)?;
            let main = &open.main;
            // CMake knows the file by another name, which is what will run.
            if let Some(name) = open.built_as.clone().or_else(|| self.target_of(main, cx)) {
                return Some(name);
            }
            Some(main.file_name()?.to_string_lossy().into_owned())
        });
        // A long name would push the search field away.
        let words = words.map(|words| match words.char_indices().nth(LONGEST) {
            Some((end, _)) => format!("{}…", &words[..end]),
            None => words,
        });
        let this = cx.entity();
        let button = Button::new("programs")
            .ghost()
            .small()
            .dropdown_caret(true)
            .text_size(u(13.))
            .text_color(c(look.soft))
            .when_some(words, |button, name| button.label(name));
        let menu = button.dropdown_menu(move |menu, _, cx| {
            let choose = |name: Option<String>| {
                let this = this.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.choose_to_run(name.clone(), cx));
                }
            };
            // Without a project file that can be read, Run says what is wrong.
            let project = clover_project::load(&folder).unwrap_or_default();
            let mut menu = menu.label(t("What Run starts")).item(
                menu_item(t("The open file"))
                    .checked(is_file)
                    .on_click(choose(None)),
            );
            for program in project.programs.iter().flatten().cloned() {
                menu = menu.item(
                    menu_item(program.name.clone())
                        .checked(chosen.as_ref() == Some(&program.name))
                        .on_click(choose(Some(program.name))),
                );
            }
            menu = this.read(cx).builder_menu(menu, &project, &this, cx);
            let this = this.clone();
            menu.separator()
                .item(
                    menu_item(Command::ProgramOptions.label())
                        .action(Box::new(Do(Command::ProgramOptions))),
                )
                .item(
                    menu_item(Command::ProjectSettings.label())
                        .action(Box::new(Do(Command::ProjectSettings))),
                )
                .item(
                    menu_item(t("Add a program…")).on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.add_program(window, cx));
                    }),
                )
        });
        Some(menu.into_any_element())
    }

    /// The options of what Run starts now.
    pub(super) fn program_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = match self.chosen_program(cx) {
            Ok(chosen) => chosen.or_else(|| self.open_program(cx)),
            Err(problem) => {
                // The options are where a wrong path is repaired.
                let Some(name) = self.chosen_name().cloned() else {
                    return failed(problem, window, cx);
                };
                let main = self.folder.clone().unwrap_or_default().join(&name);
                Some(Target {
                    main,
                    program: Some(name),
                    built_as: None,
                })
            }
        };
        let Some(target) = target else {
            return tell(t("Open the C or C++ file that has main first."), window, cx);
        };
        if self.is_untitled(&target.main, cx) {
            return tell(
                t("Save the file first. Its options are kept beside it."),
                window,
                cx,
            );
        }
        let folder = self.project_folder(&target.main);
        let project = match clover_project::load(&folder) {
            Ok(project) => project,
            Err(problem) => return failed(problem, window, cx),
        };
        let is_chosen = target.built_as.is_some();
        let by_tool = match (&target.built_as, &target.program) {
            (None, None) => self.target_of(&target.main, cx),
            (name, _) => name.clone(),
        };
        let known = match (&target.program, &by_tool) {
            (Some(name), _) => project.program(name),
            (None, Some(name)) => {
                let mut all = project.programs.iter().flatten();
                all.find(|program| program.target == *name)
            }
            (None, None) => project.program_of(&folder, &target.main),
        };
        if let Some(program) = known.cloned() {
            let before = Some(program.name.clone());
            return self.open_form(&folder, before, program, false, window, cx);
        }
        let program = match by_tool {
            Some(name) => {
                let main = self.main_of(&name, cx);
                let main = main.and_then(|main| within(&folder, &main));
                Program {
                    main: main.unwrap_or_default(),
                    target: name.clone(),
                    ..named(&name, &project)
                }
            }
            None => new_program(&folder, &target.main, &project),
        };
        self.open_form(&folder, None, program, is_chosen, window, cx);
    }

    /// How everything in the project is built, whatever the settings of the user say.
    pub(super) fn project_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return tell(t("Open the folder of your project first."), window, cx);
        };
        let project = match clover_project::load(&folder) {
            Ok(project) => project,
            Err(problem) => return failed(problem, window, cx),
        };
        let tool = self.builder.read(cx).system();
        let tool = tool.filter(|tool| !tool.is_only_read()).map(System::name);
        let this = cx.weak_entity();
        let done = move |cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.list_files(cx));
        };
        let this = cx.weak_entity();
        let topics = topics(&folder);
        let advise = move |chosen: &[Topic], window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.choose_topics(chosen, window, cx));
        };
        let advice = project_settings::Advice {
            topics,
            save: Rc::new(advise),
        };
        project_settings::open(folder, &project, tool, advice, done, window, cx);
    }

    fn add_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let project = match clover_project::load(&folder) {
            Ok(project) => project,
            Err(problem) => return failed(problem, window, cx),
        };
        let open = self.open_program(cx).map(|target| target.main);
        let open = open.filter(|main| main.starts_with(&folder));
        let program = open.map(|main| new_program(&folder, &main, &project));
        self.open_form(&folder, None, program.unwrap_or_default(), true, window, cx);
    }

    fn open_form(
        &mut self,
        folder: &Path,
        before: Option<String>,
        program: Program,
        choose: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let old = before.clone();
        let target = Some(program.target.clone()).filter(|target| !target.is_empty());
        let done = move |name: Option<String>, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                let was_chosen = old.is_some() && this.chosen_name() == old.as_ref();
                match (name, &target) {
                    // Without its options, it is still a program of CMake.
                    (None, Some(target)) if was_chosen => {
                        this.choose_target(Some(target.clone()), cx);
                    }
                    (name, _) if choose || was_chosen => this.choose_to_run(name, cx),
                    _ => {}
                }
                this.list_files(cx);
            });
        };
        program_form::open(folder.to_owned(), before, program, done, window, cx);
    }

    fn is_untitled(&self, path: &Path, cx: &App) -> bool {
        self.documents().into_iter().any(|document| {
            let document = document.read(cx);
            document.untitled && document.path == path
        })
    }

    /// Keeps the project file right when something it names moves.
    pub(super) fn follow_in_project(
        &mut self,
        from: &Path,
        to: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        // A damaged file is not ours to repair.
        let Ok(mut project) = clover_project::load(&folder) else {
            return;
        };
        if project.moved(&folder, from, to)
            && let Err(error) = clover_project::save(&folder, &project)
        {
            failed(
                t!("{FILE_NAME} can't be changed: {error}", FILE_NAME, error),
                window,
                cx,
            );
        }
    }

    /// Files that include something name its place, and so do the files of a build.
    /// After a move, those that would not find it anymore get the new one.
    pub(super) fn repair_names(
        &mut self,
        from: &Path,
        to: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let project = clover_project::load(&folder).unwrap_or_default();
        let options = project.options(&folder, &settings(cx).build.options);
        let after: Vec<PathBuf> = options
            .include_folders
            .into_iter()
            .map(Into::into)
            .collect();
        let mut before: Vec<_> = after
            .iter()
            .map(|path| new_path(path, to, from).unwrap_or(path.clone()))
            .collect();
        // This folder counts without being named, until it has another name.
        if project.include.is_none() && from == folder.join("include") {
            before.insert(0, from.to_owned());
        }
        let change = Move {
            from: from.to_owned(),
            to: to.to_owned(),
            before,
            after,
        };
        let files: Vec<_> = self
            .files
            .iter()
            .filter(|path| {
                language::of_source(path).is_some()
                    || language::is_header(path)
                    || builds::is_build_file(path)
            })
            .map(|path| new_path(path, from, to).unwrap_or(path.clone()))
            .collect();
        // What is written but not saved is only in the editors.
        let open: Vec<_> = self
            .documents()
            .iter()
            .map(|document| document.read(cx).path.clone())
            .collect();
        let before = self.files.clone();
        let name = PathBuf::from(from.file_name().unwrap_or_default());
        let repair = move |path: &Path, text: &str| {
            if builds::is_build_file(path) {
                return builds::repair(&change, &folder, &before, path, text);
            }
            Repaired {
                text: change.repair(path, text),
                unclear: false,
            }
        };
        let repair = Arc::new(repair);
        let looking = repair.clone();
        let work = cx.background_executor().spawn(async move {
            let needs_repair = |path: &PathBuf| {
                open.contains(path)
                    || fs::read(path)
                        .ok()
                        .and_then(|bytes| text::decode(&bytes))
                        .is_some_and(|text| looking(path, &text.source) != Repaired::default())
            };
            files.into_iter().filter(needs_repair).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let files = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (count, builds) = (Cell::new(0), RefCell::new(Vec::new()));
                let unclear = RefCell::new(Vec::new());
                let new = |path: &Path, text: &str| {
                    let repaired = repair(path, text);
                    if repaired.unclear {
                        unclear.borrow_mut().push(path.to_owned());
                    }
                    let text = repaired.text?;
                    if builds::is_build_file(path) {
                        builds.borrow_mut().push(path.to_owned());
                    } else {
                        count.set(count.get() + 1);
                    }
                    Some(text)
                };
                let failures = this.change_files(&files, new, window, cx);
                if !failures.is_empty() {
                    let words = t("These files still name the old place:");
                    failed(format!("{words} {}", failures.join(", ")), window, cx);
                }
                let mut updated = Vec::new();
                match count.get() {
                    0 => {}
                    count => updated.push(plural(
                        count,
                        "the #include lines of {count} file",
                        "the #include lines of {count} files",
                        &[],
                    )),
                }
                updated.extend(builds.into_inner().iter().map(|path| this.short_path(path)));
                if !updated.is_empty() {
                    let words = all_of(&updated);
                    tell(t!("Updated {words}.", words), window, cx);
                }
                let unclear = unclear.into_inner();
                if !unclear.is_empty() {
                    let old = name.display();
                    let files: Vec<_> = unclear.iter().map(|path| this.short_path(path)).collect();
                    let words = t!(
                        "{names} may still mean {old} by its old name. Look at it before you build.",
                        names = files.join(", "),
                        old
                    );
                    warn(words, window, cx);
                }
            });
        })
        .detach();
    }
}

/// A program that starts in this file, with a name that no other has.
fn new_program(folder: &Path, main: &Path, project: &Project) -> Program {
    let stem = main.file_stem().unwrap_or_default().to_string_lossy();
    Program {
        main: within(folder, main).unwrap_or_default(),
        ..named(&stem, project)
    }
}

fn named(wish: &str, project: &Project) -> Program {
    let name = (1..)
        .map(|count| match count {
            1 => wish.to_owned(),
            _ => format!("{wish} {count}"),
        })
        .find(|name| project.program(name).is_none());
    Program {
        name: name.unwrap_or_default(),
        ..Program::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_new_program_gets_a_free_name() {
        let (folder, main) = (Path::new("/p"), Path::new("/p/src/main.c"));
        let mut project = Project::default();
        let first = new_program(folder, main, &project);
        assert_eq!((&*first.name, &*first.main), ("main", "src/main.c"));
        project.put(None, first);
        assert_eq!(new_program(folder, main, &project).name, "main 2");
    }
}
