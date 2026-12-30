//! The commits of the repository, newest first, with the lines between them.

mod details;
mod lines;

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clover_git::graph::{Graph, Row};
use clover_git::log::{Commit, Details, Name, NameKind, Touched, Wanted};
use clover_git::program::Problem;
use clover_words::t;
use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::{prelude::*, *};

use crate::git::{Git, GitEvent};
use crate::history_panel::{clock, day};
use crate::look::{c, look, u, zoom};
use crate::sides::Sides;
use crate::widgets::menu_item;
use crate::widgets::{Reachable, column, hint, icon, icon_button, paragraph, row, text};

const LINE: f32 = 30.;
/// With less room than this, the details go below the list.
const WIDE: f32 = 860.;
/// With less room than this, the authors are only in the details.
const NARROW: f32 = 560.;
/// So many commits are read at once. More follow while someone scrolls.
const PAGE: usize = 500;
/// The search begins after this pause in typing.
const WAIT: Duration = Duration::from_millis(250);

/// What can be done with a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    NewBranch,
    NewTag,
    DeleteTag(String),
    PushTag(String),
    /// Makes its change once more on this branch.
    TakeOver,
    /// Makes a commit that undoes it.
    Undo,
    /// Looks around in the files as they were.
    Visit,
    /// Takes the last commit away and keeps its changes.
    TakeBack,
    /// Puts the commits that no server has in order.
    Tidy,
}

pub enum CommitsEvent {
    Act(Arc<Commit>, Act),
    /// Shows what a commit changed in a file.
    Compare(Arc<Commit>, Touched),
}

/// The file whose commits are listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub path: PathBuf,
    /// As Git writes it.
    pub name: String,
}

struct Shown {
    commit: Arc<Commit>,
    /// Nothing in a list with gaps, where lines would lie.
    drawn: Option<Row>,
}

pub struct Commits {
    git: Entity<Git>,
    focus: FocusHandle,
    subject: Option<Subject>,
    every_branch: bool,
    filter: Entity<InputState>,
    shown: Vec<Shown>,
    graph: Graph,
    /// Where all branches were when the list was read.
    places: String,
    has_more: bool,
    was_read: bool,
    problem: Option<String>,
    selected: Option<String>,
    /// A commit to select once the list reaches it.
    sought: Option<String>,
    details: Option<(String, Result<Details, String>)>,
    reading: Option<Task<()>>,
    reading_details: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    /// How wide the whole view is, without the zoom.
    width: f32,
    _events: [Subscription; 2],
}

impl EventEmitter<CommitsEvent> for Commits {}

