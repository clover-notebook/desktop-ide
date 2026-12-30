//! Commands that need to know what the code means, and the list of mistakes that comes
//! from both clangd and the last build.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use clover_cells::file::{Notebook, is_notebook};
use clover_formats::{json, layout};
use clover_language::format::{Style, same_letter};
use clover_language::lsp_types::{
    self, Hover, HoverContents, HoverParams, Location, ReferenceContext, ReferenceParams,
    RenameParams, TextEdit, WorkspaceEdit, request,
};
use clover_language::{clangd, convert};
use clover_toolchain::diagnostics::{Diagnostic as Problem, Severity};
use clover_toolchain::language;
use clover_words::{plural, t};
use clover_workspace::search::{FileMatches, Query, find_in_files};
use clover_workspace::text;
use gpui_kit::component::input::RopeExt;
use gpui_kit::{prelude::*, *};

use super::{Panel, Workbench};
use crate::ask::{Answer, ask, ask_words, failed, tell};
use crate::code::build_files::Question;
use crate::code::{Asked, Code, CodeEvent, Origin, Setup, Status, ask_origin, definitions};
use crate::document::{Document, language_name, replace_text, tabs};
use crate::look::{c, look, u};
use crate::notebook::{cell_of, file_of};
use crate::peek_form;
use crate::preferences::settings;
use crate::sides::Sides;
use crate::tree_page::style_of;
use crate::widgets::{column, icon, row, text as words};

/// The layout of even a large file takes less.
const LONGEST_FORMAT: Duration = Duration::from_secs(5);

/// Where a name is used.
pub struct Uses {
    pub name: String,
    /// clangd only looks for namespaces in the file where it was asked.
    pub only_open: bool,
    pub about: About,
    pub places: Vec<Use>,
}

pub struct Use {
    pub file: PathBuf,
    /// Counted from 1. The column counts bytes.
    pub line: u32,
    pub column: u32,
    pub text: String,
    /// What there is to say about it.
    pub note: Option<String>,
}

/// What the places have to do with the name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum About {
    Uses,
    /// They take over from it.
    Implementations,
    /// There is no name: these are all functions that nothing uses.
    Unused,
}

impl Workbench {
    /// Tells clangd what belongs to the open folder and how it is built.
    pub(super) fn set_up_code(&mut self, cx: &mut Context<Self>) {
        // clangd knows how to ask a compiler of the computer for its headers, but not
        // the safe box, whose are nearly the same.
        let own = self.compiler(cx).filter(|compiler| !compiler.boxed);
        let others = self.runner.compilers.iter().flatten();
        let Some(compiler) = own.or(others.into_iter().find(|one| !one.boxed)).cloned() else {
            return;
        };
        self.follow_folder(cx);
        let user = &settings(cx).build.options;
        let folder = self.folder.clone();
        // A stranger's project can't choose options before someone trusts it.
        let trusted = folder
            .as_ref()
            .filter(|folder| self.session.is_trusted(folder));
        let is_trusted = trusted.is_some();
        let project = trusted.map(|folder| clover_project::load(folder));
        let project = project.and_then(Result::ok).unwrap_or_default();
        let mut options = match &folder {
            Some(folder) => project.options(folder, user),
            None => user.clone(),
        };
        // All of this computer, because files outside of the project can use every one.
        options.ready = self.libraries.read(cx).ready(&compiler);
        self.follow_builder(&compiler, cx);
        let setup = Setup {
            compiler,
            options,
            folder,
            trusted: is_trusted,
            advice: settings(cx).editor.advice,
            commands: self.known_commands(cx),
        };
        let is_listed = self.folder.is_none() || self.files_read > 0;
        let files = is_listed.then(|| self.files.clone());
        self.code
            .update(cx, |code, cx| code.set_up(setup, files, cx));
        self.assembly_changed(cx);
    }

