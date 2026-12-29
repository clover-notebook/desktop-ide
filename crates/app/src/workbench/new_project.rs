//! Making a new project and opening it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use clover_libraries::recipe;
use clover_settings::commands::Command;
use clover_templates::{Kind, Wish};
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::ask::{failed, tell};
use crate::preferences::{settings, shortcut};
use crate::project_form::{self, Choice};
use crate::{places, setup};

impl Workbench {
    /// Where projects from the app go, if nobody chose another folder.
    pub(super) fn projects_folder(&self) -> PathBuf {
        let usual = || places::home().join("Clover Notebook");
        self.session.copies_folder.clone().unwrap_or_else(usual)
    }

    pub(super) fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        project_form::open(
            &self.projects_folder(),
            self.session.new_project.clone(),
            move |choice, window, cx| {
                this.update(cx, |this, cx| match choice {
                    Choice::FromGitHub => this.show_side(super::Side::GitHub, cx),
                    Choice::Make {
                        wish,
                        folder,
                        habits,
                    } => {
                        let has_git = habits.has_git;
                        this.session.new_project = habits;
                        this.make_project(&wish, &folder, has_git, window, cx);
                    }
                });
            },
            window,
            cx,
        );
    }

    fn make_project(
        &mut self,
        wish: &Wish,
        folder: &Path,
        has_git: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = match clover_templates::write(folder, &clover_templates::files(wish)) {
            Ok(first) => first,
            Err(error) => {
                let words = t!("The project can't be made: {error}", error);
                return failed(words, window, cx);
            }
        };
        self.session.copies_folder = folder.parent().map(PathBuf::from);
        // Every file in it comes from us.
        self.session.trust(folder);
        self.open_folder(folder, window, cx);
        self.open_file(&first, window, cx);
        let project = clover_project::load(folder).unwrap_or_default();
        let main = project.programs.iter().flatten().next();
        if let Some(program) = main {
            // So Run starts it from each of its files.
            self.choose_to_run(Some(program.name.clone()), cx);
        }
        let coming = self.get_libraries(project.libraries.into_keys().collect(), cx);
        if has_git {
            self.create_repository(window, cx);
        }
        let run = shortcut(Command::Run, cx);
        let words = match (wish.kind, run) {
            (Kind::Library, _) => t!("{name} is ready.", name = wish.name),
            (_, Some(keys)) => t!("{name} is ready. {keys} runs it.", name = wish.name, keys),
            (_, None) => t!("{name} is ready.", name = wish.name),
        };
        let words = match coming {
            Some(name) => t!(
                "{words} {name} is on its way: until it is here, the editor doesn't know its names.",
                words,
                name
            ),
            None => words,
        };
        tell(words, window, cx);
        if wish.kind.is_code() && !settings(cx).build.setup_done {
            let language = match wish.is_cpp() {
                true => clover_toolchain::language::Language::Cpp,
                false => wish.language,
            };
            // The files were made with the standards before this window.
            let (made, folder) = (wish.clone(), folder.to_owned());
            let follow = move |window: &mut Window, cx: &mut App| {
                let options = &settings(cx).build.options;
                let now = Wish {
                    c_standard: options.c_standard,
                    cpp_standard: options.cpp_standard,
                    ..made.clone()
                };
                if let Err(error) = clover_templates::change(&folder, &made, &now) {
                    failed(t!("The files can't be written: {error}", error), window, cx);
                }
            };
            setup::open_and_then(language, follow, window, cx);
        }
        self.save_session(cx);
    }

    /// Gets them ready while someone looks at the code. A run waits for them too, and
    /// says what is wrong if they can't be had. The answer names one that takes time.
    fn get_libraries(&mut self, ids: Vec<String>, cx: &mut Context<Self>) -> Option<&'static str> {
        let compiler = self.compiler(cx).cloned()?;
        let first = recipe::find(ids.first()?)?;
        let stop = Arc::new(AtomicBool::new(false));
        let work = self.libraries.update(cx, |libraries, cx| {
            libraries.prepare(ids, None, &compiler, stop, cx)
        });
        cx.spawn(async move |this, cx| {
            if work.await.is_ok() {
                // The help with code finds their headers now.
                let _ = this.update(cx, |this, cx| this.set_up_code(cx));
            }
        })
        .detach();
        let is_coming = self.libraries.read(cx).progress(&first.id).is_some();
        is_coming.then_some(first.name.as_str())
    }
}
