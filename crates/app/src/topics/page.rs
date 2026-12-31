//! One pull request or issue: what was said, the changed files with remarks on
//! their lines, and the checks. This file has what is known and what can be done.
//! `talk.rs` and `files.rs` show it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use clover_github::keeper::Keeper;
use clover_github::topics::{
    Changed, Id, Kind, Merging, Outcome, Page, Remark, Rights, Side, State, Verdict, Way,
};
use clover_github::web::{Key, Problem, Server};
use clover_words::{plural, t};
use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{prelude::*, *};

use super::files::readable;
use super::{address, is_signed_in};
use crate::ask::failed;
use crate::github::GitHub;
use crate::look::{c, look, u};
use crate::sides::Sides;
use crate::widgets::medium;
use crate::widgets::{
    Reachable, column, icon, icon_button, main_button, paragraph, quiet_button, row, text,
};

/// While checks run, the page is read again after this time.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// GitHub mostly knows after a moment whether something can be merged.
const FIND_OUT: Duration = Duration::from_secs(3);

pub enum PageEvent {
    /// The person did something that also changes the lists.
    Changed,
    /// Gets the branch of a pull request, to try it here.
    Visit,
    Merge,
    SignIn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Talk,
    Files,
    Checks,
}

/// A remark that wasn't sent yet.
pub(super) struct Draft {
    pub number: usize,
    /// Its text is in `field` while someone writes.
    pub remark: Remark,
    pub field: Entity<TextareaState>,
    /// It waits for the end of the review.
    pub is_kept: bool,
}

/// The changed files, once someone looked at them.
pub(super) struct Files {
    pub all: Vec<Changed>,
    pub has_more: bool,
    pub shown: Entity<DiffState>,
    /// The commit that they belong to.
    pub commit: String,
}

pub struct TopicPage {
    pub id: Id,
    pub kind: Kind,
    pub(super) github: Entity<GitHub>,
    pub(super) page: Option<Arc<Page>>,
    pub(super) rights: Rights,
    pub(super) section: Section,
    pub(super) files: Option<Files>,
    pub(super) list: ListState,
    pub(super) comment: Entity<TextareaState>,
    /// Answers that someone writes, by the first comment of the thread.
    pub(super) answers: HashMap<u64, Entity<TextareaState>>,
    pub(super) drafts: Vec<Draft>,
    /// Solved threads that someone opened anyway.
    pub(super) unfolded: HashSet<u64>,
    /// The place in the files to show once they are there.
    pub(super) sought: Option<(String, Option<(Side, u64)>)>,
    /// What GitHub is asked to do at the moment.
    pub(super) busy: Option<&'static str>,
    number: usize,
    problem: Option<String>,
    reading: Option<Task<()>>,
    reading_files: Option<Task<()>>,
    later: Option<Task<()>>,
    /// Someone saw the page since it was read.
    was_seen: bool,
    /// It should have been read again, but nobody looked.
    is_late: bool,
    _events: Subscription,
}

impl EventEmitter<PageEvent> for TopicPage {}

