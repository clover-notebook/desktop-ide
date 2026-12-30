//! Adding libraries to the project, and which of them a program uses.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use clover_libraries::Problem;
use clover_libraries::recipe::{self, Recipe};
use clover_project::includes::insertion;
use clover_toolchain::build::Outcome;
use clover_toolchain::diagnostics::{self, Diagnostic, Severity};
use clover_toolchain::language::{self, Language};
use clover_words::{msg, t};
use gpui_kit::{prelude::*, *};

use super::run::{Goal, Target};
use super::{Tab, Workbench, cmake_libraries};
use crate::ask::{Answer, ask, failed, tell};
use crate::builder::System;
use crate::document::Document;
use crate::edits::Edit;
use crate::library_about::LibraryAbout;
use crate::library_page::{LibraryEvent, LibraryPage};
use crate::look::{c, look, u};
use crate::widgets::{icon, main_button, quiet_button, row, text};

pub(super) const NO_COMPILER: &str = msg(
    "Libraries are built for a compiler, and there is none on this computer yet. Run a program first: Clover Notebook then says how to get one.",
);

/// The example of a library that isn't on this computer can still be read.
fn ask_example(
    name: &str,
    extension: &'static str,
    source: &'static str,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let show = |gets_it: bool, cx: &mut Context<Workbench>| {
        let workbench = cx.weak_entity();
        move |window: &mut Window, cx: &mut App| {
            let _ = workbench.update(cx, |this, cx| {
                this.new_untitled(extension, source, window, cx);
                if gets_it {
                    this.get_missing(source, window, cx);
                }
            });
        }
    };
    let answers = vec![
        Answer::close(t("Cancel")),
        Answer::new(t("Show the example"), show(false, cx)),
        Answer::new(t("Install and show"), show(true, cx)).main(),
    ];
    ask(
        t!("{name} isn't installed", name),
        t("Its example won't run until you install it. Do you want to see the example anyway?"),
        answers,
        window,
        cx,
    );
}

impl Workbench {
    /// Brings the page to the front, with only the libraries that fit some words.
    pub(super) fn open_libraries(
        &mut self,
        words: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.library_page.clone();
        let compiler = self.compiler(cx).cloned();
        self.libraries.update(cx, |it, cx| {
            it.look_at_own(cx);
            it.look_at_more(compiler, cx);
        });
        if let Some(words) = words {
            page.update(cx, |page, cx| page.find(words, window, cx));
        }
        for (pane, tabs) in self.panes.iter().enumerate() {
            let found = tabs.tabs.iter();
            let found = found
                .enumerate()
                .find(|(_, tab)| matches!(tab, Tab::Libraries(_)));
            if let Some((tab, _)) = found {
                self.activate(pane, tab, window, cx);
                return page.update(cx, |page, cx| page.focus_search(window, cx));
            }
        }
        self.add_tab(Tab::Libraries(page.clone()), window, cx);
        page.update(cx, |page, cx| page.focus_search(window, cx));
    }