    pub(super) fn on_code(
        &mut self,
        _: &Entity<Code>,
        event: &CodeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            CodeEvent::Mistakes(path) => {
                self.mark_problems(path, cx);
                self.outline_changed(path, cx);
                cx.notify();
            }
            CodeEvent::Show(path, range) => {
                let (path, start) = (path.clone(), range.start);
                // The editor that was clicked is still busy with the click.
                cx.defer_in(window, move |this, window, cx| {
                    this.show_place(&path, start, window, cx);
                });
            }
            CodeEvent::Checked(files) => self.project_checked(*files, window, cx),
            CodeEvent::TurnOff(rule, code) => {
                let (rule, code) = (rule.clone(), code.clone());
                cx.defer_in(window, move |this, window, cx| {
                    this.turn_off_rule(&rule, &code, window, cx);
                });
            }
            CodeEvent::Do(command) => {
                let command = *command;
                cx.defer_in(window, move |this, window, cx| {
                    this.run_command(command, window, cx)
                });
            }
            CodeEvent::Change(edit, texts) => {
                let (edit, texts) = ((**edit).clone(), *texts);
                cx.defer_in(window, move |this, window, cx| {
                    this.apply_edit(edit, texts, window, cx);
                });
            }
        }
    }

    /// What is wrong, each thing once. clangd knows what was typed since the build,
    /// and the build knows the files that aren't open and what the linker said.
    pub(super) fn problems(&self, cx: &App) -> Vec<Problem> {
        let mut all = self.runner.problems.clone();
        // What CMake said when it read the project. A build repeats some of it.
        for problem in &self.builder.read(cx).problems {
            if !all.contains(problem) {
                all.push(problem.clone());
            }
        }
        for problem in self.code.read(cx).all_problems(cx) {
            let same = |other: &Problem| {
                other.file == problem.file
                    && other.line == problem.line
                    && other.severity == problem.severity
            };
            // A message about a cell names it inside of its notebook.
            let waits = |path: &PathBuf| {
                *path == problem.file || problem.file.parent() == Some(path.as_path())
            };
            if !self.runner.problems.iter().any(same) && !self.waiting.iter().any(waits) {
                all.push(problem.clone());
            }
        }
        for problem in self.deeper.problems() {
            if !all.contains(problem) {
                all.push(problem.clone());
            }
        }
        all.sort_by(|a, b| {
            let key = |problem: &Problem| (problem.line > 0, problem.severity);
            let place = |problem: &Problem| (problem.line, problem.column);
            key(a)
                .cmp(&key(b))
                .then_with(|| a.file.cmp(&b.file))
                .then_with(|| place(a).cmp(&place(b)))
        });
        all
    }

    /// Marks the problems of one file in its editor.
    pub(super) fn mark_problems(&self, path: &Path, cx: &mut Context<Self>) {
        let Some(document) = self.document_at(path, cx) else {
            return;
        };
        let ours = self.problems(cx).into_iter();
        let ours: Vec<_> = ours
            .filter(|problem| {
                // A message about a cell names it inside of its notebook.
                let is_here = problem.file == path || problem.file.parent() == Some(path);
                is_here && problem.line > 0
            })
            .collect();
        document.update(cx, |document, cx| document.set_problems(ours, cx));
    }

    pub(super) fn document_at(&self, path: &Path, cx: &App) -> Option<Entity<Document>> {
        self.documents()
            .into_iter()
            .find(|document| document.read(cx).path == path)
    }

    /// Opens a file, or a notebook at one of its cells.
    pub(super) fn open_place(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Document>> {
        let Some((notebook, cell)) = cell_of(path) else {
            return self.open_file(path, window, cx);
        };
        let document = self.open_file(notebook, window, cx)?;
        document.update(cx, |document, cx| {
            document.go_to_cell(cell, 1, 1, window, cx);
        });
        Some(document)
    }

    /// Goes to a place, counted from 1 with bytes, as compilers do.
    pub(super) fn go_to_place(
        &mut self,
        path: &Path,
        line: u32,
        column: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remember_place(cx);
        if let Some(document) = self.open_place(path, window, cx) {
            document.update(cx, |document, cx| {
                document.go_to(line, column, window, cx);
            });
        }
    }

    pub(super) fn show_place(
        &mut self,
        path: &Path,
        place: lsp_types::Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remember_place(cx);
        let Some(document) = self.open_place(path, window, cx) else {
            return;
        };
        let editor = document.read(cx).editor_in_use(cx);
        if let Some(editor) = editor {
            editor.update(cx, |editor, cx| {
                editor.set_cursor_position(place, window, cx)
            });
        }
    }

    /// The text of everything that is open, with each cell of a notebook apart.
    pub(super) fn open_texts(&self, cx: &App) -> HashMap<PathBuf, String> {
        let mut texts = HashMap::new();
        for document in self.documents() {
            let document = document.read(cx);
            let Some(view) = document.notebook() else {
                texts.insert(document.path.clone(), document.source(cx));
                continue;
            };
            let view = view.read(cx);
            for (name, text) in view.texts(cx) {
                texts.insert(document.path.join(name), text);
            }
        }
        texts
    }

    /// The question about the name at the cursor, or a message why there is none.
    pub(super) fn at_cursor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Asked, String)> {
        let document = self.active_document()?;
        let (path, editor) = {
            let document = document.read(cx);
            (document.path.clone(), document.editor_in_use(cx))
        };
        let Some(editor) = editor else {
            tell(t("Put the cursor on a name first."), window, cx);
            return None;
        };
        let (offset, name) = {
            let editor = editor.read(cx);
            let offset = editor.cursor();
            let text = editor.text();
            let word = |offset| text.word_at(offset);
            // Right after a name counts as on it.
            let is_name =
                |name: &str| name.starts_with(|char: char| char.is_alphabetic() || char == '_');
            let mut found = (offset, word(offset));
            if !is_name(&found.1) && offset > 0 {
                let before = text.slice(..offset).to_string().chars().next_back();
                let before = offset - before.map_or(1, char::len_utf8);
                found = (before, word(before));
            }
            if !is_name(&found.1) {
                tell(t("Put the cursor on a name first."), window, cx);
                return None;
            }
            found
        };
        let asked = self.code.update(cx, |code, cx| code.at(&path, offset, cx));
        match asked {
            Some(asked) => Some((asked, name)),
            None => {
                let status = self.code.read(cx).status.clone();
                tell(explain(&status), window, cx);
                None
            }
        }
    }

    /// What the name at the cursor is, in the status bar.
    pub(super) fn explain_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((asked, name)) = self.at_cursor(window, cx) else {
            return;
        };
        let answer = asked.server.request::<request::HoverRequest>(HoverParams {
            text_document_position_params: asked.place(),
            work_done_progress_params: Default::default(),
        });
        cx.spawn(async move |this, cx| {
            let explained = answer.get().await.ok().flatten();
            let words = explained.and_then(|hover| match hover.contents {
                HoverContents::Markup(text) => code_in(&text.value),
                _ => None,
            });
            let words = words.unwrap_or_else(|| t!("Nothing is known about {name}", name));
            let _ = this.update(cx, |this, cx| this.vim_say(words, cx));
        })
        .detach();
    }

    pub(super) fn go_to_definition(
        &mut self,
        origin: Origin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(question) = self.about_build(cx) {
            let answer = cx
                .background_executor()
                .spawn(async move { question.definition() });
            cx.spawn_in(window, async move |this, cx| {
                let place = answer.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let place = place.and_then(|place| {
                        Some((clangd::path(&place.target_uri)?, place.target_range.start))
                    });
                    match place {
                        Some((path, start)) if origin == Origin::Here => {
                            this.peek(&path, start, window, cx);
                        }
                        Some((path, start)) => this.show_place(&path, start, window, cx),
                        None => tell(t("This comes from nowhere in this project."), window, cx),
                    }
                });
            })
            .detach();
            return;
        }
        let Some((asked, name)) = self.at_cursor(window, cx) else {
            return;
        };
        let answer = ask_origin(&asked, origin);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.get().await;
            let answer = answer.map(|answer| definitions(answer, &asked.sheets));
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(places) if origin == Origin::Implementations && places.len() > 1 => {
                    let places = places.into_iter().map(|place| Location {
                        uri: place.target_uri,
                        range: place.target_selection_range,
                    });
                    this.uses = Some(Uses {
                        name,
                        only_open: false,
                        about: About::Implementations,
                        places: read_uses(places.collect(), this.open_texts(cx)),
                    });
                    this.show_panel(Panel::Uses, cx);
                }
                Ok(places) => match places.first().and_then(|place| {
                    Some((
                        clangd::path(&place.target_uri)?,
                        place.target_selection_range,
                    ))
                }) {
                    Some((path, range)) if origin == Origin::Here => {
                        this.peek(&path, range.start, window, cx);
                    }
                    Some((path, range)) => this.show_place(&path, range.start, window, cx),
                    None if origin == Origin::Type => {
                        tell(t!("“{name}” has no type of its own.", name), window, cx);
                    }
                    None => tell(
                        t!("“{name}” is defined nowhere in this project.", name),
                        window,
                        cx,
                    ),
                },
                Err(error) => failed(
                    t!("“{name}” can't be looked up: {error}", name, error),
                    window,
                    cx,
                ),
            });
        })
        .detach();
    }

    /// Shows what is at a place in a small window, so that nobody has to leave.
    fn peek(
        &self,
        path: &Path,
        place: lsp_types::Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.open_texts(cx).remove(path);
        let read = || std::fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into());
        let source: String = match open.map_or_else(read, Ok) {
            Ok(source) => source,
            Err(error) => {
                let name = self.short_path(path);
                return failed(
                    t!("{name} can't be opened: {error}", name, error),
                    window,
                    cx,
                );
            }
        };
        let (this, file) = (cx.entity(), path.to_owned());
        peek_form::open(
            &source,
            path,
            &self.short_path(path),
            place.line as usize,
            move |window, cx| {
                this.update(cx, |this, cx| this.show_place(&file, place, window, cx));
            },
            window,
            cx,
        );
    }

    /// The cursor in a CMake file, which clangd doesn't know.
    fn about_build(&self, cx: &App) -> Option<Question> {
        let document = self.active_document()?.read(cx);
        let editor = document.editor()?.read(cx);
        (document.language == "cmake").then(|| {
            let code = self.code.read(cx);
            Question::new(code, document.path.clone(), editor.text(), editor.cursor())
        })
    }

    pub(super) fn find_uses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((asked, name)) = self.at_cursor(window, cx) else {
            return;
        };
        let explained = asked.server.request::<request::HoverRequest>(HoverParams {
            text_document_position_params: asked.place(),
            work_done_progress_params: Default::default(),
        });
        let answer = asked
            .server
            .request::<request::References>(ReferenceParams {
                text_document_position: asked.place(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
                context: ReferenceContext {
                    include_declaration: true,
                },
            });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.get().await;
            let explained = explained.get().await.ok().flatten();
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(places) => {
                    let places = places.unwrap_or_default().into_iter();
                    let places = places.filter_map(|place| asked.sheets.location(place));
                    this.uses = Some(Uses {
                        name,
                        only_open: explained.is_some_and(is_namespace),
                        about: About::Uses,
                        places: read_uses(places.collect(), this.open_texts(cx)),
                    });
                    this.show_panel(Panel::Uses, cx);
                }
                Err(error) => failed(
                    t!("“{name}” can't be looked up: {error}", name, error),
                    window,
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(super) fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((asked, name)) = self.at_cursor(window, cx) else {
            return;
        };
        let this = cx.entity();
        let old = name.clone();
        ask_words(
            t!("Rename “{name}”", name),
            t(
                "Everywhere in this project, also in files that aren't open. Other things with the same name stay.",
            ),
            name,
            t("Rename"),
            move |new, window, cx| {
                let new = new.trim().to_owned();
                if new.is_empty() || new == old {
                    return;
                }
                this.update(cx, |this, cx| {
                    this.rename_to(asked.clone(), old.clone(), new, window, cx);
                });
            },
            window,
            cx,
        );
    }

    /// The question about the name at a place, and the name.
    pub(super) fn ask_at(
        &mut self,
        path: &Path,
        offset: usize,
        cx: &mut Context<Self>,
    ) -> Option<(Asked, String)> {
        let text = self.open_texts(cx).remove(path)?;
        let is_letter = |char: &char| char.is_alphanumeric() || *char == '_';
        let name: String = text.get(offset..)?.chars().take_while(is_letter).collect();
        let mut file = path;
        if let Some((notebook, cell)) = cell_of(path) {
            let document = self.document_at(notebook, cx)?;
            let view = document.read(cx).notebook().cloned()?;
            view.update(cx, |view, cx| view.choose_cell(cell, cx));
            file = notebook;
        }
        let asked = self.code.update(cx, |code, cx| code.at(file, offset, cx))?;
        Some((asked, name))
    }

    /// Gives a name another one wherever it means the same.
    pub(super) fn rename_to(
        &mut self,
        asked: Asked,
        old: String,
        new: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let texts = self.code.update(cx, |code, cx| code.texts(cx));
        let answer = asked.server.request::<request::Rename>(RenameParams {
            text_document_position: asked.place(),
            new_name: new.clone(),
            work_done_progress_params: Default::default(),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.get().await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Some(edit)) => match asked.sheets.edit(edit, None) {
                    Some(edit) => this.check_rename(asked, (old, new), edit, texts, window, cx),
                    None => failed(
                        t!(
                            "“{old}” is also used outside of the cells, so it wasn't renamed.",
                            old
                        ),
                        window,
                        cx,
                    ),
                },
                Ok(None) => tell(t!("“{old}” can't be renamed.", old), window, cx),
                Err(error) => {
                    let why = why_not_renamed(&error.to_string());
                    failed(t!("“{old}” wasn't renamed. {why}", old, why), window, cx)
                }
            });
        })
        .detach();
    }

    /// clangd doesn't see what comes after an unfinished line, so it can miss uses. This
    /// looks for the word itself and asks first where that may have happened.
    fn check_rename(
        &mut self,
        asked: Asked,
        (old, new): (String, String),
        edit: WorkspaceEdit,
        texts: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let question = Doubt {
            title: t!("Rename “{old}” without all of its uses?", old),
            anyway: t("Rename anyway"),
            name: old.clone(),
            again: Some((t("Open them and rename"), {
                let names = (old.clone(), new.clone());
                Rc::new(move |this, window, cx| {
                    let asked = this.code.read(cx).once_more(&asked);
                    let (old, new) = names.clone();
                    this.rename_to(asked, old, new, window, cx);
                })
            })),
        };
        let seen = edit.clone();
        let done = move |this: &mut Self, left, window: &mut Window, cx: &mut Context<Self>| {
            this.finish_rename((&old, &new), edit.clone(), texts, left, window, cx);
        };
        self.look_for_more(question, seen, done, window, cx);
    }

    /// Goes on with `done` and the number of files that still have the word, once it is
    /// clear that `seen` has all uses or someone doesn't mind.
    pub(super) fn look_for_more(
        &mut self,
        doubt: Doubt,
        seen: WorkspaceEdit,
        done: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = Query {
            text: doubt.name.clone(),
            match_case: true,
            whole_word: true,
            pattern: false,
        };
        let (Ok(expression), Some(changes)) = (query.compile(), convert::changes(seen)) else {
            done(self, 0, window, cx);
            return;
        };
        let open = self.open_texts(cx);
        // Only what a header declares can be used in other notebooks.
        let in_header = changes.iter().any(|(path, _)| language::is_header(path));
        let notebooks = self
            .files
            .iter()
            .filter(|path| in_header && is_notebook(path));
        let notebooks = notebooks.filter(|path| self.document_at(path, cx).is_none());
        let notebooks: Vec<PathBuf> = notebooks.cloned().collect();
        let mut files: BTreeSet<PathBuf> = self.files.iter().chain(open.keys()).cloned().collect();
        files.retain(|path| matches!(language_name(path, ""), "c" | "cpp"));
        let search = cx.background_executor().spawn(async move {
            let files: Vec<_> = files.into_iter().collect();
            let stop = AtomicBool::new(false);
            let found = find_in_files(&expression, &files, &open, usize::MAX, &stop);
            let closed = notebooks
                .into_iter()
                .filter(|path| may_use(path, |code| expression.is_match(code)));
            let closed: Vec<_> = closed.collect();
            (files_with_more(found, &changes, &open), closed)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (left, closed) = search.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let code = this.code.read(cx);
                let is_broken = |path: &&PathBuf| {
                    let problems = code.problems(path, cx).unwrap_or_default();
                    let mut problems = problems.iter().chain(&this.runner.problems);
                    problems.any(|problem| {
                        problem.severity == Severity::Error && problem.file == **path
                    })
                };
                let broken: Vec<_> = left.iter().filter(is_broken).collect();
                let left = left.len();
                let is_sound = broken.is_empty();
                if broken.is_empty() && closed.is_empty() {
                    done(this, left, window, cx);
                    return;
                }
                let names = |paths: Vec<&PathBuf>| {
                    let names = paths.into_iter().map(|path| this.short_path(path));
                    names.collect::<Vec<_>>().join(", ")
                };
                let mut detail = Vec::new();
                if !broken.is_empty() {
                    detail.push(t!("There are mistakes in {names}, so uses of “{name}” there may be missed. It is safer to correct them first.", names = names(broken), name = doubt.name));
                }
                if !closed.is_empty() {
                    detail.push(t!("Notebooks only change while they are open. These have the word too: {names}. Open them first if they mean the same.", names = names(closed.iter().collect())));
                }
                let detail = detail.join("\n\n");
                let (this, other) = (cx.entity(), cx.entity());
                let anyway = Answer::new(doubt.anyway, move |window, cx| {
                    this.update(cx, |this, cx| done(this, left, window, cx));
                });
                let mut answers = vec![anyway, Answer::close(t("Cancel"))];
                match doubt.again {
                    Some((words, again)) if is_sound => {
                        let first = Answer::new(words, move |window, cx| {
                            other.update(cx, |this, cx| {
                                this.open_and_try_again(closed.clone(), again.clone(), window, cx);
                            });
                        });
                        answers.push(first.main());
                    }
                    _ => {
                        let cancel = answers.remove(1);
                        answers.push(cancel.main());
                    }
                }
                ask(doubt.title, detail, answers, window, cx);
            });
        })
        .detach();
    }

    /// Opens notebooks behind the tab in front, waits until clangd knows them, and goes on.
    fn open_and_try_again(
        &mut self,
        notebooks: Vec<PathBuf>,
        again: Again,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let front = (self.pane, self.panes[self.pane].active);
        for path in &notebooks {
            if self.open_file(path, window, cx).is_none() {
                // It said why.
                return;
            }
        }
        self.activate(front.0, front.1, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            // One that clangd never gets ready is asked about again.
            for _ in 0..200 {
                let is_ready = this.read_with(cx, |this, cx| {
                    let code = this.code.read(cx);
                    notebooks.iter().all(|path| code.has_read(path))
                });
                if is_ready.unwrap_or(true) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            let _ = this.update_in(cx, |this, window, cx| again(this, window, cx));
        })
        .detach();
    }

    /// `left` files still have the word, for other things or in comments.
    fn finish_rename(
        &mut self,
        (old, new): (&str, &str),
        edit: WorkspaceEdit,
        texts: u64,
        left: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(count) = self.apply_edit(edit, texts, window, cx) else {
            return;
        };
        self.forget_uses();
        let mut words = t!(
            "“{old}” is “{new}” now, in {files}.",
            old,
            new,
            files = files(count)
        );
        // A name inside one function says nothing about the same word elsewhere.
        if count > 1 {
            words += &still_there(left);
        }
        tell(words, window, cx);
    }

    /// The list shows lines as they were, which are different now.
    pub(super) fn forget_uses(&mut self) {
        self.uses = None;
        if self.panel == Some(Panel::Uses) {
            self.panel = None;
        }
    }

    /// Changes files as clangd says. The answer is how many, or `None` if not all
    /// could be changed.
    pub(super) fn apply_edit(
        &mut self,
        edit: WorkspaceEdit,
        texts: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if self.code.update(cx, |code, cx| code.texts(cx)) != texts {
            failed(
                t("The code changed meanwhile, so nothing was done. Try it once more."),
                window,
                cx,
            );
            return None;
        }
        let Some(changes) = convert::changes(edit) else {
            failed(
                t("This change needs more than new text, so nothing was changed."),
                window,
                cx,
            );
            return None;
        };
        let changes: BTreeMap<PathBuf, Vec<TextEdit>> = changes.into_iter().collect();
        let paths: Vec<PathBuf> = changes.keys().cloned().collect();
        let new =
            |path: &Path, text: &str| changes.get(path).map(|edits| convert::apply(text, edits));
        let failures = self.change_files(&paths, new, window, cx);
        if failures.is_empty() {
            // The cells of a notebook are one file.
            let files = paths.iter().map(|path| file_of(path));
            return Some(files.collect::<BTreeSet<_>>().len());
        }
        failed(
            t!(
                "These files didn't change. {names}",
                names = failures.join(", ")
            ),
            window,
            cx,
        );
        None
    }

    /// Whether it can be formatted as a whole.
    pub(super) fn can_format(&self, document: &Entity<Document>, cx: &App) -> bool {
        matches!(document.read(cx).language, "c" | "cpp")
    }

    /// The command: the selected lines, or else the whole file.
    pub(super) fn format_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let has_code = match document.read(cx).notebook() {
            Some(view) => view.read(cx).code_cell().is_some(),
            None if document.read(cx).language == "json" => {
                return self.format_json(&document, window, cx);
            }
            None => self.can_format(&document, cx),
        };
        if !has_code {
            return tell(t("Only C, C++ and JSON can be formatted."), window, cx);
        }
        let editor = document.read(cx).editor_in_use(cx);
        let selected = editor.map(|editor| editor.read(cx).selected_range());
        let selected = selected.filter(|part| !part.is_empty());
        let formatted = self.format(&document, selected, window, cx);
        cx.spawn_in(window, async move |_, cx| {
            let words = match formatted.await {
                Ok(true) => return,
                Ok(false) => t("The layout is already right.").to_owned(),
                Err(why) => t!("The code wasn't formatted. {why}", why),
            };
            let _ = cx.update(|window, cx| tell(words, window, cx));
        })
        .detach();
    }

    fn format_json(
        &mut self,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = document.read(cx).path.clone();
        let source = document.read(cx).source(cx);
        let tabs = tabs(&source, &path, cx);
        let step = match tabs.hard_tabs {
            true => "\t".to_owned(),
            false => " ".repeat(tabs.tab_size),
        };
        let why = match layout::tidy(&source, style_of(&path), &step) {
            Ok(new) if new == source => {
                return tell(t("The layout is already right."), window, cx);
            }
            Ok(new) => {
                return document.update(cx, |document, cx| document.set_layout(new, window, cx));
            }
            Err(json::Problem::TooLarge(why)) => why,
            Err(json::Problem::Wrong { message, at }) => {
                let line = source[..at].matches('\n').count() + 1;
                let start = source[..at].rfind('\n').map_or(0, |end| end + 1);
                let column = at - start + 1;
                self.go_to_place(&path, line as u32, column as u32, window, cx);
                message
            }
        };
        tell(t!("The file wasn't formatted. {why}", why), window, cx);
    }

    /// Whether something changed, or why it can't be done. In a notebook, it is about the
    /// chosen cell.
    pub(super) fn format(
        &mut self,
        document: &Entity<Document>,
        part: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Result<bool, String>> {
        let path = document.read(cx).path.clone();
        let is_cell = document.read(cx).notebook().is_some();
        let Some(editor) = document.read(cx).editor_in_use(cx) else {
            return Task::ready(Err(t("The cell is folded.").into()));
        };
        let text = editor.read(cx).text().clone();
        let source = text.to_string();
        let tabs = tabs(&source, &path, cx);
        let style = Style {
            width: tabs.tab_size,
            tabs: tabs.hard_tabs,
        };
        let asked = self.code.update(cx, |code, cx| {
            code.format(&path, is_cell.then_some(&text), part, style, cx)
        });
        let answer = match asked {
            Ok(Some(answer)) => answer,
            Ok(None) => return Task::ready(Err(explain(&self.code.read(cx).status).into())),
            Err(error) => return Task::ready(Err(error.to_string())),
        };
        let document = document.downgrade();
        let editor = editor.downgrade();
        // Someone who saves shouldn't wait for a clangd that hangs.
        let (send, first) = async_channel::bounded(1);
        let late = send.clone();
        let timer = cx.background_executor().timer(LONGEST_FORMAT);
        cx.background_executor()
            .spawn(async move {
                timer.await;
                let _ = late.try_send(None);
            })
            .detach();
        let waiting = cx.background_executor().spawn(async move {
            let _ = send.try_send(Some(answer.get().await));
        });
        cx.spawn_in(window, async move |_, cx| {
            let answer = first.recv().await.ok().flatten();
            drop(waiting);
            let edits = match answer {
                Some(Ok(edits)) => edits.unwrap_or_default(),
                Some(Err(error)) => return Err(error.to_string()),
                None => return Err(t("It took too long.").into()),
            };
            let new = convert::apply(&source, &edits);
            if new == source {
                return Ok(false);
            }
            let done = document.update_in(cx, |document, window, cx| {
                let Some(editor) = editor.upgrade() else {
                    return false;
                };
                let same = *editor.read(cx).text() == *source.as_str();
                if same && is_cell {
                    replace_text(&editor, new, same_letter, window, cx);
                } else if same {
                    document.set_layout(new, window, cx);
                }
                same
            });
            match done {
                Ok(true) => Ok(true),
                Ok(false) => Err(t("It changed in the meantime.").into()),
                Err(_) => Err(t("It was closed.").into()),
            }
        })
    }

    pub(super) fn render_uses(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let Some(uses) = &self.uses else {
            return row().into_any_element();
        };
        let hover = c(look.hover);
        let count = uses.places.len();
        let title = match count {
            0 if uses.about == About::Unused => t("Every function here is used").to_owned(),
            _ if uses.about == About::Unused => plural(
                count,
                "{count} function that nothing uses",
                "{count} functions that nothing uses",
                &[],
            ),
            _ if uses.about == About::Implementations => {
                t!("What takes the place of “{name}”", name = uses.name)
            }
            0 => t!("“{name}” is used nowhere", name = uses.name),
            1 => t!("“{name}” is used once", name = uses.name),
            _ => plural(
                count,
                "“{name}” is used {count} time",
                "“{name}” is used {count} times",
                &[("name", &uses.name)],
            ),
        };
        let mut list = column()
            .id("uses")
            .size_full()
            .overflow_y_scroll()
            .py(u(6.))
            .child(words(title, 12., look.muted).px(u(16.)).py(u(4.)));
        if uses.about == About::Unused && count > 0 {
            let hint = t(
                "No code in this project says their names. Programs elsewhere could still use them, if this is a library.",
            );
            list = list.child(words(hint, 12., look.muted).px(u(16.)).pb(u(4.)));
        }
        if uses.only_open {
            let hint = t(
                "Only in this file or notebook. Namespaces can't be looked up in the others: search for the name instead.",
            );
            list = list.child(words(hint, 12., look.muted).px(u(16.)).pb(u(4.)));
        }
        let mut last: Option<&Path> = None;
        for (index, place) in uses.places.iter().enumerate() {
            if last != Some(&place.file) {
                last = Some(&place.file);
                let name = match cell_of(&place.file) {
                    Some((notebook, cell)) => {
                        t!(
                            "{place}, cell {cell}",
                            place = self.short_path(notebook),
                            cell = cell + 1
                        )
                    }
                    None => self.short_path(&place.file),
                };
                list = list.child(
                    row()
                        .px(u(16.))
                        .pt(u(6.))
                        .pb(u(2.))
                        .gap(u(8.))
                        .child(icon("file", 13., look.muted))
                        .child(words(name, 12.5, look.fg)),
                );
            }
            let (file, line, column) = (place.file.clone(), place.line, place.column);
            list = list.child(
                row()
                    .id(("use", index))
                    .w_full()
                    .px(u(16.))
                    .py(u(2.))
                    .gap(u(12.))
                    .hover(move |style| style.bg(hover))
                    .child(
                        words(line.to_string(), 12., look.hint)
                            .font(look.code_font.clone())
                            .w(u(44.))
                            .text_end(),
                    )
                    .child(
                        words(place.text.clone(), 12.5, look.soft)
                            .font(look.code_font.clone())
                            .flex_1()
                            .min_w_0()
                            .text_left()
                            .truncate(),
                    )
                    .children(place.note.clone().map(|note| words(note, 12., look.muted)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_to_place(&file, line, column, window, cx);
                    })),
            );
        }
        list.into_any_element()
    }

    /// What the status bar says about clangd, if there is something to say.
    pub(super) fn code_status(&self, cx: &App) -> Option<String> {
        if let Some(words) = self.deeper.status() {
            return Some(words);
        }
        let code = self.code.read(cx);
        if let Some(survey) = code.survey() {
            return Some(t!(
                "Checking {done} of {total}",
                done = survey.done,
                total = survey.total
            ));
        }
        match code.status {
            Status::Idle | Status::Ready => None,
            Status::Reading(percent) => Some(t!("Reading the project, {percent} %", percent)),
            Status::Missing => Some(t("No completion").to_owned()),
            Status::Stopped => Some(t("Completion stopped").to_owned()),
        }
    }

    pub(super) fn explain_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.deeper.status().is_some() {
            return self.explain_deeper(window, cx);
        }
        if self.code.read(cx).survey().is_some() {
            let stop = cx.weak_entity();
            let stop = Answer::new(t("Stop the check"), move |window, cx| {
                let _ = stop.update(cx, |this, cx| {
                    // It can be over by now.
                    if this.code.read(cx).survey().is_some() {
                        this.check_project(window, cx);
                    }
                });
            });
            return ask(
                t("All files of the project are being checked"),
                t("You can work meanwhile. What is found goes to the list of problems."),
                vec![Answer::close(t("Go on")).main(), stop],
                window,
                cx,
            );
        }
        let status = self.code.read(cx).status.clone();
        if !matches!(status, Status::Missing | Status::Stopped) {
            return tell(explain(&status), window, cx);
        }
        let code = self.code.clone();
        let again = Answer::new(t("Try again"), move |_, cx| {
            code.update(cx, |code, cx| code.start_again(cx));
        });
        ask(
            t("Completion doesn't work now"),
            explain(&status),
            vec![Answer::close(t("Close")), again.main()],
            window,
            cx,
        );
    }
}

