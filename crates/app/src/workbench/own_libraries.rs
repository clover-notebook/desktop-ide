//! The libraries that a person added: adding, using and removing them.

use std::path::PathBuf;

use clover_libraries::own::{Door, From, Own};
use clover_toolchain::language::{self, Language};
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::cmake_libraries::Library;
use super::run::{Goal, Target};
use super::{Panel, Workbench};
use crate::ask::{Answer, ask, failed, tell};
use crate::library_page::OwnAct;
use crate::own_library_form;

impl Workbench {
    pub(super) fn ask_for_own_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let done = move |from, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.open_libraries(None, window, cx);
                this.library_page.update(cx, |page, cx| page.show_added(cx));
                this.add_own_library(from, window, cx);
            });
        };
        own_library_form::open(done, window, cx);
    }

    fn add_own_library(&mut self, from: From, window: &mut Window, cx: &mut Context<Self>) {
        let is_signed_in = self.github.read(cx).account().is_some();
        let From::GitHub(origin) = from else {
            return self.add_own_library_now(from, window, cx);
        };
        if !is_signed_in {
            return self.add_own_library_now(From::GitHub(origin), window, cx);
        }
        // It may be one that only this account can see.
        let door = self.github.update(cx, |github, cx| {
            github.ask(
                |keeper| {
                    Ok(Door {
                        api: keeper.server.api().to_owned(),
                        key: keeper.key()?.reveal().to_owned(),
                    })
                },
                cx,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            // Without a key, those that everybody may see still work.
            let from = match door.await {
                Ok(door) => From::Private(origin, door),
                Err(_) => From::GitHub(origin),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.add_own_library_now(from, window, cx);
            });
        })
        .detach();
    }

    fn add_own_library_now(&mut self, from: From, window: &mut Window, cx: &mut Context<Self>) {
        let compiler = self.compiler(cx).cloned();
        let work = self
            .libraries
            .update(cx, |libraries, cx| libraries.add_own(from, compiler, cx));
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let name = match result {
                    Ok(name) => name,
                    Err(problem) => {
                        let words = t!("The library can't be added. {problem}", problem);
                        return failed(words, window, cx);
                    }
                };
                let libraries = this.libraries.read(cx);
                // The card says what is wrong.
                if libraries.problems(&name).is_empty()
                    && let Some(line) = libraries.find_own(&name).and_then(|own| own.include_line())
                {
                    let words = t!("{name} is ready. Write {line} to use it.", name, line);
                    tell(words, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn on_own_library(
        &mut self,
        act: &OwnAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = match act {
            OwnAct::Add => return self.ask_for_own_library(window, cx),
            OwnAct::Include(name)
            | OwnAct::Leave(name)
            | OwnAct::Update(name)
            | OwnAct::Example(name)
            | OwnAct::Folder(name)
            | OwnAct::Problem(name)
            | OwnAct::Remove(name) => name,
        };
        let libraries = self.libraries.read(cx);
        let Some(own) = libraries.find_own(name).cloned() else {
            return;
        };
        let library = own.state.as_ref().ok();
        match act {
            OwnAct::Include(_) if self.is_cmake_project(cx) => {
                let library = self.for_cmake(own, cx);
                self.add_cmake_library(library, None, None, window, cx);
            }
            OwnAct::Leave(_) => {
                let library = self.for_cmake(own, cx);
                self.remove_cmake_library(library.id(), name.clone(), window, cx);
            }
            OwnAct::Include(_) => {
                if let (Some(line), Some(library)) = (own.include_line(), library) {
                    self.include_library(name, &line, library.is_cpp, window, cx);
                }
            }
            OwnAct::Update(_) => {
                if let Some(origin) = own.entry.origin {
                    self.add_own_library(From::GitHub(origin), window, cx);
                }
            }
            OwnAct::Example(_) => {
                let Some(example) = library.and_then(|library| library.examples.first()) else {
                    return;
                };
                let path = own.root().join(example);
                match std::fs::read_to_string(&path) {
                    Ok(source) => {
                        let is_cpp = language::of_source(&path) == Some(Language::Cpp);
                        let extension = if is_cpp { "cpp" } else { "c" };
                        self.new_untitled(extension, &source, window, cx);
                    }
                    Err(error) => failed(
                        t!("{example} can't be read: {error}", example, error),
                        window,
                        cx,
                    ),
                }
            }
            OwnAct::Folder(_) => cx.reveal_path(&own.root()),
            OwnAct::Problem(_) => {
                let problems = libraries.problems(name).to_vec();
                self.show_problems(problems, cx);
                self.show_panel(Panel::Problems, cx);
            }
            OwnAct::Remove(_) => {
                let name = name.clone();
                let detail = if libraries.is_copy(&own) {
                    t(
                        "Its files in Clover Notebook are deleted. Programs that include it can't be built anymore.",
                    )
                } else {
                    t("Its folder stays as it is. Programs that include it can't be built anymore.")
                };
                let this = cx.entity();
                let title = t!("Remove {name}?", name);
                let remove = Answer::new(t("Remove"), move |window, cx| {
                    let removed = this.update(cx, |this, cx| {
                        this.libraries
                            .update(cx, |libraries, cx| libraries.remove_own(&name, cx))
                    });
                    if let Err(error) = removed {
                        failed(
                            t!("{name} can't be removed: {error}", name, error),
                            window,
                            cx,
                        );
                    }
                });
                let answers = vec![Answer::close(t("Cancel")), remove.main()];
                ask(title, detail, answers, window, cx);
            }
            OwnAct::Add => {}
        }
    }

    /// Everything that CMake files for a library of the person are written from.
    fn for_cmake(&self, own: Own, cx: &App) -> Library {
        let libraries = self.libraries.read(cx);
        let all = libraries.own().to_vec();
        Library::Own(Box::new(own), all, libraries.own_shelf().clone())
    }

    /// CMake doesn't know the libraries of the person, so a program that includes one of
    /// them has to say it. `missing` are the headers that it lacks, and where.
    pub(super) fn offer_own_library(
        &mut self,
        missing: &[(&PathBuf, &str)],
        target: &Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let own = self.libraries.read(cx).own();
        let found = missing.iter().find_map(|(file, header)| {
            let own = own.iter().find(|own| own.header(header).is_some())?;
            Some(((*file).clone(), own.clone()))
        });
        let Some((file, own)) = found else {
            return false;
        };
        let library = self.for_cmake(own, cx);
        let this = cx.entity();
        let then = (target.clone(), goal);
        let act = match goal {
            Goal::Build => t("Add and build"),
            _ => t("Add and run"),
        };
        let add = Answer::new(act, {
            let library = library.clone();
            move |window, cx| {
                this.update(cx, |this, cx| {
                    let needs_it = this.cmake_target_of(&file, cx);
                    let then = Some(then.clone());
                    this.add_cmake_library(library.clone(), needs_it, then, window, cx);
                });
            }
        });
        ask(
            t!("This program needs {name}", name = library.name()),
            t(
                "It is one of your libraries. One button adds it to the CMake files of the project, and CMake then builds it with your program.",
            ),
            vec![Answer::close(t("Cancel")), add.main()],
            window,
            cx,
        );
        true
    }

    /// A header is missing because the library of the person that has it doesn't compile.
    /// The mistakes there are what helps.
    pub(super) fn explain_own_library(
        &mut self,
        missing: &[&str],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let libraries = self.libraries.read(cx);
        let broken = libraries.own().iter().find(|own| {
            let is_broken = !libraries.problems(&own.entry.name).is_empty();
            let offers = |header: &&str| match &own.state {
                Ok(_) => own.header(header).is_some(),
                // Nobody knows its headers now.
                Err(_) => true,
            };
            is_broken && missing.iter().any(offers)
        });
        let Some(own) = broken else {
            return false;
        };
        let name = own.entry.name.clone();
        let problems = libraries.problems(&name).to_vec();
        self.show_problems(problems, cx);
        let words = t!(
            "The program needs your library {name}, which can't be built. Its mistakes are in the list below.",
            name
        );
        tell(words, window, cx);
        true
    }
}
