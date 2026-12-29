//! Adding libraries to the project, and which of them a program uses.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use clover_libraries::Problem;
use clover_libraries::recipe::{self, Recipe};
use clover_project::Project;
use clover_project::includes::insertion;
use clover_toolchain::build::Outcome;
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::Options;
use clover_words::{msg, t};
use gpui_kit::{prelude::*, *};

use super::run::{Goal, Target};
use super::{Tab, Workbench, cmake_libraries};
use crate::ask::{Answer, ask, failed, tell};
use crate::builder::System;
use crate::edits::Edit;
use crate::library_page::{LibraryEvent, LibraryPage};

pub(super) const NO_COMPILER: &str = msg(
    "Libraries are built for a compiler, and there is none on this computer yet. Run a program first: Clover Notebook then says how to get one.",
);

impl Workbench {
    /// Brings the page to the front, with only the libraries that fit some words.
    pub(super) fn open_libraries(
        &mut self,
        words: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.library_page.clone();
        self.libraries.update(cx, |it, cx| it.look_at_own(cx));
        if let Some(words) = words {
            page.update(cx, |page, cx| page.find(words, window, cx));
        }
        for (pane, tabs) in self.panes.iter().enumerate() {
            let found = tabs.tabs.iter();
            let found = found
                .enumerate()
                .find(|(_, tab)| matches!(tab, Tab::Libraries(_)));
            if let Some((tab, _)) = found {
                return self.activate(pane, tab, window, cx);
            }
        }
        self.add_tab(Tab::Libraries(page), window, cx);
    }

    /// Tells the page about the project while someone looks at it.
    pub(super) fn follow_libraries(&mut self, cx: &mut Context<Self>) {
        let is_shown =
            |pane: &super::Pane| matches!(pane.tabs.get(pane.active), Some(Tab::Libraries(_)));
        if !self.panes.iter().any(is_shown) {
            return;
        }
        let name = self.folder.as_ref().map(|folder| {
            let name = folder.file_name().unwrap_or(folder.as_os_str());
            name.to_string_lossy().into_owned()
        });
        let has_cmake = self.is_cmake_project(cx);
        let chosen = match &self.folder {
            Some(folder) if has_cmake => cmake_libraries::used(folder),
            Some(folder) => {
                // Whoever changes something gets to know that the file is damaged.
                let project = clover_project::load(folder);
                project.unwrap_or_default().libraries
            }
            None => Default::default(),
        };
        self.library_page.update(cx, |page, cx| {
            let is_same = page.project == name && page.has_cmake == has_cmake;
            if !is_same || page.chosen != chosen {
                page.set_project(name, chosen, has_cmake, cx);
            }
        });
    }