/// What to ask when uses of a name may be missing.
pub(super) struct Doubt {
    pub name: String,
    pub title: String,
    pub anyway: &'static str,
    /// Opens closed notebooks and does all of it once more: the words for that, and how.
    pub again: Option<(&'static str, Again)>,
}

pub(super) type Again = Rc<dyn Fn(&mut Workbench, &mut Window, &mut Context<Workbench>)>;

pub(super) fn files(count: usize) -> String {
    plural(count, "{count} file", "{count} files", &[])
}

/// Says that `left` files still have the word.
pub(super) fn still_there(left: usize) -> String {
    if left == 0 {
        return String::new();
    }
    t!(
        " The word is still in {files}. That is right if it means something else there.",
        files = files(left)
    )
}

/// Files where the word is also in places that the changes leave alone.
fn files_with_more(
    found: Vec<FileMatches>,
    changes: &[(PathBuf, Vec<TextEdit>)],
    open: &HashMap<PathBuf, String>,
) -> Vec<PathBuf> {
    let more = |file: &FileMatches| {
        let Some((_, edits)) = changes.iter().find(|(path, _)| *path == file.path) else {
            return true;
        };
        let read = || Some(text::decode(&std::fs::read(&file.path).ok()?)?.source);
        let source = open.get(&file.path).cloned().or_else(read);
        let changed = convert::places(&source.unwrap_or_default(), edits);
        let is_changed = |range| changed.contains(range);
        !file.matches.iter().all(|found| is_changed(&found.range))
    };
    let left = found.into_iter().filter(more);
    left.map(|file| file.path).collect()
}

/// Whether the word is in the code of a notebook that includes files of the project.
fn may_use(notebook: &Path, has_word: impl Fn(&str) -> bool) -> bool {
    let text = std::fs::read_to_string(notebook).ok();
    let Some(notebook) = text.and_then(|text| Notebook::read(&text).ok()) else {
        return false;
    };
    let code = notebook.cells.iter().filter(|cell| cell.kind.runs());
    let code: Vec<_> = code.map(|cell| cell.source.as_str()).collect();
    let includes = |line: &str| {
        let line = line.trim_start().strip_prefix('#');
        let line = line.and_then(|line| line.trim_start().strip_prefix("include"));
        line.is_some_and(|line| line.trim_start().starts_with('"'))
    };
    code.iter().flat_map(|code| code.lines()).any(includes)
        && code.iter().any(|code| has_word(code))
}

/// The last block of code in an explanation, on one line.
fn code_in(words: &str) -> Option<String> {
    let (_, code) = words.rsplit_once("```cpp\n")?;
    let lines = code.lines().take_while(|line| !line.starts_with("```"));
    let lines = lines.map(str::trim).filter(|line| !line.starts_with("//"));
    Some(lines.collect::<Vec<_>>().join(" ")).filter(|words| !words.is_empty())
}

fn is_namespace(explained: Hover) -> bool {
    matches!(explained.contents, HoverContents::Markup(text) if text.value.starts_with("### namespace"))
}

/// The usual reasons in our words. Others stay as clangd says them.
fn why_not_renamed(reason: &str) -> String {
    let ours = [
        (
            "not a supported kind",
            t("Namespaces and macros can't be renamed this way. Use Replace in Search."),
        ),
        (
            "outside",
            t("It belongs to a library, not to this project."),
        ),
        (
            "not eligible for indexing",
            t("It belongs to a library, not to this project."),
        ),
        ("no symbol", t("There is no name at this place.")),
        ("keyword", t("The new name is a word of the language.")),
        ("conflict", t("The new name is already used here.")),
        (
            "not a valid identifier",
            t("The new name can only have letters, digits and _."),
        ),
    ];
    let known = ours.iter().find(|(theirs, _)| reason.contains(theirs));
    known.map_or_else(|| reason.to_owned(), |(_, ours)| (*ours).to_owned())
}

pub(super) fn explain(status: &Status) -> &'static str {
    match status {
        Status::Missing if cfg!(target_os = "linux") => t(
            "Completion, renaming, formatting and mistakes while you type need clangd. Install it with the package manager of your system, for example with “sudo apt install clangd”.",
        ),
        Status::Missing => t(
            "Completion, renaming, formatting and mistakes while you type need clangd, which belongs to the app but is missing. Install Clover Notebook again.",
        ),
        Status::Stopped => t(
            "clangd, which reads your code, stopped several times. Your files are safe, and running programs still works.",
        ),
        Status::Reading(_) => t(
            "The app is reading the files of the project. Until it has finished, names from files that aren't open can be missing.",
        ),
        Status::Idle | Status::Ready => t("This works in the code of C and C++, up to 2 MB."),
    }
}