impl TopicPage {
    pub fn new(
        id: Id,
        kind: Kind,
        github: Entity<GitHub>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let comment = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 14)
                .placeholder(t("What do you think? Markdown works here."))
        });
        let mut is_in = is_signed_in(&github, cx);
        let events = cx.observe(&github, move |this: &mut Self, github, cx| {
            let is_now = is_signed_in(&github, cx);
            if std::mem::replace(&mut is_in, is_now) != is_now {
                this.read(cx);
            }
        });
        let mut this = Self {
            id,
            kind,
            github,
            page: None,
            rights: Rights::default(),
            section: Section::Talk,
            files: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            comment,
            answers: HashMap::new(),
            drafts: Vec::new(),
            unfolded: HashSet::new(),
            sought: None,
            busy: None,
            number: 0,
            problem: None,
            reading: None,
            reading_files: None,
            later: None,
            was_seen: false,
            is_late: false,
            _events: events,
        };
        this.read(cx);
        this
    }

    pub fn name(&self) -> String {
        match &self.page {
            Some(page) => format!("#{} {}", self.id.number, page.topic.title),
            None => format!("#{}", self.id.number),
        }
    }

    pub fn state(&self) -> State {
        let page = self.page.as_ref();
        page.map_or(State::Open, |page| page.topic.state)
    }

    pub fn page(&self) -> Option<&Arc<Page>> {
        self.page.as_ref()
    }

    pub fn rights(&self) -> &Rights {
        &self.rights
    }

    /// Something that someone wrote here would be lost.
    pub fn has_words(&self, cx: &App) -> bool {
        let has = |field: &Entity<TextareaState>| !field.read(cx).value().trim().is_empty();
        has(&self.comment)
            || self.answers.values().any(has)
            || self.drafts.iter().any(|draft| has(&draft.field))
    }

    pub(super) fn is_mine(&self, cx: &App) -> bool {
        let me = self.github.read(cx).account().map(|me| me.login.clone());
        let page = self.page.as_ref();
        page.is_some_and(|page| Some(&page.topic.author) == me.as_ref())
    }

    /// Reads everything again. What is on the screen stays until then.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let work = self.github.update(cx, |github, cx| {
            github.look(
                move |server, key| {
                    let page = server.page(&id, key)?;
                    let rights = server.rights(&id.repository, key)?;
                    Ok((page, rights))
                },
                cx,
            )
        });
        self.later = None;
        self.reading = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                match found {
                    Ok((page, rights)) => {
                        this.problem = None;
                        this.rights = rights;
                        this.take(page, cx);
                    }
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn take(&mut self, page: Page, cx: &mut Context<Self>) {
        self.kind = page.topic.kind;
        let is_unfinished = |page: &Page| {
            page.checks
                .iter()
                .any(|check| check.outcome == Outcome::Running)
        };
        let is_open = page.topic.state.is_open();
        let pull = page.pull.as_ref();
        if is_open && pull.is_some_and(|pull| pull.merging == Merging::Unknown) {
            self.look_later(FIND_OUT, cx);
        } else if is_open && is_unfinished(&page) {
            self.look_later(LOOK_AGAIN, cx);
        }
        let commit = pull.map(|pull| pull.from.commit.clone());
        let is_other = |files: &Files| Some(&files.commit) != commit.as_ref();
        if self.files.as_ref().is_some_and(is_other) {
            self.read_files(cx);
        }
        self.page = Some(Arc::new(page));
        self.was_seen = false;
        let count = self.count_parts();
        if self.list.item_count() == count {
            self.list.remeasure();
        } else {
            let known = self.list.logical_scroll_top();
            self.list.reset(count);
            self.list.scroll_to(known);
        }
    }

    /// Only asks again if someone looks at the page.
    fn look_later(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.later = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.was_seen {
                    this.read(cx);
                } else {
                    this.is_late = true;
                }
            });
        }));
    }

    pub(super) fn open_section(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        if section == Section::Files && self.files.is_none() && self.reading_files.is_none() {
            self.read_files(cx);
        }
        cx.notify();
    }

    fn read_files(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let work = self.github.update(cx, |github, cx| {
            github.look(
                move |server, key| {
                    // Someone can push at any time, so the commit is read beside them.
                    let commit = server.last_commit(&id, key)?;
                    let (all, has_more) = server.changed_files(&id, key)?;
                    let shown: Vec<_> = all.iter().map(readable).collect();
                    Ok((commit, all, has_more, shown))
                },
                cx,
            )
        });
        self.reading_files = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading_files = None;
                match found {
                    Ok((commit, all, has_more, shown)) => {
                        this.take_files(commit, all, has_more, shown, cx);
                    }
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn take_files(
        &mut self,
        commit: String,
        all: Vec<Changed>,
        has_more: bool,
        files: Vec<DiffFile>,
        cx: &mut Context<Self>,
    ) {
        let shown = match &self.files {
            // The same view keeps its place.
            Some(known) => {
                let shown = known.shown.clone();
                shown.update(cx, |shown, cx| shown.set_files(files, cx));
                shown
            }
            None => cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Unified)),
        };
        self.files = Some(Files {
            all,
            has_more,
            shown,
            commit,
        });
        if let Some((path, line)) = self.sought.take() {
            self.scroll_to(&path, line, cx);
        }
    }

    /// Asks GitHub to change something, and reads the page again after.
    pub(super) fn act(
        &mut self,
        words: &'static str,
        act: impl FnOnce(&Server, &Key, &Id) -> Result<(), Problem> + Send + 'static,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let id = self.id.clone();
        let work = self.github.update(cx, |github, cx| {
            github.ask(
                move |keeper: &Keeper| act(&keeper.server, &keeper.key()?, &id),
                cx,
            )
        });
        self.busy = Some(words);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match result {
                    Ok(()) => {
                        then(this, window, cx);
                        this.read(cx);
                        cx.emit(PageEvent::Changed);
                    }
                    // What was written is still there.
                    Err(problem) => failed(problem.to_string(), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn send_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.comment.read(cx).value().trim().to_owned();
        if words.is_empty() {
            return;
        }
        self.act(
            t("Sending your comment"),
            move |server, key, id| server.comment(id, &words, key),
            |this, window, cx| {
                this.empty_comment(window, cx);
                this.list.scroll_to_end();
            },
            window,
            cx,
        );
    }

    fn empty_comment(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.comment
            .update(cx, |field, cx| field.set_value("", window, cx));
    }

    /// Sends the kept remarks, a verdict and what is in the field for comments.
    pub(super) fn send_review(
        &mut self,
        verdict: Verdict,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = self.comment.read(cx).value().trim().to_owned();
        let remarks: Vec<_> = self.kept().map(|draft| draft.remark.clone()).collect();
        if words.is_empty() && verdict == Verdict::AskForChanges && remarks.is_empty() {
            return failed(t("Say what should change first."), window, cx);
        }
        // The remarks belong to the lines of the files that are shown.
        let files = self.files.as_ref().filter(|_| !remarks.is_empty());
        let newest = self.page.as_ref().and_then(|page| page.pull.as_ref());
        let commit = files.map(|files| files.commit.clone());
        let Some(commit) = commit.or(newest.map(|pull| pull.from.commit.clone())) else {
            return;
        };
        self.act(
            t("Sending your review"),
            move |server, key, id| server.review(id, &commit, verdict, &words, &remarks, key),
            |this, window, cx| {
                this.empty_comment(window, cx);
                this.drafts.retain(|draft| !draft.is_kept);
                this.section = Section::Talk;
                this.list.scroll_to_end();
            },
            window,
            cx,
        );
    }

    pub(super) fn kept(&self) -> impl Iterator<Item = &Draft> {
        self.drafts.iter().filter(|draft| draft.is_kept)
    }

    /// Opens a field for a remark on lines.
    pub(super) fn begin_remark(
        &mut self,
        remark: Remark,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = |remark: &Remark| (remark.path.clone(), remark.side, remark.line);
        let known = self
            .drafts
            .iter()
            .find(|draft| !draft.is_kept && place(&draft.remark) == place(&remark));
        let field = if let Some(draft) = known {
            draft.field.clone()
        } else {
            let text = remark.text.clone();
            let field = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 12)
                    .default_value(text)
                    .placeholder(t("What about this line?"))
            });
            self.number += 1;
            self.drafts.push(Draft {
                number: self.number,
                remark,
                field: field.clone(),
                is_kept: false,
            });
            field
        };
        window.defer(cx, move |window, cx| {
            field.update(cx, |field, cx| field.focus(window, cx));
        });
        cx.notify();
    }

    /// Keeps a remark for the review.
    pub(super) fn keep_remark(&mut self, number: usize, cx: &mut Context<Self>) {
        let Some(draft) = self.drafts.iter_mut().find(|it| it.number == number) else {
            return;
        };
        let words = draft.field.read(cx).value().trim().to_owned();
        if !words.is_empty() {
            draft.remark.text = words;
            draft.is_kept = true;
            cx.notify();
        }
    }

    pub(super) fn change_remark(
        &mut self,
        number: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = self.drafts.iter_mut().find(|it| it.number == number) {
            draft.is_kept = false;
            let field = draft.field.clone();
            window.defer(cx, move |window, cx| {
                field.update(cx, |field, cx| field.focus(window, cx));
            });
            cx.notify();
        }
    }

    pub(super) fn drop_remark(&mut self, number: usize, cx: &mut Context<Self>) {
        self.drafts.retain(|draft| draft.number != number);
        cx.notify();
    }

    pub(super) fn begin_answer(&mut self, first: u64, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.answers.entry(first).or_insert_with(|| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 12)
                    .placeholder(t("Your answer"))
            })
        });
        let field = field.clone();
        window.defer(cx, move |window, cx| {
            field.update(cx, |field, cx| field.focus(window, cx));
        });
        cx.notify();
    }

    pub(super) fn send_answer(&mut self, first: u64, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.answers.get(&first);
        let words = field.map(|field| field.read(cx).value().trim().to_owned());
        let Some(words) = words.filter(|words| !words.is_empty()) else {
            return;
        };
        self.act(
            t("Sending your answer"),
            move |server, key, id| server.answer(id, first, &words, key),
            move |this, _, _| {
                this.answers.remove(&first);
            },
            window,
            cx,
        );
    }

    pub(super) fn set_solved(
        &mut self,
        first: u64,
        node: String,
        is_solved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(
            t("Asking GitHub"),
            move |server, key, _| server.set_solved(&node, is_solved, key),
            move |this, _, _| {
                this.unfolded.remove(&first);
            },
            window,
            cx,
        );
    }

    /// Closes the topic or opens it again. A comment in the field goes first.
    pub(super) fn set_open(
        &mut self,
        is_open: bool,
        is_done: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = self.comment.read(cx).value().trim().to_owned();
        let kind = self.kind;
        self.act(
            t("Asking GitHub"),
            move |server, key, id| {
                if !words.is_empty() {
                    server.comment(id, &words, key)?;
                }
                server.set_open(id, kind, is_open, is_done, key)
            },
            Self::empty_after,
            window,
            cx,
        );
    }

    fn empty_after(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.empty_comment(window, cx);
    }

    fn is_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pull = self.page.as_ref().and_then(|page| page.pull.as_ref());
        if let Some(node) = pull.map(|pull| pull.node.clone()) {
            self.act(
                t("Asking GitHub"),
                move |server, key, _| server.is_ready(&node, key),
                |_, _, _| {},
                window,
                cx,
            );
        }
    }

    pub fn merge(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        let pull = self.page.as_ref().and_then(|page| page.pull.as_ref());
        if let Some(commit) = pull.map(|pull| pull.from.commit.clone()) {
            self.act(
                t("Merging"),
                move |server, key, id| server.merge(id, &commit, way, key),
                |_, _, _| {},
                window,
                cx,
            );
        }
    }

    fn delete_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pull = self.page.as_ref().and_then(|page| page.pull.as_ref());
        if let Some(branch) = pull.map(|pull| pull.from.branch.clone()) {
            self.act(
                t("Deleting the branch"),
                move |server, key, id| server.delete_branch(&id.repository, &branch, key),
                |_, _, _| {},
                window,
                cx,
            );
        }
    }

    fn render_head(&self, page: &Page, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let topic = &page.topic;
        let color = super::color_of(topic.state, &look);
        let state = row()
            .h(u(24.))
            .px(u(10.))
            .gap(u(6.))
            .flex_none()
            .rounded_full()
            .bg(c(color).opacity(0.15))
            .child(super::sign(topic.kind, topic.state, 13., &look))
            .child(text(topic.state.words(), 12.5, color).font_weight(FontWeight::SEMIBOLD));
        let about = match &page.pull {
            Some(pull) => {
                let commits = plural(
                    pull.commits as usize,
                    "{count} commit",
                    "{count} commits",
                    &[],
                );
                let from = match &pull.from.repository {
                    Some(place) if pull.is_from_a_copy() => {
                        format!("{place}: {}", pull.from.branch)
                    }
                    _ => pull.from.branch.clone(),
                };
                let branch = |name: String| {
                    row()
                        .h(u(22.))
                        .px(u(7.))
                        .min_w_0()
                        .rounded(u(5.))
                        .bg(c(look.field))
                        .child(
                            text(name, 12., look.soft)
                                .font(look.code_font.clone())
                                .truncate(),
                        )
                };
                row()
                    .min_w_0()
                    .flex_wrap()
                    .gap(u(7.))
                    .child(text(
                        t!("{author} · {commits} from", author = topic.author, commits),
                        12.5,
                        look.muted,
                    ))
                    .child(branch(from))
                    .child(text("into", 12.5, look.muted))
                    .child(branch(pull.into.branch.clone()))
            }
            None => row().child(text(
                format!("{} · {}", topic.author, super::moment(topic.opened)),
                12.5,
                look.muted,
            )),
        };
        let page_there = address(
            &self.github,
            topic.kind,
            &self.id.repository,
            topic.number,
            cx,
        );
        column()
            .flex_none()
            .px(u(20.))
            .pt(u(16.))
            .pb(u(12.))
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(u(12.))
                    .child(
                        paragraph(topic.title.clone(), 19., look.fg)
                            .line_height(relative(1.3))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        icon_button("read-again", "refresh-cw", t("Read it again"), cx)
                            .on_click(cx.listener(|this, _, _, cx| this.read(cx))),
                    )
                    .child(
                        icon_button("on-github", "external-link", t("Show it on GitHub"), cx)
                            .on_click(move |_, _, cx| cx.open_url(&page_there)),
                    ),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(u(10.))
                    .child(state)
                    .child(text(format!("#{}", topic.number), 13., look.muted))
                    .child(about)
                    .children(topic.labels.iter().map(|it| super::label(it, &look))),
            )
            .children(self.render_merging(page, cx))
    }

    /// Whether a pull request can be merged, with the buttons for it.
    fn render_merging(&self, page: &Page, cx: &mut Context<Self>) -> Option<Div> {
        let look = look(cx).clone();
        let pull = page.pull.as_ref()?;
        let state = page.topic.state;
        let is_in = is_signed_in(&self.github, cx);
        let may = is_in && self.rights.may_write;
        let bad = page.checks.iter().filter(|it| it.outcome == Outcome::Bad);
        let (bad, running) = (
            bad.count(),
            page.checks
                .iter()
                .filter(|it| it.outcome == Outcome::Running)
                .count(),
        );
        let checks = |ready: &'static str| match (bad, running) {
            (0, 0) => ready.to_owned(),
            (0, count) => plural(
                count,
                "{count} check still runs.",
                "{count} checks still run.",
                &[],
            ),
            (count, _) => plural(
                count,
                "{count} check failed.",
                "{count} checks failed.",
                &[],
            ),
        };
        let (sign, color, words) = match (state, pull.merging) {
            (State::Merged, _) => return self.render_leftover(page, may, cx),
            (state, _) if !state.is_open() => return None,
            (State::Draft, _) => (
                "pencil",
                look.muted,
                t("It is a draft, so nobody can merge it yet.").to_owned(),
            ),
            (_, Merging::Conflicts) => (
                "triangle-alert",
                look.warn,
                t!(
                    "It has conflicts with {branch}. Open its branch here and merge {branch} into it to solve them.",
                    branch = pull.into.branch
                ),
            ),
            (_, Merging::Unknown) => (
                "clock",
                look.muted,
                t("GitHub is finding out whether it can be merged…").into(),
            ),
            (_, Merging::Blocked) => (
                "lock",
                look.warn,
                checks(t(
                    "The rules of the repository want something first, such as a review.",
                )),
            ),
            (_, Merging::Behind) => (
                "git-merge",
                look.warn,
                t!(
                    "It needs the newest commits of {branch} first.",
                    branch = pull.into.branch
                ),
            ),
            (_, Merging::Unsure | Merging::Ready) if bad > 0 => {
                ("circle-x", look.bad, checks(t("It can be merged.")))
            }
            (_, Merging::Unsure | Merging::Ready) if running > 0 => {
                ("clock", look.warn, checks(t("It can be merged.")))
            }
            _ => ("circle-check", look.accent, t("It can be merged.").into()),
        };
        let can = matches!(
            pull.merging,
            Merging::Ready | Merging::Unsure | Merging::Blocked
        );

        let buttons = row()
            .flex_none()
            .gap(u(8.))
            .child(
                quiet_button("visit", "git-branch", t("Open its branch here"), cx)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(PageEvent::Visit))),
            )
            .when(
                state == State::Draft && is_in && (may || self.is_mine(cx)),
                |line| {
                    line.child(
                        main_button("ready", "", t("It is ready"), cx)
                            .on_click(cx.listener(|this, _, window, cx| this.is_ready(window, cx))),
                    )
                },
            )
            .when(state == State::Open && may && can, |line| {
                line.child(
                    main_button("merge", "git-merge", t("Merge…"), cx)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(PageEvent::Merge))),
                )
            });
        Some(self.render_note(sign, color, words, cx).child(buttons))
    }

    fn render_note(
        &self,
        sign: &'static str,
        color: clover_settings::themes::Color,
        words: String,
        cx: &App,
    ) -> Div {
        let look = look(cx);
        row()
            .flex_wrap()
            .gap(u(10.))
            .px(u(12.))
            .py(u(8.))
            .rounded(u(9.))
            .bg(c(color).opacity(0.09))
            .child(icon(sign, 15., color))
            .child(paragraph(words, 13., look.soft).flex_1().min_w(u(160.)))
    }

    /// After merging, only the branch is left.
    fn render_leftover(&self, page: &Page, may: bool, cx: &mut Context<Self>) -> Option<Div> {
        let pull = page.pull.as_ref()?;
        let is_main = pull.from.branch == self.rights.main_branch;
        if !may || !pull.left_a_branch || is_main {
            return None;
        }
        let color = look(cx).keyword;
        let words = t!(
            "It is merged, so {branch} isn't needed anymore.",
            branch = pull.from.branch
        );
        Some(
            self.render_note("git-merge", color, words, cx).child(
                quiet_button("delete-branch", "trash", t("Delete the branch"), cx)
                    .on_click(cx.listener(|this, _, window, cx| this.delete_branch(window, cx))),
            ),
        )
    }

    fn render_sections(&self, page: &Page, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let said = page.comments.len() + page.threads.len();
        let files = page.pull.as_ref().map(|pull| pull.files);
        let bad = page.checks.iter().any(|it| it.outcome == Outcome::Bad);
        let running = page.checks.iter().any(|it| it.outcome == Outcome::Running);
        let (sign, color) = match (bad, running) {
            (true, _) => ("circle-x", look.bad),
            (_, true) => ("clock", look.warn),
            _ => ("circle-check", look.accent),
        };
        let mut sections = vec![(Section::Talk, t("Conversation"), said.to_string())];
        if let Some(files) = files {
            sections.push((Section::Files, t("Files"), files.to_string()));
            sections.push((Section::Checks, t("Checks"), page.checks.len().to_string()));
        }
        let sections = sections.into_iter().map(|(section, words, count)| {
            let is_on = self.section == section;
            let hover = c(look.hover);
            let shows_sign = section == Section::Checks && !page.checks.is_empty();
            row()
                .id(words)
                .role(Role::Tab)
                .reachable(cx)
                .aria_label(words)
                .h(u(34.))
                .px(u(12.))
                .gap(u(7.))
                .rounded_t(u(7.))
                .border_b_2()
                .border_color(c(if is_on { look.accent } else { look.bg }))
                .hover(move |style| style.bg(hover))
                .children(shows_sign.then(|| icon(sign, 14., color)))
                .child(
                    text(words, 13., if is_on { look.fg } else { look.muted })
                        .font_weight(medium()),
                )
                .child(text(count, 12., look.muted))
                .on_click(cx.listener(move |this, _, _, cx| this.open_section(section, cx)))
        });
        let sections: Vec<_> = sections.collect();
        let changed = page.pull.as_ref().map(|pull| {
            let count = |sign: char, count: u64, color| {
                text(format!("{sign}{count}"), 12., color).font(look.code_font.clone())
            };
            row()
                .gap(u(8.))
                .child(count('+', pull.added, look.accent))
                .child(count('−', pull.removed, look.bad))
        });
        row()
            .flex_none()
            .px(u(12.))
            .gap(u(4.))
            .border_b_1()
            .border_color(c(look.edge))
            .children(sections)
            .child(div().flex_1())
            .children(
                self.busy
                    .map(|words| text(format!("{words}…"), 12.5, look.muted)),
            )
            .children(changed)
            .pe(u(20.))
    }
}

impl Render for TopicPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        self.was_seen = true;
        if std::mem::take(&mut self.is_late) {
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, Self::read));
        }
        let problem = self.problem.clone().map(|problem| {
            div()
                .flex_none()
                .px(u(20.))
                .py(u(12.))
                .child(paragraph(problem, 13., look.bad))
        });
        let Some(page) = self.page.clone() else {
            let is_out = !is_signed_in(&self.github, cx);
            let waiting = problem.is_none().then(|| {
                div()
                    .p(u(28.))
                    .child(text(t("Asking GitHub…"), 13.5, look.muted))
            });
            let sign_in = (problem.is_some() && is_out).then(|| {
                let button = quiet_button("sign-in", "folder-git-2", t("Sign in to GitHub"), cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PageEvent::SignIn)));
                row().px(u(20.)).child(button)
            });
            return column()
                .size_full()
                .children(problem)
                .children(waiting)
                .children(sign_in);
        };
        let content = match self.section {
            Section::Talk => self.render_talk(cx),
            Section::Files => self.render_files(cx),
            Section::Checks => self.render_checks(&page, cx),
        };
        column()
            .size_full()
            .child(self.render_head(&page, cx))
            .children(problem)
            .child(self.render_sections(&page, cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}
