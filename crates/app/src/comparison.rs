//! An earlier text of a file, or another text, beside its text now.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use clover_cells::file::{Notebook, is_notebook};
use clover_git::log::{Commit, Touched};
use clover_git::program::Repository;
use clover_git::status::Kind;
use clover_words::t;
use clover_workspace::compare::{self, Change};
use clover_workspace::history::Version;
use clover_workspace::text;
use gpui_kit::component::diff::{Diff, DiffFile, DiffHunkSeparator, DiffMode, DiffState};
use gpui_kit::{prelude::*, *};

use crate::document::{Document, DocumentEvent, Stores};
use crate::history_panel::{clock, day};
use crate::look::{c, look, u};
use crate::preferences::{change, settings};
use crate::widgets::{
    changed_lines, column, file_icon, icon_button, main_button, paragraph, quiet_button, row,
    text as words,
};

/// Typing in the file changes the comparison after this pause.
const WAIT: Duration = Duration::from_millis(300);
/// Unchanged lines around a change. A click shows the others.
const AROUND: usize = 4;

/// What the text now is compared with.
#[derive(Clone)]
pub enum Before {
    /// What the app kept.
    Version(Version),
    /// The last commit. `name` is what the file was called there, if it was there.
    Committed {
        repository: Arc<Repository>,
        name: Option<String>,
    },
    /// What one commit changed. The text now doesn't count.
    Commit {
        repository: Arc<Repository>,
        commit: Arc<Commit>,
        touched: Touched,
    },
    /// Another file.
    Other(PathBuf),
    /// What someone copied. `part` is what they had chosen in the file, if anything.
    Clipboard { text: String, part: Option<String> },
    /// What a program printed. The file has what it was expected to print.
    Printed(String),
    /// The file on the disk, for a text that isn't saved.
    Saved,
}

/// What is known about both texts without reading files.
struct Question {
    file: PathBuf,
    before: Before,
    /// The texts of open files.
    open: HashMap<PathBuf, String>,
}

impl Question {
    fn text_of(&self, file: &Path) -> Result<String, String> {
        match self.open.get(file) {
            Some(text) => Ok(text.clone()),
            None => read(std::fs::read(file)),
        }
    }

    fn earlier(&self) -> Result<String, String> {
        match &self.before {
            Before::Version(version) => read(version.read()),
            Before::Committed { name: None, .. } => Ok(String::new()),
            Before::Committed {
                repository,
                name: Some(name),
            } => read_at(repository, "HEAD", name),
            Before::Commit {
                repository,
                commit,
                touched,
            } => match commit.parents.first() {
                Some(parent) if touched.kind != Kind::Added => {
                    let name = touched.before.as_ref().unwrap_or(&touched.name);
                    read_at(repository, parent, name)
                }
                _ => Ok(String::new()),
            },
            Before::Other(other) => self.text_of(other),
            Before::Clipboard { text, .. } => Ok(text.clone()),
            Before::Saved | Before::Printed(_) => read(std::fs::read(&self.file)),
        }
    }

    fn later(&self) -> Result<String, String> {
        match &self.before {
            Before::Commit {
                repository,
                commit,
                touched,
            } => match touched.kind {
                Kind::Deleted => Ok(String::new()),
                _ => read_at(repository, &commit.id, &touched.name),
            },
            Before::Clipboard {
                part: Some(part), ..
            } => Ok(part.clone()),
            Before::Printed(text) => Ok(text.clone()),
            // Deleting a file is a change too.
            Before::Committed { .. }
                if !self.open.contains_key(&self.file) && !self.file.exists() =>
            {
                Ok(String::new())
            }
            _ => self.text_of(&self.file),
        }
    }

    fn answer(&self) -> Result<Difference, String> {
        let (earlier, later) = (self.earlier()?, self.later()?);
        if earlier == later {
            return Ok(Difference::Same);
        }
        let first = match &self.before {
            Before::Other(other) => other,
            _ => &self.file,
        };
        if let (Some(earlier), Some(later)) = (cells(first, &earlier), cells(&self.file, &later)) {
            return if earlier == later {
                Ok(Difference::OnlyOutputs)
            } else {
                difference(&earlier, &later, "markdown")
            };
        }
        let shown = if later.is_empty() { &earlier } else { &later };
        let language = crate::document::language_name(&self.file, shown);
        difference(&earlier, &later, language)
    }
}