impl Focusable for Commits {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Commits {
    pub fn new(git: Entity<Git>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("Words, a name or the id")));
        let events = [
            cx.subscribe(&filter, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read(WAIT, cx);
                }
            }),
            cx.subscribe(&git, |this, _, event: &GitEvent, cx| {
                if matches!(event, GitEvent::Looked { .. }) {
                    this.read(Duration::ZERO, cx);
                }
            }),
        ];
        let mut this = Self {
            git,
            focus: cx.focus_handle().tab_stop(true),
            subject: None,
            every_branch: true,
            filter,
            shown: Vec::new(),
            graph: Graph::default(),
            places: String::new(),
            has_more: false,
            was_read: false,
            problem: None,
            selected: None,
            sought: None,
            details: None,
            reading: None,
            reading_details: None,
            scroll: UniformListScrollHandle::new(),
            width: f32::MAX,
            _events: events,
        };
        this.read(Duration::ZERO, cx);
        this
    }

    pub fn name(&self) -> String {
        let file = self.subject.as_ref().and_then(|it| it.path.file_name());
        match file {
            Some(file) => t!("{name}, commits", name = file.to_string_lossy()),
            None => t("Commits").to_owned(),
        }
    }

    /// Lists the commits of one file, or all of them.
    pub fn show(&mut self, subject: Option<Subject>, cx: &mut Context<Self>) {
        if self.subject != subject {
            self.subject = subject;
            self.start_again(cx);
        }
    }

    /// Lists the commits of a file with this one selected.
    pub fn find(&mut self, subject: Subject, commit: String, cx: &mut Context<Self>) {
        self.show(Some(subject), cx);
        self.sought = Some(commit);
        if self.reading.is_none() {
            self.keep_selection(cx);
        }
    }

    fn start_again(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.places.clear();
        self.read(Duration::ZERO, cx);
        cx.notify();
    }

    fn wanted(&self, cx: &App) -> Wanted {
        Wanted {
            every_branch: self.every_branch && self.subject.is_none(),
            file: self.subject.as_ref().map(|subject| subject.name.clone()),
            words: self.filter.read(cx).value().trim().to_owned(),
        }
    }

    /// Reads the list again if a branch moved or if something else is wanted.
    fn read(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let git = self.git.read(cx);
        let has_commits = git.picture().status.commit.is_some();
        let Some(repository) = git.repository().filter(|_| has_commits).cloned() else {
            self.reading = None;
            self.shown.clear();
            self.places.clear();
            self.details = None;
            self.was_read = git.is_ready();
            cx.notify();
            return;
        };
        let wanted = self.wanted(cx);
        let known = self.places.clone();
        // Someone who scrolled down stays there.
        let most = self.shown.len().max(PAGE);
        self.reading = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let work = cx.background_executor().spawn(async move {
                let places = format!("{wanted:?}\n{}", repository.places()?);
                if places == known {
                    return Ok(None);
                }
                let commits = repository.commits(&wanted, 0, most)?;
                Ok(Some((places, commits)))
            });
            let found: Result<_, Problem> = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                this.was_read = true;
                match found {
                    Ok(None) => return,
                    Ok(Some((places, commits))) => {
                        this.problem = None;
                        this.places = places;
                        this.graph = Graph::default();
                        this.shown.clear();
                        this.has_more = commits.len() == most;
                        this.add(commits, cx);
                        this.keep_selection(cx);
                    }
                    Err(problem) => {
                        this.problem = Some(problem.to_string());
                        this.shown.clear();
                        this.places.clear();
                    }
                }
                cx.notify();
            });
        }));
    }

    fn read_more(&mut self, cx: &mut Context<Self>) {
        let git = self.git.read(cx);
        let Some(repository) = git.repository().cloned() else {
            return;
        };
        let wanted = self.wanted(cx);
        let known = self.places.clone();
        let count = self.shown.len();
        self.reading = Some(cx.spawn(async move |this, cx| {
            let work = cx.background_executor().spawn(async move {
                let commits = repository.commits(&wanted, count, PAGE)?;
                let places = format!("{wanted:?}\n{}", repository.places()?);
                Ok::<_, Problem>((places == known).then_some(commits))
            });
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                match found {
                    Ok(Some(commits)) => {
                        this.has_more = commits.len() == PAGE;
                        this.add(commits, cx);
                        if this.sought.is_some() {
                            this.keep_selection(cx);
                        }
                        cx.notify();
                    }
                    // The list is another one now.
                    Ok(None) => this.read(Duration::ZERO, cx),
                    Err(problem) => {
                        eprintln!("More commits can't be read: {problem}");
                        this.has_more = false;
                    }
                }
            });
        }));
    }

    fn add(&mut self, commits: Vec<Commit>, cx: &App) {
        let is_whole = self.subject.is_none() && self.wanted(cx).words.is_empty();
        for commit in commits {
            let drawn = is_whole.then(|| self.graph.add(&commit));
            let commit = Arc::new(commit);
            self.shown.push(Shown { commit, drawn });
        }
    }

    fn position(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.shown.iter().position(|it| it.commit.id == *selected)
    }

    fn keep_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(sought) = &self.sought {
            let found = self.shown.iter().position(|it| it.commit.id == *sought);
            if found.is_none() && self.has_more {
                return self.read_more(cx);
            }
            self.sought = None;
            if let Some(at) = found {
                return self.select(at, cx);
            }
        }
        match self.position() {
            Some(_) => {}
            None if self.shown.is_empty() => {
                self.selected = None;
                self.details = None;
            }
            None => self.select(0, cx),
        }
    }

    fn select(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(shown) = self.shown.get(at) else {
            return;
        };
        let id = shown.commit.id.clone();
        self.selected = Some(id.clone());
        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        cx.notify();
        if self.details.as_ref().is_some_and(|(known, _)| *known == id) {
            return;
        }
        let Some(repository) = self.git.read(cx).repository().cloned() else {
            return;
        };
        self.reading_details = Some(cx.spawn(async move |this, cx| {
            let commit = id.clone();
            let work = cx
                .background_executor()
                .spawn(async move { repository.details(&commit) });
            let details = work.await.map_err(|problem| problem.to_string());
            let _ = this.update(cx, |this, cx| {
                this.details = Some((id, details));
                cx.notify();
            });
        }));
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.position();
        let last = self.shown.len().saturating_sub(1);
        let to = match event.keystroke.key.as_str() {
            "down" => at.map_or(0, |at| at + 1),
            "up" => at.map_or(0, |at| at.saturating_sub(1)),
            "pagedown" => at.map_or(0, |at| at + 15),
            "pageup" => at.map_or(0, |at| at.saturating_sub(15)),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        cx.stop_propagation();
        self.select(to.min(last), cx);
    }

    /// What can be done with a commit now. Something unfinished comes first.
    fn acts(&self, commit: &Commit, cx: &App) -> Vec<(String, Act)> {
        let status = &self.git.read(cx).picture().status;
        let is_current = status.commit.as_ref() == Some(&commit.id);
        let is_free = status.doing.is_none();
        let mut acts = Vec::new();
        if is_free {
            acts.push((t("New branch from here…").to_owned(), Act::NewBranch));
        }
        acts.push((t("New tag…").to_owned(), Act::NewTag));
        if is_free {
            if !is_current {
                acts.push((t("Bring its change to this branch").into(), Act::TakeOver));
            }
            acts.push((t("Undo it with a new commit").into(), Act::Undo));
            if is_current && !commit.parents.is_empty() && !status.is_sent() {
                acts.push((t("Take it back, keep the changes").into(), Act::TakeBack));
            }
            if is_current && !status.is_sent() {
                acts.push((t("Tidy up your commits…").into(), Act::Tidy));
            }
            if !is_current {
                acts.push((t("Look at the files as they were").into(), Act::Visit));
            }
        }
        let has_server = self.git.read(cx).picture().has_server;
        for name in commit.names.iter().filter(|it| it.kind == NameKind::Tag) {
            let tag = &name.words;
            if has_server {
                acts.push((t!("Push the tag “{tag}”", tag), Act::PushTag(tag.clone())));
            }
            acts.push((
                t!("Delete the tag “{tag}”", tag),
                Act::DeleteTag(tag.clone()),
            ));
        }
        acts
    }

    fn menu(this: &Entity<Self>, commit: &Arc<Commit>, menu: PopupMenu, cx: &App) -> PopupMenu {
        let mut menu = menu;
        for (words, act) in this.read(cx).acts(commit, cx) {
            let (this, commit) = (this.clone(), commit.clone());
            menu = menu.item(menu_item(words).on_click(move |_, _, cx| {
                this.update(cx, |_, cx| {
                    cx.emit(CommitsEvent::Act(commit.clone(), act.clone()));
                });
            }));
        }
        let (id, subject) = (commit.id.clone(), commit.subject.clone());
        menu.separator()
            .item(menu_item(t("Copy id")).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
            }))
            .item(menu_item(t("Copy title")).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(subject.clone()));
            }))
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let choice = |id: &'static str, words: &'static str, every: bool| {
            let is_on = self.every_branch == every;
            row()
                .id(id)
                .role(Role::RadioButton)
                .reachable(cx)
                .aria_label(words)
                .h(u(24.))
                .px(u(10.))
                .rounded(u(6.))
                .when(is_on, |it| it.bg(c(look.pick)))
                .when(!is_on, |it| it.hover(move |style| style.bg(hover)))
                .child(text(words, 12.5, if is_on { look.fg } else { look.muted }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.every_branch != every {
                        this.every_branch = every;
                        this.start_again(cx);
                    }
                }))
        };
        let subject = self.subject.as_ref().map(|subject| {
            row()
                .gap(u(6.))
                .min_w_0()
                .child(text(t("Only"), 12.5, look.muted))
                .child(
                    text(subject.name.clone(), 12.5, look.fg)
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    icon_button("all-files", "x", t("Commits of all files"), cx)
                        .on_click(cx.listener(|this, _, _, cx| this.show(None, cx))),
                )
        });
        row()
            .h(u(46.))
            .flex_none()
            .px(u(14.))
            .gap(u(10.))
            .overflow_hidden()
            .border_b_1()
            .border_color(c(look.edge))
            .child(
                div()
                    .w(u(260.))
                    .child(Input::new(&self.filter).small().cleanable(true)),
            )
            .map(|bar| match subject {
                Some(subject) => bar.child(subject),
                None => bar.child(
                    row()
                        .flex_none()
                        .gap(u(2.))
                        .child(choice("every-branch", t("All branches"), true))
                        .child(choice("one-branch", t("This branch"), false)),
                ),
            })
    }

    fn render_line(&self, at: usize, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let shown = &self.shown[at];
        let commit = &shown.commit;
        let is_selected = self.selected.as_ref() == Some(&commit.id);
        let is_current = self.git.read(cx).picture().status.commit.as_ref() == Some(&commit.id);
        let hover = c(look.hover);
        let when = time(commit.when);
        let day = day(when);
        let date = if day == t("Today") { clock(when) } else { day };
        let (this, menu_of) = (cx.entity(), commit.clone());
        row()
            .id(("commit", at))
            .role(Role::ListItem)
            .aria_label(commit.subject.clone())
            .h(u(LINE))
            .w_full()
            .ps(u(10.))
            .pe(u(14.))
            .gap(u(10.))
            .overflow_hidden()
            .when(is_selected, |line| line.bg(c(look.pick)))
            .when(!is_selected, |line| {
                line.hover(move |style| style.bg(hover))
            })
            .children(shown.drawn.clone().map(|drawn| {
                div()
                    .w(u(width))
                    .h_full()
                    .flex_none()
                    .overflow_hidden()
                    .child(lines::lines(drawn, is_current))
            }))
            .when(!commit.names.is_empty(), |line| {
                let names = row().gap(u(6.)).children(names(&commit.names, cx));
                line.child(names.min_w_0().overflow_hidden())
            })
            .child(
                text(commit.subject.clone(), 13., look.fg)
                    .flex_1()
                    .min_w(u(80.))
                    .truncate(),
            )
            .when(self.width >= NARROW, |line| {
                line.child(
                    text(commit.author.clone(), 12., look.muted)
                        .w(u(120.))
                        .flex_none()
                        .truncate(),
                )
            })
            .child(
                text(date, 12., look.muted)
                    .w(u(110.))
                    .flex_none()
                    .truncate(),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.select(at, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| this.select(at, cx)),
            )
            .context_menu(move |menu, _, cx| Self::menu(&this, &menu_of, menu, cx))
            .into_any_element()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let note = |words: String| {
            div()
                .p(u(28.))
                .child(paragraph(words, 13., look(cx).muted))
                .into_any_element()
        };
        if let Some(problem) = &self.problem {
            return note(t!("The commits can't be read: {problem}", problem));
        }
        if self.shown.is_empty() {
            let is_filtered = !self.wanted(cx).words.is_empty();
            return note(match (self.was_read, is_filtered, &self.subject) {
                (false, ..) => String::new(),
                (_, true, _) => t("No commit has this in its message, author or id.").into(),
                (_, _, Some(_)) => t("This file isn't in a commit yet.").into(),
                _ => t("There are no commits yet.").into(),
            });
        }
        let drawn = self.shown.iter().filter_map(|it| it.drawn.as_ref());
        let width = lines::width(drawn.map(Row::width));
        uniform_list(
            "commits",
            self.shown.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| {
                if this.has_more && this.reading.is_none() && range.end + 50 > this.shown.len() {
                    this.read_more(cx);
                }
                range.map(|at| this.render_line(at, width, cx)).collect()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .into_any_element()
    }
}

/// A moment as Git counts them.
pub fn time(seconds: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds.try_into().unwrap_or(0))
}

