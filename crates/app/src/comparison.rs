//! An earlier text of a file beside its text now.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clover_git::log::{Commit, Touched};
use clover_git::program::Repository;
use clover_git::status::Kind;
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
}

impl Before {
    pub fn version(&self) -> Option<&Version> {
        match self {
            Self::Version(version) => Some(version),
            Self::Committed { .. } | Self::Commit { .. } => None,
        }
    }

    pub fn is_committed(&self) -> bool {
        matches!(self, Self::Committed { .. })
    }

    fn read(&self) -> Result<String, String> {
        match self {
            Self::Version(version) => read(version.read()),
            Self::Committed { name: None, .. } => Ok(String::new()),
            Self::Committed {
                repository,
                name: Some(name),
            } => read_at(repository, "HEAD", name),
            Self::Commit {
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
        }
    }

    /// The text after it, if that isn't the one now.
    fn read_after(&self) -> Option<Result<String, String>> {
        let Self::Commit {
            repository,
            commit,
            touched,
        } = self
        else {
            return None;
        };
        Some(match touched.kind {
            Kind::Deleted => Ok(String::new()),
            _ => read_at(repository, &commit.id, &touched.name),
        })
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
}

enum Shown {
    Looking,
    Same,
    Changes(Entity<DiffState>, Change),
    Failed(String),
}

pub struct Comparison {
    pub file: PathBuf,
    pub before: Before,
    /// The file in its tab, if it is open. Its text may not be saved.
    document: Option<(WeakEntity<Document>, Subscription)>,
    shown: Shown,
    looking: Option<Task<()>>,
}

impl EventEmitter<ComparisonEvent> for Comparison {}

impl Comparison {
    pub fn new(file: PathBuf, before: Before) -> Self {
        Self {
            file,
            before,
            document: None,
            shown: Shown::Looking,
            looking: None,
        }
    }

    pub fn name(&self) -> String {
        let name = self.file.file_name().unwrap_or_default().to_string_lossy();
        match &self.before {
            Before::Version(version) => format!("{name}, {}", clock(version.when)),
            Before::Committed { .. } => format!("{name}, changes"),
            Before::Commit { commit, .. } => format!("{name}, {}", commit.short()),
        }
    }

    /// Shows something else in the same tab.
    pub fn show(&mut self, file: PathBuf, before: Before) {
        self.file = file;
        self.before = before;
        self.shown = Shown::Looking;
    }

    /// The file has another name, and with it the places of its versions.
    pub fn moved(&mut self, file: PathBuf, cx: &mut Context<Self>) {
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

    /// Compares with the text of an open file from now on.
    pub fn follow(&mut self, document: Option<&Entity<Document>>, cx: &mut Context<Self>) {
        let is_about_now = !matches!(self.before, Before::Commit { .. });
        self.document = document.filter(|_| is_about_now).map(|document| {
            let events = cx.subscribe(document, |this, _, event, cx| {
                if matches!(event, DocumentEvent::Changed | DocumentEvent::Saved) {
                    this.refresh(WAIT, cx);
                }
            });
            (document.downgrade(), events)
        });
        self.refresh(Duration::ZERO, cx);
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
        let (file, before) = (self.file.clone(), self.before.clone());
        self.looking = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(open) = this.update(cx, |this, cx| {
                let document = this.document.as_ref()?.0.upgrade()?;
                let document = document.read(cx);
                document
                    .editor()
                    .map(|_| (document.source(cx), document.language))
            }) else {
                return;
            };
            let work = cx.background_executor().spawn(async move {
                let earlier = before.read()?;
                if let Some(after) = before.read_after() {
                    let after = after?;
                    let shown = if after.is_empty() { &earlier } else { &after };
                    let language = crate::document::language_name(&file, shown);
                    return difference(&earlier, &after, language);
                }
                let (now, language) = match open {
                    Some((source, language)) => (source, language),
                    // Deleting a file is a change too.
                    None if before.is_committed() && !file.exists() => {
                        let language = crate::document::language_name(&file, &earlier);
                        (String::new(), language)
                    }
                    None => {
                        let source = read(std::fs::read(&file))?;
                        let language = crate::document::language_name(&file, &source);
                        (source, language)
                    }
                };
                difference(&earlier, &now, language)
            });
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.shown = match (found, &this.shown) {
                    (Err(error), _) => Shown::Failed(error),
                    (Ok(None), _) => Shown::Same,
                    // The same view keeps its place while someone types.
                    (Ok(Some((files, change))), Shown::Changes(state, _)) => {
                        let state = state.clone();
                        state.update(cx, |state, cx| state.set_files(files, cx));
                        Shown::Changes(state, change)
                    }
                    (Ok(Some((files, change))), _) => {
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
        let about = match &self.before {
            Before::Version(version) => {
                let (day, time) = (day(version.when), clock(version.when));
                format!("{day}, {time}, compared with now")
            }
            Before::Committed { name: None, .. } => "New since the last commit".to_owned(),
            Before::Committed { .. } => "Changes since the last commit".to_owned(),
            Before::Commit { commit, .. } => format!("{}: {}", commit.short(), commit.subject),
        };
        let changes = match &self.shown {
            Shown::Changes(state, change) => Some((state.clone(), *change)),
            _ => None,
        };
        let side_by_side = settings(cx).editor.compare_side_by_side;
        let (sign, other) = if side_by_side {
            ("rows-2", "Show in one column")
        } else {
            ("columns-2", "Show side by side")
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
                    icon_button("previous", "chevron-up", "Previous change", cx).on_click(
                        move |_, _, cx| previous.update(cx, |state, cx| state.previous_change(cx)),
                    ),
                )
                .child(
                    icon_button("next", "chevron-down", "Next change", cx).on_click(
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
                    icon_button("copy", "copy", "Open as a new file", cx)
                        .on_click(version_event(version, ComparisonEvent::Copy)),
                )
                .when(!is_same, |bar| {
                    bar.child(
                        main_button("back", "rotate-ccw", "Go back to this version", cx)
                            .on_click(version_event(version, ComparisonEvent::GoBack)),
                    )
                }),
            Before::Committed { .. } => bar
                .when(self.file.is_file(), |bar| {
                    bar.child(
                        quiet_button("open", "pencil", "Open the file", cx)
                            .on_click(event(ComparisonEvent::ShowFile)),
                    )
                })
                .when(!is_same, |bar| {
                    bar.child(
                        quiet_button("undo", "undo-2", "Undo all", cx)
                            .on_click(event(ComparisonEvent::UndoAll)),
                    )
                }),
            Before::Commit { .. } => bar.when(self.file.is_file(), |bar| {
                bar.child(
                    quiet_button("open", "pencil", "Open the file", cx)
                        .on_click(event(ComparisonEvent::ShowFile)),
                )
            }),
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

type Difference = Option<(Vec<DiffFile>, Change)>;

fn difference(before: &str, after: &str, language: &'static str) -> Result<Difference, String> {
    let Some(patch) = compare::patch(before, after) else {
        return Ok(None);
    };
    let files = DiffFile::parse(&patch).map_err(|error| error.to_string())?;
    let files = files.into_iter().map(|file| file.with_language(language));
    Ok(Some((files.collect(), compare::count(before, after))))
}

fn read(bytes: std::io::Result<Vec<u8>>) -> Result<String, String> {
    decode(&bytes.map_err(|error| error.to_string())?)
}

fn read_at(repository: &Repository, commit: &str, name: &str) -> Result<String, String> {
    let bytes = repository.file_at(commit, name);
    decode(&bytes.map_err(|problem| problem.to_string())?)
}

fn decode(bytes: &[u8]) -> Result<String, String> {
    let text = text::decode(bytes).ok_or("it is not text")?;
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
                note("The file is the same as in the last commit.".into())
            }
            Shown::Same if matches!(self.before, Before::Commit { .. }) => {
                note("The text is the same. Only its name or its place changed.".into())
            }
            Shown::Same => note("The file is the same as in this version.".into()),
            Shown::Failed(error) => note(format!("This file can't be compared: {error}.")),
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