/// A notebook in a form that is easy to read and leaves out the outputs.
fn cells(file: &Path, source: &str) -> Option<String> {
    if !is_notebook(file) {
        return None;
    }
    if source.is_empty() {
        return Some(String::new());
    }
    Some(Notebook::read(source).ok()?.as_markdown(file))
}

/// The names of two files. Those with the same name also get the folders that differ.
fn names(one: &Path, other: &Path) -> (String, String) {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.into_owned()
    };
    if name(one) != name(other) {
        return (name(one), name(other));
    }
    let both = one.components().zip(other.components());
    let same = both.take_while(|(one, other)| one == other).count();
    let rest = |path: &Path| {
        let rest: PathBuf = path.components().skip(same).collect();
        rest.to_string_lossy().into_owned()
    };
    (rest(one), rest(other))
}

impl Before {
    pub fn version(&self) -> Option<&Version> {
        match self {
            Self::Version(version) => Some(version),
            _ => None,
        }
    }

    pub fn is_committed(&self) -> bool {
        matches!(self, Self::Committed { .. })
    }
}

pub enum ComparisonEvent {
    GoBack(PathBuf, Version),
    /// Opens a version as a new file.
    Copy(PathBuf, Version),
    /// Opens the file itself.
    ShowFile(PathBuf),
    /// Brings the file back as it is in the last commit.
    UndoAll(PathBuf),
    /// Takes the file as another program wrote it, or the text here instead.
    TakeOther(PathBuf),
    KeepMine(PathBuf),
    /// Compares the second file with the first one instead.
    Swap(PathBuf, PathBuf),
}

enum Shown {
    Looking,
    Same,
    /// The cells of a notebook are the same.
    OnlyOutputs,
    Changes(Entity<DiffState>, Change),
    Failed(String),
}

pub struct Comparison {
    pub file: PathBuf,
    pub before: Before,
    /// The files that are open in a tab. Their text may not be saved.
    documents: Vec<(WeakEntity<Document>, Subscription)>,
    shown: Shown,
    looking: Option<Task<()>>,
}

impl EventEmitter<ComparisonEvent> for Comparison {}

impl Comparison {
    pub fn new(file: PathBuf, before: Before) -> Self {
        Self {
            file,
            before,
            documents: Vec::new(),
            shown: Shown::Looking,
            looking: None,
        }
    }

    pub fn name(&self) -> String {
        let name = self.file.file_name().unwrap_or_default().to_string_lossy();
        match &self.before {
            Before::Version(version) => format!("{name}, {}", clock(version.when)),
            Before::Committed { .. } => t!("{name}, changes", name),
            Before::Commit { commit, .. } => format!("{name}, {}", commit.short()),
            Before::Other(other) => {
                let (other, name) = names(other, &self.file);
                t!("{other} and {name}", other, name)
            }
            Before::Clipboard { .. } => t!("{name}, copied text", name),
            Before::Saved => t!("{name}, unsaved changes", name),
            Before::Printed(_) => t!("{name}, what it printed", name),
        }
    }

    /// Those whose text now is in it.
    pub fn files(&self) -> Vec<&Path> {
        let other = match &self.before {
            Before::Other(other) => Some(other.as_path()),
            _ => None,
        };
        other.into_iter().chain([self.file.as_path()]).collect()
    }

    /// Shows something else in the same tab.
    pub fn show(&mut self, file: PathBuf, before: Before) {
        self.file = file;
        self.before = before;
        self.shown = Shown::Looking;
    }

    /// Files have other names, and with them the places of their versions.
    pub fn moved(&mut self, new: impl Fn(&Path) -> Option<PathBuf>, cx: &mut Context<Self>) {
        if let Before::Other(other) = &mut self.before
            && let Some(new) = new(other)
        {
            *other = new;
            cx.notify();
        }
        let Some(file) = new(&self.file) else {
            return;
        };
        if let Before::Version(kept) = &mut self.before {
            let versions = cx.global::<Stores>().history.versions(&file);
            let mut versions = versions.into_iter();
            if let Some(version) = versions.find(|version| version.when == kept.when) {
                *kept = version;
            }
        }
        self.file = file;
        cx.notify();
    }

    /// Compares with the texts of its files from now on, if they are open.
    pub fn follow(&mut self, documents: &[Entity<Document>], cx: &mut Context<Self>) {
        self.documents.clear();
        if !matches!(self.before, Before::Commit { .. }) {
            for document in documents {
                let read = document.read(cx);
                if !self.files().contains(&read.path.as_path()) {
                    continue;
                }
                let events = cx.subscribe(document, |this, _, event, cx| {
                    if matches!(event, DocumentEvent::Changed | DocumentEvent::Saved) {
                        this.refresh(WAIT, cx);
                    }
                });
                self.documents.push((document.downgrade(), events));
            }
        }
        self.refresh(Duration::ZERO, cx);
    }

