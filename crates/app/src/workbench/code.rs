//! Commands that need to know what the code means, and the list of mistakes that comes
//! from both clangd and the last build.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clover_language::lsp_types::{
    self, Hover, HoverContents, HoverParams, Location, ReferenceContext, ReferenceParams,
    RenameParams, TextDocumentPositionParams, TextEdit, WorkspaceEdit, request,
};
use clover_language::{clangd, convert};
use clover_toolchain::diagnostics::{Diagnostic as Problem, Severity};
use clover_workspace::text;
use gpui_kit::component::input::RopeExt;
use gpui_kit::{prelude::*, *};

use super::{Panel, Workbench};
use crate::ask::{ask_words, failed, tell};
use crate::code::{Code, CodeEvent, Setup, Status, ask_definition, definitions};
use crate::document::Document;
use crate::look::{c, look, u};
use crate::preferences::settings;
use crate::widgets::{column, icon, row, text as words};

/// Where a name is used.
pub struct Uses {
    pub name: String,
    /// clangd only looks for namespaces in the file where it was asked.
    pub only_open: bool,
    pub places: Vec<Use>,
}

pub struct Use {
    file: PathBuf,
    /// Counted from 1. The column counts bytes.
    line: u32,
    column: u32,
    text: String,
}

impl Workbench {
    /// Tells clangd what belongs to the open folder and how it is built.
    pub(super) fn set_up_code(&mut self, cx: &mut Context<Self>) {
        let Some(compiler) = self.compiler(cx).cloned() else {
            return;
        };
        let user = &settings(cx).build.options;
        let folder = self.folder.clone();
        // A stranger's project can't choose options before someone trusts it.
        let trusted = folder
            .as_ref()
            .filter(|folder| self.session.is_trusted(folder));
        let options = match trusted.map(|folder| (folder, clover_project::load(folder))) {
            Some((folder, Ok(project))) => project.options(folder, user),
            _ => match &folder {
                Some(folder) => clover_project::Project::default().options(folder, user),
                None => user.clone(),
            },
        };
        let setup = Setup {
            compiler,
            options,
            folder,
        };
        let files = self.files.clone();
        self.code
            .update(cx, |code, cx| code.set_up(setup, files, cx));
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
                cx.notify();
            }
            CodeEvent::Show(path, range) => {
                let (path, start) = (path.clone(), range.start);
                // The editor that was clicked is still busy with the click.
                cx.defer_in(window, move |this, window, cx| {
                    this.show_place(&path, start, window, cx);
                });
            }
            CodeEvent::Change(edit) => {
                let edit = (**edit).clone();
                cx.defer_in(window, move |this, window, cx| {
                    this.apply_edit(edit, window, cx);
                });
            }
        }
    }

    /// What is wrong, each thing once. clangd knows what was typed since the build,
    /// and the build knows the files that aren't open and what the linker said.
    pub(super) fn problems(&self, cx: &App) -> Vec<Problem> {
        let mut all = self.runner.problems.clone();
        for problem in self.code.read(cx).all_problems(cx) {
            let same = |other: &Problem| {
                other.file == problem.file
                    && other.line == problem.line
                    && other.severity == problem.severity
            };
            if !self.runner.problems.iter().any(same) {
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
            .filter(|problem| problem.file == path && problem.line > 0)
            .collect();
        document.update(cx, |document, cx| document.set_problems(ours, cx));
    }

    pub(super) fn document_at(&self, path: &Path, cx: &App) -> Option<Entity<Document>> {
        self.documents()
            .into_iter()
            .find(|document| document.read(cx).path == path)
    }

    fn show_place(
        &mut self,
        path: &Path,
        place: lsp_types::Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remember_place(cx);
        let Some(document) = self.open_file(path, window, cx) else {
            return;
        };
        let editor = document.read(cx).editor().cloned();
        if let Some(editor) = editor {
            editor.update(cx, |editor, cx| {
                editor.set_cursor_position(place, window, cx)
            });
        }
    }

    /// The question about the name at the cursor, or a message why there is none.
    fn at_cursor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(
        std::rc::Rc<clover_language::server::Server>,
        TextDocumentPositionParams,
        String,
    )> {
        let document = self.active_document()?;
        let (path, editor) = {
            let document = document.read(cx);
            (document.path.clone(), document.editor()?.clone())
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
                tell("Put the cursor on a name first.", window, cx);
                return None;
            }
            found
        };
        let asked = self.code.update(cx, |code, cx| code.at(&path, offset, cx));
        match asked {
            Some((server, place)) => Some((server, place, name)),
            None => {
                let status = self.code.read(cx).status.clone();
                tell(explain(&status), window, cx);
                None
            }
        }
    }

    pub(super) fn go_to_definition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((server, place, name)) = self.at_cursor(window, cx) else {
            return;
        };
        let answer = ask_definition(&server, place);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.get().await;
            let _ = this.update_in(cx, |this, window, cx| match answer.map(definitions) {
                Ok(places) => match places.first().and_then(|place| {
                    Some((
                        clangd::path(&place.target_uri)?,
                        place.target_selection_range,
                    ))
                }) {
                    Some((path, range)) => this.show_place(&path, range.start, window, cx),
                    None => tell(
                        format!("“{name}” is defined nowhere in this project."),
                        window,
                        cx,
                    ),
                },
                Err(error) => failed(format!("“{name}” can't be looked up: {error}"), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn find_uses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((server, place, name)) = self.at_cursor(window, cx) else {
            return;
        };
        let explained = server.request::<request::HoverRequest>(HoverParams {
            text_document_position_params: place.clone(),
            work_done_progress_params: Default::default(),
        });
        let answer = server.request::<request::References>(ReferenceParams {
            text_document_position: place,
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
                    let open = this.documents().into_iter().map(|document| {
                        let document = document.read(cx);
                        (document.path.clone(), document.source(cx))
                    });
                    let open = open.collect();
                    this.uses = Some(Uses {
                        name,
                        only_open: explained.is_some_and(is_namespace),
                        places: read_uses(places.unwrap_or_default(), open),
                    });
                    this.show_panel(Panel::Uses, cx);
                }
                Err(error) => failed(format!("“{name}” can't be looked up: {error}"), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((server, place, name)) = self.at_cursor(window, cx) else {
            return;
        };
        let this = cx.entity();
        let old = name.clone();
        ask_words(
            format!("Rename “{name}”"),
            "Everywhere in this project, also in files that aren't open. Other things with the same name stay.",
            name,
            "Rename",
            move |new, window, cx| {
                let new = new.trim().to_owned();
                if new.is_empty() || new == old {
                    return;
                }
                let answer = server.request::<request::Rename>(RenameParams {
                    text_document_position: place.clone(),
                    new_name: new.clone(),
                    work_done_progress_params: Default::default(),
                });
                let old = old.clone();
                this.update(cx, |_, cx| {
                    cx.spawn_in(window, async move |this, cx| {
                        let answer = answer.get().await;
                        let _ = this.update_in(cx, |this, window, cx| match answer {
                            Ok(Some(edit)) => {
                                if let Some(count) = this.apply_edit(edit, window, cx) {
                                    this.forget_uses();
                                    let files = if count == 1 {
                                        "1 file"
                                    } else {
                                        &format!("{count} files")
                                    };
                                    tell(
                                        format!("“{old}” is “{new}” now, in {files}."),
                                        window,
                                        cx,
                                    );
                                }
                            }
                            Ok(None) => tell(format!("“{old}” can't be renamed."), window, cx),
                            Err(error) => {
                                let why = why_not_renamed(&error.to_string());
                                failed(format!("“{old}” wasn't renamed. {why}"), window, cx)
                            }
                        });
                    })
                    .detach();
                });
            },
            window,
            cx,
        );
    }

    /// The list shows lines as they were, which are different now.
    fn forget_uses(&mut self) {
        self.uses = None;
        if self.panel == Some(Panel::Uses) {
            self.panel = None;
        }
    }

    /// Changes files as clangd says. The answer is how many, or `None` if not all
    /// could be changed.
    fn apply_edit(
        &mut self,
        edit: WorkspaceEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let Some(changes) = convert::changes(edit) else {
            failed(
                "This change needs more than new text, so nothing was changed.",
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
            return Some(paths.len());
        }
        failed(
            format!("These files didn't change. {}", failures.join(", ")),
            window,
            cx,
        );
        None
    }

    pub(super) fn render_uses(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let Some(uses) = &self.uses else {
            return row().into_any_element();
        };
        let hover = c(look.hover);
        let count = uses.places.len();
        let title = match count {
            0 => format!("“{}” is used nowhere", uses.name),
            1 => format!("“{}” is used once", uses.name),
            _ => format!("“{}” is used {count} times", uses.name),
        };
        let mut list = column()
            .id("uses")
            .size_full()
            .overflow_y_scroll()
            .py(u(6.))
            .child(words(title, 12., look.muted).px(u(16.)).py(u(4.)));
        if uses.only_open {
            let hint = "Only in this file. Namespaces can't be looked up in the others: search for the name instead.";
            list = list.child(words(hint, 12., look.muted).px(u(16.)).pb(u(4.)));
        }
        let mut last: Option<&Path> = None;
        for (index, place) in uses.places.iter().enumerate() {
            if last != Some(&place.file) {
                last = Some(&place.file);
                let name = self.short_path(&place.file);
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
                            .text_right(),
                    )
                    .child(
                        words(place.text.clone(), 12.5, look.soft)
                            .font(look.code_font.clone())
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.remember_place(cx);
                        if let Some(document) = this.open_file(&file, window, cx) {
                            document.update(cx, |document, cx| {
                                document.go_to(line, column, window, cx);
                            });
                        }
                    })),
            );
        }
        list.into_any_element()
    }

    /// What the status bar says about clangd, if there is something to say.
    pub(super) fn code_status(&self, cx: &App) -> Option<String> {
        match self.code.read(cx).status {
            Status::Idle | Status::Ready => None,
            Status::Reading(percent) => Some(format!("Reading the project, {percent} %")),
            Status::Missing => Some("No completion".to_owned()),
            Status::Stopped => Some("Completion stopped".to_owned()),
        }
    }

    pub(super) fn explain_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::ask::{Answer, ask};
        let status = self.code.read(cx).status.clone();
        if !matches!(status, Status::Missing | Status::Stopped) {
            return tell(explain(&status), window, cx);
        }
        let code = self.code.clone();
        let again = Answer::new("Try again", move |_, cx| {
            code.update(cx, |code, cx| code.start_again(cx));
        });
        ask(
            "Completion doesn't work now",
            explain(&status),
            vec![Answer::close("Close"), again.main()],
            window,
            cx,
        );
    }
}

fn is_namespace(explained: Hover) -> bool {
    matches!(explained.contents, HoverContents::Markup(text) if text.value.starts_with("### namespace"))
}

/// The usual reasons in our words. Others stay as clangd says them.
fn why_not_renamed(reason: &str) -> String {
    let ours = [
        (
            "not a supported kind",
            "Namespaces and macros can't be renamed this way. Use Replace in Search.",
        ),
        ("outside", "It belongs to a library, not to this project."),
        (
            "not eligible for indexing",
            "It belongs to a library, not to this project.",
        ),
        ("no symbol", "There is no name at this place."),
        ("keyword", "The new name is a word of the language."),
        ("conflict", "The new name is already used here."),
        (
            "not a valid identifier",
            "The new name can only have letters, digits and _.",
        ),
    ];
    let known = ours.iter().find(|(theirs, _)| reason.contains(theirs));
    known.map_or_else(|| reason.to_owned(), |(_, ours)| (*ours).to_owned())
}

fn explain(status: &Status) -> &'static str {
    match status {
        Status::Missing if cfg!(target_os = "linux") => {
            "Completion, renaming and mistakes while you type need clangd. Install it with the package manager of your system, for example with “sudo apt install clangd”."
        }
        Status::Missing if cfg!(target_os = "macos") => {
            "Completion, renaming and mistakes while you type need clangd, which comes with Apple's command line tools. Run a program first: the app offers to install them."
        }
        Status::Missing => {
            "Completion, renaming and mistakes while you type need clangd, which belongs to the app but is missing. Install Clover Notebook again."
        }
        Status::Stopped => {
            "clangd, which reads your code, stopped several times. Your files are safe, and running programs still works."
        }
        Status::Reading(_) => {
            "The app is reading the files of the project. Until it has finished, names from files that aren't open can be missing."
        }
        Status::Idle | Status::Ready => "This works in C and C++ files, up to 2 MB.",
    }
}

/// The lines with these places, with every file read once.
#[allow(clippy::mutable_key_type)]
fn read_uses(places: Vec<Location>, open: std::collections::HashMap<PathBuf, String>) -> Vec<Use> {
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