/// The branches and tags at a commit.
fn names(names: &[Name], cx: &App) -> Vec<AnyElement> {
    let look = look(cx);
    let name = |name: &Name| {
        let (sign, color, hinted) = match name.kind {
            NameKind::Current => ("check", look.accent, t("The current branch")),
            NameKind::Here => ("check", look.accent, t("Checked out without a branch")),
            NameKind::Branch => ("git-branch", look.soft, t("A branch on this computer")),
            NameKind::Remote => ("cloud-upload", look.muted, t("A branch on the server")),
            NameKind::Tag => ("tag", look.warn, t("A tag")),
        };
        row()
            .id(SharedString::from(format!(
                "{:?} {}",
                name.kind, name.words
            )))
            .h(u(20.))
            .px(u(6.))
            .gap(u(4.))
            .max_w(u(180.))
            .flex_none()
            .rounded(u(5.))
            .bg(c(color).opacity(0.13))
            .tooltip(hint(format!("{hinted}: {}", name.words)))
            .child(icon(sign, 11., color))
            .child(text(name.words.clone(), 11.5, color).min_w_0().truncate())
            .into_any_element()
    };
    names.iter().map(name).collect()
}

impl Render for Commits {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width) / zoom(cx);
                this.update(cx, |this, cx| {
                    if this.width != width {
                        this.width = width;
                        cx.notify();
                    }
                });
            },
            |_, (), _, _| {},
        );
        let is_wide = self.width >= WIDE;
        let list = div()
            .id("commit-list")
            .role(Role::List)
            .aria_label(t("Commits"))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.render_list(cx));
        column()
            .relative()
            .size_full()
            .child(measure.absolute().size_full())
            .child(self.render_bar(cx))
            .child(
                div()
                    .flex()
                    .when(!is_wide, |place| place.flex_col())
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .children(self.render_details(cx)),
            )
    }
}