    /// The tab about one library.
    pub(super) fn open_library(
        &mut self,
        library: &'static Recipe,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (pane, tabs) in self.panes.iter().enumerate() {
            let found = tabs.tabs.iter().position(
                |tab| matches!(tab, Tab::Library(about) if about.read(cx).is_about(library)),
            );
            if let Some(tab) = found {
                return self.activate(pane, tab, window, cx);
            }
        }
        let about = cx.new(|cx| LibraryAbout::new(library, self.library_page.clone(), cx));
        self.add_tab(Tab::Library(about), window, cx);
    }

    /// Tells the page about the project while someone looks at it.
    pub(super) fn follow_libraries(&mut self, cx: &mut Context<Self>) {
        let is_shown = |pane: &super::Pane| {
            let tab = pane.tabs.get(pane.active);
            matches!(tab, Some(Tab::Libraries(_) | Tab::Library(_)))
        };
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

    /// Until a library is there, every name of it looks like a mistake.
    pub(super) fn notice_waiting(&mut self, cx: &mut Context<Self>) {
        let libraries = self.libraries.read(cx);
        let mut waiting = Vec::new();
        if libraries.is_busy() {
            for document in self.documents() {
                let document = document.read(cx);
                if libraries.waited_for(&document.source(cx)).is_some() {
                    waiting.push(document.path.clone());
                }
            }
        }
        if waiting == self.waiting {
            return;
        }
        let before = std::mem::replace(&mut self.waiting, waiting.clone());
        for path in before.iter().chain(&waiting) {
            self.mark_problems(path, cx);
        }
    }

    pub(super) fn on_library_page(
        &mut self,
        _: &Entity<LibraryPage>,
        event: &LibraryEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            LibraryEvent::Open(library) => self.open_library(library, window, cx),
            LibraryEvent::Add(library) if self.is_cmake_project(cx) => {
                let library = cmake_libraries::Library::Known(library);
                self.add_cmake_library(library, None, None, window, cx);
            }
            LibraryEvent::Remove(library) if self.is_cmake_project(cx) => {
                let (id, name) = (library.id.clone(), library.name.clone());
                self.remove_cmake_library(id, name, window, cx);
            }
            LibraryEvent::Add(library) => self.add_libraries(vec![library], None, window, cx),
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
            LibraryEvent::Example {
                source,
                is_cpp,
                lacks,
            } => {
                let extension = if *is_cpp { "cpp" } else { "c" };
                match lacks {
                    None => {
                        self.new_untitled(extension, source, window, cx);
                        self.get_missing(source, window, cx);
                    }
                    Some(name) => ask_example(name, extension, source, window, cx),
                }
            }
            LibraryEvent::Own(act) => self.on_own_library(act, window, cx),
            LibraryEvent::More(act) => self.on_more_libraries(act, window, cx),
        }
    }

    /// Which libraries of the catalog this file or notebook includes and this computer
    /// lacks. Only what clangd or the compiler didn't find counts, because a header can
    /// also come from the system or from the project.
    fn lacked_by(&self, path: &Path, cx: &App) -> Vec<&'static Recipe> {
        if let Some(target) = self.target_with(path, cx)
            && target != System::CMake
        {
            // Its file has to say where the library is, and we can only write that for CMake.
            return Vec::new();
        }
        let is_boxed = self.compiler(cx).is_some_and(|compiler| compiler.boxed);
        let mut lacked: Vec<&'static Recipe> = Vec::new();
        let mut is_undefined = false;
        for problem in self.problems(cx) {
            // A message about a cell names it inside of its notebook.
            let is_here = problem.file == path || problem.file.parent() == Some(path);
            is_undefined |= is_here && diagnostics::is_undefined(&problem.message);
            let library = missing_header(&problem.message).and_then(recipe::with_header);
            let Some(library) = library.filter(|_| is_here) else {
                continue;
            };
            let is_known = lacked.iter().any(|other| other.id == library.id);
            if !is_known && !(is_boxed && library.needs_system) {
                lacked.push(library);
            }
        }
        if is_undefined && lacked.is_empty() && self.builder.read(cx).system().is_none() {
            // Linux can have a header without the rest of its library in the program. With
            // our own library, it gets both.
            lacked = self.only_with_header(path, cx);
            lacked.retain(|library| !(is_boxed && library.needs_system));
        }
        lacked
    }

    /// Libraries of the catalog that a file includes from the system, and not from ours or
    /// from the project.
    fn only_with_header(&self, path: &Path, cx: &App) -> Vec<&'static Recipe> {
        let document = self.documents().into_iter();
        let document = document.map(|it| it.read(cx)).find(|it| it.path == path);
        let Some((document, compiler)) = document.zip(self.compiler(cx)) else {
            return Vec::new();
        };
        let mut found = self
            .libraries
            .read(cx)
            .missing_for(&document.source(cx), compiler);
        found.retain(|library| {
            let mut headers = library.headers.iter();
            !headers.any(|header| self.files.iter().any(|file| file.ends_with(header)))
        });
        found
    }

    /// What builds the program that a file belongs to, if it isn't the app itself.
    fn target_with(&self, path: &Path, cx: &App) -> Option<System> {
        let builder = self.builder.read(cx);
        let system = builder.system().filter(|system| !system.is_only_read())?;
        builder.configuration()?.target_of(path)?;
        Some(system)
    }

    /// Offers what a file lacks above its code, before someone tries to run it.
    pub(super) fn render_lacked(
        &self,
        pane: usize,
        document: &Document,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let lacked = self.lacked_by(&document.path, cx);
        let first = *lacked.first()?;
        let look = look(cx).clone();
        let names: Vec<&str> = lacked.iter().map(|it| it.name.as_str()).collect();
        let words = t!("This program needs {name}", name = names.join(", "));
        let path = document.path.clone();
        let show = quiet_button(("show-lacked", pane), "", t("Show it"), cx)
            .h(u(26.))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_library(first, window, cx);
            }));
        let install = main_button(("install-lacked", pane), "download", t("Install"), cx)
            .h(u(26.))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.install_lacked(&path, lacked.clone(), window, cx);
            }));
        let bar = row()
            .flex_none()
            .px(u(16.))
            .py(u(6.))
            .gap(u(10.))
            .bg(c(look.accent).opacity(0.1))
            .child(icon("boxes", 14., look.accent))
            .child(text(words, 12.5, look.fg).flex_1().min_w_0().truncate())
            .children((names.len() == 1).then_some(show))
            .child(install);
        Some(bar)
    }

    fn install_lacked(
        &mut self,
        path: &Path,
        lacked: Vec<&'static Recipe>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.target_with(path, cx) == Some(System::CMake) {
            // Each one changes the CMake files, so they go one after the other. The line
            // stays for the others.
            let needs_it = self.cmake_target_of(path, cx);
            if let Some(library) = lacked.first() {
                let library = cmake_libraries::Library::Known(library);
                self.add_cmake_library(library, needs_it, None, window, cx);
            }
            return;
        }
        let folder = self.folder.as_ref();
        if folder.is_some_and(|folder| path.starts_with(folder)) {
            self.add_libraries(lacked, None, window, cx);
        } else {
            // A file from elsewhere has nothing to do with the project.
            self.install_libraries(lacked, window, cx);
        }
    }

    /// CMake keeps the libraries of a project for itself, and another compiler needs its
    /// own. An example is built by the app, so it gets what it lacks right away.
    fn get_missing(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(compiler) = self.compiler(cx).cloned() else {
            return;
        };
        let missing = self.libraries.read(cx).missing_for(source, &compiler);
        if missing.is_empty() {
            return;
        }
        let work = self.libraries.update(cx, |libraries, cx| {
            libraries.install(missing, &compiler, cx)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (_, problems) = tell_results(&work.await);
            let _ = this.update_in(cx, |_, window, cx| {
                for problem in problems {
                    failed(problem, window, cx);
                }
            });
        })
        .detach();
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
            let _ = this.update_in(cx, |_, window, cx| {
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

    /// Gets libraries and notes them in the open project, if there is one. Then it runs
    /// the program that lacked it.
    fn add_libraries(
        &mut self,
        added: Vec<&'static Recipe>,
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
            let ids = added.iter().map(|library| library.id.clone()).collect();
            libraries.prepare(ids, None, &compiler, stop, cx)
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
                for library in added.iter().filter(|_| is_same) {
                    if !this.change_libraries(library, true, window, cx) {
                        return;
                    }
                }
                this.set_up_code(cx);
                match then {
                    // Other tests often lack the same library.
                    Some((_, Goal::Test)) => this.run_failed_tests(window, cx),
                    Some((target, goal)) => this.run_target(target, goal, window, cx),
                    None if is_same => {
                        let document = this.last_document.as_ref().and_then(WeakEntity::upgrade);
                        let source = document.map(|document| document.read(cx).source(cx));
                        let included = recipe::included(&source.unwrap_or_default());
                        let is_new = |it: &&Recipe| included.iter().all(|one| one.id != it.id);
                        for library in added.into_iter().filter(is_new) {
                            let (name, line) = (&library.name, library.include_line());
                            this.include_library(name, line, library.is_cpp(), window, cx);
                        }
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
        let tool = self.builder.read(cx).system().filter(|system| {
            // The app builds everything else itself.
            target.built_as.is_some() && !system.is_only_read()
        });
        if tool == Some(System::CMake)
            && self.offer_own_library(&missing, &target, goal, window, cx)
        {
            return;
        }
        let known = |(file, header): &(&PathBuf, &str)| {
            Some(((*file).clone(), recipe::with_header(header)?))
        };
        let Some((file, library)) = missing.iter().find_map(known) else {
            return;
        };
        let is_in_project = self
            .folder
            .as_ref()
            .is_some_and(|folder| target.main.starts_with(folder));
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
                t!("This program needs {name}", name = library.name),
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
        // One question for all that this file lacks.
        let mut wanted = vec![library];
        if !is_cmake && let Some(compiler) = self.compiler(cx) {
            let source = std::fs::read_to_string(&file).unwrap_or_default();
            let mut others = self.libraries.read(cx).missing_for(&source, compiler);
            others.retain(|other| other.id != library.id);
            wanted.extend(others);
        }
        let this = cx.entity();
        let mut answers = vec![Answer::close(t("Cancel"))];
        if wanted.len() == 1 {
            let page = this.clone();
            answers.push(Answer::new(t("Show it"), move |window, cx| {
                page.update(cx, |this, cx| {
                    this.open_libraries(Some(&library.name), window, cx);
                });
            }));
        }
        let names: Vec<&str> = wanted.iter().map(|it| it.name.as_str()).collect();
        let needs = t!("This program needs {name}", name = names.join(", "));
        let detail = about(&wanted, is_cmake, is_in_project);
        let get = Answer::new(act, move |window, cx| {
            let then = Some((target.clone(), goal));
            this.update(cx, |this, cx| {
                if is_cmake {
                    let needs_it = this.cmake_target_of(&file, cx);
                    let library = cmake_libraries::Library::Known(library);
                    this.add_cmake_library(library, needs_it, then, window, cx);
                } else {
                    this.add_libraries(wanted.clone(), then, window, cx);
                }
            });
        });
        answers.push(get.main());
        ask(needs, detail, answers, window, cx);
    }
}

/// What someone should know before they get libraries.
fn about(wanted: &[&Recipe], is_cmake: bool, is_in_project: bool) -> String {
    let detail = match (wanted, is_in_project) {
        _ if is_cmake => t(
            "One button adds it to the CMake files of the project. CMake then downloads it and builds it with your program.",
        ),
        ([_], true) => {
            t("One button downloads it, builds it for this computer and adds it to the project.")
        }
        ([_], false) => t("One button downloads it and builds it for this computer."),
        (_, true) => t(
            "One button downloads them, builds them for this computer and adds them to the project.",
        ),
        (_, false) => t("One button downloads them and builds them for this computer."),
    };
    let detail = match wanted {
        [library] => t!(
            "{summary} {detail} Its license is {license}.",
            summary = library.summary,
            detail,
            license = library.license
        ),
        several => {
            let several = several.iter();
            let licenses = several.map(|it| format!("{} ({})", it.name, it.license));
            let list = licenses.collect::<Vec<_>>().join(", ");
            t!("{detail} Their licenses: {list}.", detail, list)
        }
    };
    let terms = wanted.iter().filter_map(|library| library.terms.as_deref());
    terms.fold(detail, |detail, terms| format!("{detail} {terms}"))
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