    pub(super) fn on_library_page(
        &mut self,
        _: &Entity<LibraryPage>,
        event: &LibraryEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            LibraryEvent::Add(library) if self.is_cmake_project(cx) => {
                self.add_cmake_library(library, None, None, window, cx);
            }
            LibraryEvent::Remove(library) if self.is_cmake_project(cx) => {
                self.remove_cmake_library(library, window, cx);
            }
            LibraryEvent::Add(library) => self.add_library(library, None, window, cx),
            LibraryEvent::Install(libraries) => {
                self.install_libraries(libraries.clone(), window, cx);
            }
            LibraryEvent::Remove(library) => {
                if self.change_libraries(library, false, window, cx) {
                    self.set_up_code(cx);
                }
            }
            LibraryEvent::Delete(library) => {
                let deleted = self
                    .libraries
                    .update(cx, |libraries, cx| libraries.delete(library, cx));
                if let Err(error) = deleted {
                    let name = &library.name;
                    failed(
                        t!("{name} can't be deleted: {error}", name, error),
                        window,
                        cx,
                    );
                }
                self.set_up_code(cx);
            }
            LibraryEvent::Example { source, is_cpp } => {
                let extension = if *is_cpp { "cpp" } else { "c" };
                self.new_untitled(extension, source, window, cx);
            }
            LibraryEvent::Own(act) => self.on_own_library(act, window, cx),
        }
    }

    /// Gets libraries for every project of this computer.
    fn install_libraries(
        &mut self,
        chosen: Vec<&'static Recipe>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(compiler) = self.compiler(cx).cloned() else {
            return failed(t(NO_COMPILER), window, cx);
        };
        let work = self
            .libraries
            .update(cx, |libraries, cx| libraries.install(chosen, &compiler, cx));
        cx.spawn_in(window, async move |this, cx| {
            let results = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_up_code(cx);
                let (words, problems) = tell_results(&results);
                if let Some(words) = words {
                    tell(words, window, cx);
                }
                for problem in problems {
                    failed(problem, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Gets a library and notes it in the open project, if there is one. Then it runs
    /// the program that lacked it.
    fn add_library(
        &mut self,
        library: &'static Recipe,
        then: Option<(Target, Goal)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(compiler) = self.compiler(cx).cloned() else {
            return failed(t(NO_COMPILER), window, cx);
        };
        let folder = self.folder.clone().filter(|folder| {
            // A program from elsewhere has nothing to do with the project.
            let main = then.as_ref().map(|(target, _)| &target.main);
            main.is_none_or(|main| main.starts_with(folder))
        });
        let work = self.libraries.update(cx, |libraries, cx| {
            let stop = Arc::new(AtomicBool::new(false));
            libraries.prepare(vec![library.id.clone()], None, &compiler, stop, cx)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(_) => {}
                    Err(Outcome::Failed { problems, .. }) => {
                        let words = problems.into_iter().map(|problem| problem.message);
                        return failed(words.collect::<String>(), window, cx);
                    }
                    Err(_) => return,
                }
                // Another folder can be open by now.
                let is_same = folder.is_some() && this.folder == folder;
                if is_same && !this.change_libraries(library, true, window, cx) {
                    return;
                }
                this.set_up_code(cx);
                match then {
                    // Other tests often lack the same library.
                    Some((_, Goal::Test)) => this.run_failed_tests(window, cx),
                    Some((target, goal)) => this.run_target(target, goal, window, cx),
                    None if is_same => {
                        let name = &library.name;
                        let line = library.include_line();
                        this.include_library(name, line, library.is_cpp(), window, cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Writes into the project file that it uses a library, or doesn't anymore.
    fn change_libraries(
        &mut self,
        library: &Recipe,
        is_used: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(folder) = self.folder.clone() else {
            return false;
        };
        let result = clover_project::load(&folder).and_then(|mut project| {
            if is_used {
                let version = library.version.clone();
                project.libraries.insert(library.id.clone(), version);
            } else {
                project.libraries.remove(&library.id);
            }
            clover_project::save(&folder, &project).map_err(|error| error.to_string())
        });
        if let Err(problem) = &result {
            failed(
                t!("The project can't be changed: {problem}", problem),
                window,
                cx,
            );
        }
        cx.notify();
        result.is_ok()
    }

    /// Writes the `#include` line into the file that someone worked in last.
    pub(super) fn include_library(
        &mut self,
        library: &str,
        line: &str,
        is_cpp: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.last_document.as_ref().and_then(WeakEntity::upgrade);
        let fits = |document: &Entity<crate::document::Document>| {
            let document = document.read(cx);
            let language = language::of_source(&document.path);
            document.editor().is_some()
                && match is_cpp {
                    true => language == Some(Language::Cpp),
                    false => language.is_some(),
                }
        };
        let is_open = |document: &Entity<_>| self.documents().contains(document);
        let document = document.filter(|document| is_open(document) && fits(document));
        let Some(document) = document else {
            let words = t!(
                "{library} can be used now. Write {line} to use it.",
                library,
                line
            );
            return tell(words, window, cx);
        };
        let mut is_new = false;
        document.update(cx, |document, cx| {
            document.edit(window, cx, |source, selection| {
                let (at, text) = insertion(source, line)?;
                is_new = true;
                let moved = |place: usize| {
                    if place >= at {
                        place + text.len()
                    } else {
                        place
                    }
                };
                Some(Edit {
                    range: at..at,
                    selection: moved(selection.start)..moved(selection.end),
                    text: text.clone(),
                })
            });
        });
        let name = document.read(cx).name();
        let words = match is_new {
            true => t!(
                "{library} can be used now, and {name} includes it.",
                library,
                name
            ),
            false => t!(
                "{library} can be used now. {name} includes it already.",
                library,
                name
            ),
        };
        tell(words, window, cx);
    }

    /// A build failed because a header is missing. If it is one of a library that we
    /// have, one button gets it.
    pub(super) fn offer_library(
        &mut self,
        problems: &[Diagnostic],
        target: Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let errors = problems.iter().filter(|it| it.severity == Severity::Error);
        let missing =
            errors.filter_map(|problem| Some((&problem.file, missing_header(&problem.message)?)));
        let missing: Vec<(&PathBuf, &str)> = missing.collect();
        let headers: Vec<&str> = missing.iter().map(|(_, header)| *header).collect();
        if self.explain_own_library(&headers, window, cx) {
            return;
        }
        let known = |(file, header): &(&PathBuf, &str)| {
            Some(((*file).clone(), recipe::with_header(header)?))
        };
        let Some((file, library)) = missing.iter().find_map(known) else {
            return;
        };
        let tool = self.builder.read(cx).system().filter(|system| {
            // The app builds everything else itself.
            target.built_as.is_some() && *system != System::List
        });
        let is_in_project = self
            .folder
            .as_ref()
            .is_some_and(|folder| target.main.starts_with(folder));
        let needs = t!("This program needs {name}", name = library.name);
        if let Some(tool) = tool.filter(|tool| *tool != System::CMake) {
            let name = tool.name();
            let words = t!(
                "{summary} {name} builds this project, so its file has to say where {other} comes from. Clover Notebook can only write that for CMake.",
                summary = library.summary,
                name,
                other = library.name
            );
            let page = Answer::new(t("Open its page"), |_, cx| {
                cx.open_url(&library.documentation)
            });
            return ask(
                needs,
                words,
                vec![Answer::close(t("Close")).main(), page],
                window,
                cx,
            );
        }
        let is_cmake = tool.is_some();
        let act = match (is_in_project, goal) {
            (true, Goal::Build) => t("Add and build"),
            (true, _) => t("Add and run"),
            (false, Goal::Build) => t("Get and build"),
            (false, _) => t("Get and run"),
        };
        let detail = match is_in_project {
            _ if is_cmake => t(
                "One button adds it to the CMake files of the project. CMake then downloads it and builds it with your program.",
            ),
            true => t(
                "One button downloads it, builds it for this computer and adds it to the project.",
            ),
            false => t("One button downloads it and builds it for this computer."),
        };
        let detail = t!(
            "{summary} {detail} Its license is {license}.",
            summary = library.summary,
            detail,
            license = library.license
        );
        let detail = match &library.terms {
            Some(terms) => format!("{detail} {terms}"),
            None => detail,
        };
        let this = cx.entity();
        let page = cx.entity();
        ask(
            needs,
            detail,
            vec![
                Answer::close(t("Cancel")),
                Answer::new(t("Show it"), move |window, cx| {
                    page.update(cx, |this, cx| {
                        this.open_libraries(Some(&library.name), window, cx);
                    });
                }),
                Answer::new(act, move |window, cx| {
                    let then = Some((target.clone(), goal));
                    this.update(cx, |this, cx| {
                        if is_cmake {
                            let needs_it = this.cmake_target_of(&file, cx);
                            this.add_cmake_library(library, needs_it, then, window, cx);
                        } else {
                            this.add_library(library, then, window, cx);
                        }
                    });
                })
                .main(),
            ],
            window,
            cx,
        );
    }
}

/// What to say after some were installed, and about those that didn't work.
fn tell_results(
    results: &[(&'static Recipe, Result<(), Problem>)],
) -> (Option<String>, Vec<String>) {
    let good = results.iter().filter(|(_, result)| result.is_ok());
    let good: Vec<_> = good.map(|(recipe, _)| *recipe).collect();
    let words = match good.as_slice() {
        [] => None,
        [one] => Some(t!(
            "Every program can use {name} now. Write {include_line} to use it.",
            name = one.name,
            include_line = one.include_line()
        )),
        several => Some(t!(
            "Every program can use these {several} libraries now, as soon as it includes them.",
            several = several.len()
        )),
    };
    let problems = results.iter().filter_map(|(recipe, result)| match result {
        Ok(()) | Err(Problem::Stopped) => None,
        // It says the name itself.
        Err(problem @ Problem::System(_)) => Some(problem.to_string()),
        Err(problem) => Some(t!(
            "{name} can't be used yet. {problem}",
            name = recipe.name,
            problem
        )),
    });
    (words, problems.collect())
}

/// The libraries that a project names. The code says which others it needs.
pub(super) fn libraries_of(project: &Project) -> Result<Vec<String>, String> {
    let ids: Vec<String> = project.libraries.keys().cloned().collect();
    match ids.iter().find(|id| recipe::find(id).is_none()) {
        Some(unknown) => Err(t!(
            "The project uses the library “{unknown}”, which this version of Clover Notebook doesn't know. A newer one may.",
            unknown
        )),
        None => Ok(ids),
    }
}

/// Where a project looks for headers itself.
pub(super) fn headers_of_project(options: &Options, folder: &Path) -> Vec<PathBuf> {
    let folders = options.include_folders.iter();
    folders.map(|inner| folder.join(inner)).collect()
}

/// The header that a compiler didn't find, from its message.
fn missing_header(message: &str) -> Option<&str> {
    // GCC, then Clang
    let name = message
        .strip_suffix(": No such file or directory")
        .or_else(|| message.strip_suffix(" file not found"))?;
    Some(name.trim_matches('\''))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn tells_what_was_installed() {
        let (one, other) = (&recipe::all()[0], &recipe::all()[1]);
        let results = [(one, Ok(())), (other, Err(Problem::Gone))];
        let (words, problems) = tell_results(&results);
        assert!(words.unwrap().contains(one.include_line()));
        assert!(problems[0].starts_with(&other.name), "{problems:?}");
        let (words, problems) = tell_results(&[(one, Err(Problem::Stopped))]);
        assert_eq!((words, problems), (None, Vec::new()));
    }

    #[test]
    fn finds_the_missing_header() {
        let clang = "'nlohmann/json.hpp' file not found";
        assert_eq!(missing_header(clang), Some("nlohmann/json.hpp"));
        let gcc = "raylib.h: No such file or directory";
        assert_eq!(missing_header(gcc), Some("raylib.h"));
        assert_eq!(missing_header("expected ';'"), None);
    }
}