    /// Whether the person has to choose between both texts.
    pub fn is_waiting(&self, cx: &App) -> bool {
        let mut documents = self.documents.iter();
        matches!(self.before, Before::Saved)
            && documents.any(|(document, _)| {
                (document.upgrade()).is_some_and(|document| document.read(cx).is_waiting())
            })
    }

    /// Goes to the next change, or to the one before.
    pub fn go(&self, forward: bool, cx: &mut Context<Self>) {
        if let Shown::Changes(state, _) = &self.shown {
            state.update(cx, |state, cx| {
                if forward {
                    state.next_change(cx);
                } else {
                    state.previous_change(cx);
                }
            });
        }
    }

    /// The file or the last commit is another one now.
    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        self.refresh(Duration::ZERO, cx);
    }

    fn refresh(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.looking = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(question) = this.update(cx, |this, cx| {
                let open = this.documents.iter();
                let open = open.filter_map(|(document, _)| document.upgrade());
                let open = open.filter(|document| document.read(cx).has_text());
                Question {
                    file: this.file.clone(),
                    before: this.before.clone(),
                    open: open
                        .map(|document| {
                            let document = document.read(cx);
                            (document.path.clone(), document.source(cx))
                        })
                        .collect(),
                }
            }) else {
                return;
            };
            let work = cx
                .background_executor()
                .spawn(async move { question.answer() });
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.shown = match (found, &this.shown) {
                    (Err(error), _) => Shown::Failed(error),
                    (Ok(Difference::Same), _) => Shown::Same,
                    (Ok(Difference::OnlyOutputs), _) => Shown::OnlyOutputs,
                    // The same view keeps its place while someone types.
                    (Ok(Difference::Changes(files, change)), Shown::Changes(state, _)) => {
                        let state = state.clone();
                        state.update(cx, |state, cx| state.set_files(files, cx));
                        Shown::Changes(state, change)
                    }
                    (Ok(Difference::Changes(files, change)), _) => {
                        let mode = mode(cx);
                        let state = cx.new(|cx| {
                            DiffState::new(files, cx)
                                .with_mode(mode)
                                .with_context_lines(Some(AROUND))
                        });
                        Shown::Changes(state, change)
                    }
                };
                cx.notify();
            });
        }));
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let this = cx.entity();
        let event = |make: fn(PathBuf) -> ComparisonEvent| {
            let this = this.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| cx.emit(make(this.file.clone())));
            }
        };
        let version_event = |version: &Version, make: fn(PathBuf, Version) -> ComparisonEvent| {
            let (this, version) = (this.clone(), version.clone());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    cx.emit(make(this.file.clone(), version.clone()));
                });
            }
        };
        let name = self.file.file_name().unwrap_or_default().to_string_lossy();
        let is_waiting = self.is_waiting(cx);
        let about = match &self.before {
            Before::Version(version) => {
                let (day, time) = (day(version.when), clock(version.when));
                t!("{day}, {time}, compared with now", day, time)
            }
            Before::Committed { name: None, .. } => t("New since the last commit").to_owned(),
            Before::Committed { .. } => t("Changes since the last commit").to_owned(),
            Before::Commit { commit, .. } => format!("{}: {}", commit.short(), commit.subject),
            Before::Other(other) => {
                let (other, name) = names(other, &self.file);
                t!("From {other} to {name}", other, name)
            }
            Before::Clipboard { part: None, .. } => {
                t("From what you copied to the file").to_owned()
            }
            Before::Clipboard { .. } => t("From what you copied to what you had chosen").to_owned(),
            Before::Saved if is_waiting => {
                t("From the version of another program to yours").to_owned()
            }
            Before::Saved => t("What isn't saved yet").to_owned(),
            Before::Printed(_) => t("From what was expected to what it printed").to_owned(),
        };
        let changes = match &self.shown {
            Shown::Changes(state, change) => Some((state.clone(), *change)),
            _ => None,
        };
        let side_by_side = settings(cx).editor.compare_side_by_side;
        let (sign, other) = if side_by_side {
            ("rows-2", t("Show in one column"))
        } else {
            ("columns-2", t("Show side by side"))
        };
        let bar = row()
            .h(u(46.))
            .flex_none()
            .px(u(14.))
            .gap(u(8.))
            .overflow_hidden()
            .border_b_1()
            .border_color(c(look.edge))
            .child(file_icon(&name, 15., cx))
            .child(words(about, 13., look.fg).min_w_0().truncate())
            .when_some(changes.as_ref(), |bar, (_, change)| {
                bar.child(changed_lines(*change, cx))
            })
            .child(div().flex_1())
            .when_some(changes, |bar, (state, _)| {
                let (previous, next) = (state.clone(), state);
                bar.child(
                    icon_button("previous", "chevron-up", t("Previous change"), cx).on_click(
                        move |_, _, cx| previous.update(cx, |state, cx| state.previous_change(cx)),
                    ),
                )
                .child(
                    icon_button("next", "chevron-down", t("Next change"), cx).on_click(
                        move |_, _, cx| next.update(cx, |state, cx| state.next_change(cx)),
                    ),
                )
                .child(icon_button("mode", sign, other, cx).on_click(|_, _, cx| {
                    change(cx, |values| values.editor.compare_side_by_side ^= true);
                }))
            });
        let is_same = matches!(self.shown, Shown::Same);
        match &self.before {
            Before::Version(version) => bar
                .child(
                    icon_button("copy", "copy", t("Open as a new file"), cx)
                        .on_click(version_event(version, ComparisonEvent::Copy)),
                )
                .when(!is_same, |bar| {
                    bar.child(
                        main_button("back", "rotate-ccw", t("Go back to this version"), cx)
                            .on_click(version_event(version, ComparisonEvent::GoBack)),
                    )
                }),
            Before::Committed { .. } => bar
                .when(self.file.is_file(), |bar| {
                    bar.child(
                        quiet_button("open", "pencil", t("Open the file"), cx)
                            .on_click(event(ComparisonEvent::ShowFile)),
                    )
                })
                .when(!is_same, |bar| {
                    bar.child(
                        quiet_button("undo", "undo-2", t("Undo all"), cx)
                            .on_click(event(ComparisonEvent::UndoAll)),
                    )
                }),
            Before::Commit { .. } => bar.when(self.file.is_file(), |bar| {
                bar.child(
                    quiet_button("open", "pencil", t("Open the file"), cx)
                        .on_click(event(ComparisonEvent::ShowFile)),
                )
            }),
            Before::Other(other) => bar.child({
                let (this, other) = (this.clone(), other.clone());
                quiet_button("swap", "arrow-left-right", t("Swap the files"), cx).on_click(
                    move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            let (file, other) = (this.file.clone(), other.clone());
                            cx.emit(ComparisonEvent::Swap(file, other));
                        });
                    },
                )
            }),
            Before::Saved if is_waiting => bar
                .child(
                    quiet_button("take", "", t("Use the other version"), cx)
                        .on_click(event(ComparisonEvent::TakeOther)),
                )
                .child(
                    main_button("keep", "", t("Keep mine"), cx)
                        .on_click(event(ComparisonEvent::KeepMine)),
                ),
            Before::Clipboard { .. } | Before::Saved | Before::Printed(_) => bar,
        }
        .into_any_element()
    }
}