/// The lines with these places, with every file read once.
#[allow(clippy::mutable_key_type)]
fn read_uses(places: Vec<Location>, open: HashMap<PathBuf, String>) -> Vec<Use> {
    let mut files: BTreeMap<PathBuf, Vec<lsp_types::Range>> = BTreeMap::new();
    for place in places {
        if let Some(path) = clangd::path(&place.uri) {
            files.entry(path).or_default().push(place.range);
        }
    }
    let mut uses = Vec::new();
    for (file, mut ranges) in files {
        ranges.sort_by_key(|range| range.start);
        ranges.dedup();
        let source = open.get(&file).cloned().or_else(|| {
            let bytes = std::fs::read(&file).ok()?;
            Some(text::decode(&bytes)?.source)
        });
        let source = source.unwrap_or_default();
        let lines = convert::Lines::new(&source);
        for range in ranges {
            let line = lines.line(range.start.line);
            let before = line.chars().take(range.start.character as usize);
            uses.push(Use {
                file: file.clone(),
                line: range.start.line + 1,
                column: before.map(char::len_utf8).sum::<usize>() as u32 + 1,
                text: line.trim().to_owned(),
                note: None,
            });
        }
    }
    uses
}

impl Workbench {
    pub(super) fn count(&self, severity: Severity, cx: &App) -> usize {
        let problems = self.problems(cx);
        problems
            .iter()
            .filter(|problem| problem.severity == severity)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn notices_uses_that_a_rename_misses() {
        let query = Query {
            text: "go".into(),
            match_case: true,
            whole_word: true,
            pattern: false,
        };
        let edit = |line, letter| {
            let start = lsp_types::Position::new(line, letter);
            let end = lsp_types::Position::new(line, letter + 2);
            TextEdit::new(lsp_types::Range::new(start, end), "run".into())
        };
        let (all, some, none) = ("/all.c", "/some.c", "/none.c");
        let open = [(all, "é go();"), (some, "go();\ngo();"), (none, "go();")];
        let files = open.map(|(path, _)| PathBuf::from(path));
        let open: HashMap<PathBuf, String> =
            open.map(|(path, text)| (path.into(), text.into())).into();
        let changes = [
            (all.into(), vec![edit(0, 2)]),
            (some.into(), vec![edit(1, 0)]),
        ];
        let stop = AtomicBool::new(false);
        let found = find_in_files(&query.compile().unwrap(), &files, &open, 99, &stop);
        let left = files_with_more(found, &changes, &open);
        assert_eq!(left, [PathBuf::from(some), PathBuf::from(none)]);
    }
}
