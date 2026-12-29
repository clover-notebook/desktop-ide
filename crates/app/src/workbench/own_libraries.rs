//! The libraries that a person added: adding, using and removing them.

use clover_libraries::own::From;
use clover_toolchain::language::{self, Language};
use clover_words::t;
use gpui_kit::{prelude::*, *};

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