fn mode(cx: &App) -> DiffMode {
    if settings(cx).editor.compare_side_by_side {
        DiffMode::Split
    } else {
        DiffMode::Unified
    }
}

enum Difference {
    Same,
    OnlyOutputs,
    Changes(Vec<DiffFile>, Change),
}

fn difference(before: &str, after: &str, language: &'static str) -> Result<Difference, String> {
    let Some(patch) = compare::patch(before, after) else {
        return Ok(Difference::Same);
    };
    let files = DiffFile::parse(&patch).map_err(|error| error.to_string())?;
    let files = files.into_iter().map(|file| file.with_language(language));
    Ok(Difference::Changes(
        files.collect(),
        compare::count(before, after),
    ))
}

fn read(bytes: std::io::Result<Vec<u8>>) -> Result<String, String> {
    decode(&bytes.map_err(|error| error.to_string())?)
}

fn read_at(repository: &Repository, commit: &str, name: &str) -> Result<String, String> {
    let bytes = repository.file_at(commit, name);
    decode(&bytes.map_err(|problem| problem.to_string())?)
}

fn decode(bytes: &[u8]) -> Result<String, String> {
    let text = text::decode(bytes).ok_or(t("it is not text"))?;
    Ok(text.source)
}

impl Render for Comparison {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let note = |words: String| {
            div()
                .p(u(28.))
                .child(paragraph(words, 13., look.muted))
                .into_any_element()
        };
        let content = match &self.shown {
            Shown::Looking => div().into_any_element(),
            Shown::Same if self.before.is_committed() => {
                note(t("The file is the same as in the last commit.").into())
            }
            Shown::Same if matches!(self.before, Before::Commit { .. }) => {
                note(t("The text is the same. Only its name or its place changed.").into())
            }
            Shown::Same => note(match self.before {
                Before::Other(_) => t("Both files have the same text.").into(),
                Before::Clipboard { .. } => t("The text is the same as what you copied.").into(),
                Before::Saved => t("Everything is saved.").into(),
                Before::Printed(_) => t("It printed what was expected.").into(),
                _ => t("The file is the same as in this version.").into(),
            }),
            Shown::OnlyOutputs => note(
                t("The cells are the same. Only what their programs wrote is different.").into(),
            ),
            Shown::Failed(error) => note(t!("This file can't be compared: {error}.", error)),
            Shown::Changes(state, _) => {
                let mode = mode(cx);
                if state.read(cx).mode() != mode {
                    state.update(cx, |state, cx| state.set_mode(mode, cx));
                }
                let diff = Diff::new(state)
                    .header_visible(false)
                    .hunk_separator(DiffHunkSeparator::LineInfo)
                    .soft_wrap(settings(cx).editor.wrap)
                    .size_full();
                // It takes only the family from the theme, and the rest from here.
                div()
                    .size_full()
                    .font(look.code_font.clone())
                    .child(diff)
                    .into_any_element()
            }
        };
        column()
            .size_full()
            .child(self.render_bar(cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn names_files_so_that_they_differ() {
        let names = |one: &str, other: &str| names(Path::new(one), Path::new(other));
        let pair = |one: &str, other: &str| {
            let own = |name: &str| name.replace('/', std::path::MAIN_SEPARATOR_STR);
            (own(one), own(other))
        };
        assert_eq!(names("/a/boat.c", "/b/ship.c"), pair("boat.c", "ship.c"));
        assert_eq!(
            names("/fleet/old/boat.c", "/fleet/boat.c"),
            pair("old/boat.c", "boat.c")
        );
        assert_eq!(
            names("/fleet/a/src/boat.c", "/fleet/b/src/boat.c"),
            pair("a/src/boat.c", "b/src/boat.c")
        );
    }

    #[test]
    fn compares_texts_that_are_not_saved() {
        let question = |before, open: &[(&str, &str)]| Question {
            file: "/fleet/boat.c".into(),
            before,
            open: open
                .iter()
                .map(|(file, text)| (PathBuf::from(file), (*text).to_owned()))
                .collect(),
        };
        let open = [("/fleet/boat.c", "one\ntwo\n"), ("/fleet/ship.c", "one\n")];
        let other = question(Before::Other("/fleet/ship.c".into()), &open);
        let Ok(Difference::Changes(_, change)) = other.answer() else {
            panic!("they differ");
        };
        assert_eq!((change.added, change.removed), (1, 0));
        let copied = |part: Option<&str>| {
            let before = Before::Clipboard {
                text: "two\n".into(),
                part: part.map(ToOwned::to_owned),
            };
            question(before, &open).answer().unwrap()
        };
        assert!(matches!(copied(None), Difference::Changes(..)));
        assert!(matches!(copied(Some("two\n")), Difference::Same));
    }

    #[test]
    fn leaves_out_the_outputs_of_notebooks() {
        let text = |source: &str, output: &str| {
            format!(
                r#"{{"format": "clover-c-notebook", "version": 1, "cells": [{{"kind": "code", "source": "{source}", "output": {{"text": "{output}"}}}}]}}"#
            )
        };
        let answer = |one: String, other: String| {
            let (first, second) = (PathBuf::from("/one.ccnb"), PathBuf::from("/two.ccnb"));
            let question = Question {
                file: second.clone(),
                before: Before::Other(first.clone()),
                open: HashMap::from([(first, one), (second, other)]),
            };
            question.answer().unwrap()
        };
        let same = answer(text("f();", "1"), text("f();", "2"));
        assert!(matches!(same, Difference::OnlyOutputs));
        let Difference::Changes(_, change) = answer(text("f();", "1"), text("g();", "1")) else {
            panic!("they differ");
        };
        assert_eq!((change.added, change.removed), (1, 1));
        // A damaged one is shown as it is.
        let damaged = answer("{".into(), text("f();", "1"));
        assert!(matches!(damaged, Difference::Changes(..)));
    }
}
