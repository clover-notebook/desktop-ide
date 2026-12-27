//! The programs of a project: which one Run starts, what it gets, and keeping it
//! whole when files move.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use clover_project::includes::Move;
use clover_project::{FILE_NAME, Program, Project, inside, within};
use clover_settings::commands::Command;

use clover_toolchain::language;
use clover_workspace::files::new_path;
use clover_workspace::text;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::{prelude::*, *};

use super::Workbench;
use super::run::Target;
use crate::ask::{failed, tell};
use crate::look::{c, look, u};
use crate::preferences::{Do, settings};
use crate::program_form;

/// How many letters of a program's name fit beside Run.
const LONGEST: usize = 24;

impl Workbench {
    fn chosen_name(&self) -> Option<&String> {
        self.session.programs.get(self.folder.as_ref()?)
    }

    /// The program that someone chose beside Run, if the project still has it.
    pub(super) fn chosen_program(&mut self) -> Result<Option<Target>, String> {
        let (Some(folder), Some(name)) = (self.folder.clone(), self.chosen_name().cloned()) else {
            return Ok(None);
        };
        let project = clover_project::load(&folder)?;
        let Some(program) = project.program(&name) else {
            self.session.programs.remove(&folder);
            return Ok(None);
        };
        let main = inside(&folder, &program.main);
        if !main.is_file() {
            return Err(format!(
                "“{name}” starts in {}, which doesn't exist. Change it in the menu beside Run.",
                program.main
            ));
        }
        Ok(Some(Target {
            main,
            program: Some(name),
        }))
    }

    fn choose_to_run(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        match name {
            Some(name) => self.session.programs.insert(folder, name),
            None => self.session.programs.remove(&folder),
        };
        self.save_session(cx);
        cx.notify();
    }

    /// The menu beside Run.
    pub(super) fn render_programs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let folder = self.folder.clone()?;
        let look = look(cx).clone();
        let chosen = self.chosen_name().cloned();
        let words = chosen.clone().or_else(|| {
            let main = self.open_program(cx)?.main;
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
        let menu = button.dropdown_menu(move |menu, _, _| {
            let choose = |name: Option<String>| {
                let this = this.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.choose_to_run(name.clone(), cx));
                }
            };
            // Without a project file that can be read, Run says what is wrong.
            let project = clover_project::load(&folder).unwrap_or_default();
            let mut menu = menu.label("What Run starts").item(
                PopupMenuItem::new("The open file")
                    .checked(chosen.is_none())
                    .on_click(choose(None)),
            );
            for program in project.programs.into_iter().flatten() {
                menu = menu.item(
                    PopupMenuItem::new(program.name.clone())
                        .checked(chosen.as_ref() == Some(&program.name))
                        .on_click(choose(Some(program.name))),
                );
            }
            let this = this.clone();
            menu.separator()
                .item(
                    PopupMenuItem::new(Command::ProgramOptions.label())
                        .action(Box::new(Do(Command::ProgramOptions))),
                )
                .item(
                    PopupMenuItem::new("Add a program…").on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.add_program(window, cx));
                    }),
                )
        });
        Some(menu.into_any_element())
    }

    /// The options of what Run starts now.
    pub(super) fn program_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = match self.chosen_program() {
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
                })
            }
        };
        let Some(target) = target else {
            return tell("Open the C or C++ file that has main first.", window, cx);
        };
        if self.is_untitled(&target.main, cx) {
            return tell(
                "Save the file first. Its options are kept beside it.",
                window,
                cx,
            );
        }
        let folder = self.project_folder(&target.main);
        let project = match clover_project::load(&folder) {
            Ok(project) => project,
            Err(problem) => return failed(problem, window, cx),
        };
        let known = match &target.program {
            Some(name) => project.program(name),
            None => project.program_of(&folder, &target.main),
        };
        match known.cloned() {
            Some(program) => {
                let before = Some(program.name.clone());
                self.open_form(&folder, before, program, false, window, cx);
            }
            None => {
                let program = new_program(&folder, &target.main, &project);
                self.open_form(&folder, None, program, false, window, cx);
            }
        }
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
        let done = move |name: Option<String>, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                let was_chosen = old.is_some() && this.chosen_name() == old.as_ref();
                if choose || was_chosen {
                    this.choose_to_run(name, cx);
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
            failed(format!("{FILE_NAME} can't be changed: {error}"), window, cx);
        }
    }

    /// Files that include something name its place. After a move, those that would
    /// not find it anymore get the new one.
    pub(super) fn repair_includes(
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
            .filter(|path| language::of_source(path).is_some() || language::is_header(path))
            .map(|path| new_path(path, from, to).unwrap_or(path.clone()))
            .collect();
        // What is written but not saved is only in the editors.
        let open: Vec<_> = self
            .documents()
            .iter()
            .map(|document| document.read(cx).path.clone())
            .collect();
        let looking = change.clone();
        let work = cx.background_executor().spawn(async move {
            let needs_repair = |path: &PathBuf| {
                open.contains(path)
                    || fs::read(path)
                        .ok()
                        .and_then(|bytes| text::decode(&bytes))
                        .is_some_and(|text| looking.repair(path, &text.source).is_some())
            };
            files.into_iter().filter(needs_repair).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let files = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let count = Cell::new(0);
                let repair = |path: &Path, text: &str| {
                    let repaired = change.repair(path, text)?;
                    count.set(count.get() + 1);
                    Some(repaired)
                };
                let failures = this.change_files(&files, repair, window, cx);
                if !failures.is_empty() {
                    let words = "The #include lines in these files still name the old place.";
                    return failed(format!("{words} {}", failures.join(", ")), window, cx);
                }
                match count.get() {
                    0 => {}
                    1 => tell("Updated the #include lines of 1 file.", window, cx),
                    count => {
                        let words = format!("Updated the #include lines of {count} files.");
                        tell(words, window, cx)
                    }
                }
            });
        })
        .detach();
    }
}

/// A program that starts in this file, with a name that no other has.
fn new_program(folder: &Path, main: &Path, project: &Project) -> Program {
    let stem = main.file_stem().unwrap_or_default().to_string_lossy();
    let name = (1..)
        .map(|count| match count {
            1 => stem.to_string(),
            _ => format!("{stem} {count}"),
        })
        .find(|name| project.program(name).is_none());
    Program {
        name: name.unwrap_or_default(),
        main: within(folder, main).unwrap_or_default(),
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
