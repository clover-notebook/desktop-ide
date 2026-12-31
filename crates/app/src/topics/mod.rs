//! The pull requests and issues of the open project on GitHub. A click opens one
//! in a tab of its own (`page.rs`).

mod files;
pub mod forms;
pub mod page;
mod talk;

use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use clover_github::topics::{Filter, Id, Kind, Label, PAGE, State, Topic, Which};
use clover_github::web::Problem;
use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{prelude::*, *};

use crate::commits::time;
use crate::git::{self, Git};
use crate::github::{self, GitHub};
use crate::history_panel::{clock, day};
use crate::look::{Look, c, look, u, zoom};
use crate::widgets::medium;
use crate::widgets::menu_item;
use crate::widgets::{
    Reachable, column, icon, icon_button, main_button, paragraph, quiet_button, row, text,
};

const LINE: f32 = 52.;
/// With less room than this, the labels are only on the page of a topic.
const WIDE: f32 = 700.;
/// The search begins after this pause in typing.
const WAIT: Duration = Duration::from_millis(400);

pub enum TopicsEvent {
    Open(Id, Kind),
    New(Kind, String),
    /// The person has to sign in for what they want.
    SignIn,
    Trust(PathBuf),
}

pub struct Topics {
    github: Entity<GitHub>,
    git: Entity<Git>,
    focus: FocusHandle,
    kind: Kind,
    which: Which,
    filter: Entity<InputState>,
    /// The repository of the open project at GitHub.
    own: Option<String>,
    /// The one that it was copied from. People mostly send their changes there.
    origin: Option<String>,
    shows_own: bool,
    found: Vec<Topic>,
    has_more: bool,
    was_read: bool,
    problem: Option<String>,
    selected: usize,
    reading: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    width: f32,
    _events: [Subscription; 3],
}

impl EventEmitter<TopicsEvent> for Topics {}

impl Focusable for Topics {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Topics {
    pub fn new(
        kind: Kind,
        github: Entity<GitHub>,
        git: Entity<Git>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("Words, a number, or label:bug")));
        let mut is_in = is_signed_in(&github, cx);
        let events = [
            cx.subscribe(&filter, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read(WAIT, cx);
                }
            }),
            cx.observe(&git, |this, _, cx| this.look_at_project(cx)),
            cx.observe(&github, move |this, github, cx| {
                let is_now = is_signed_in(&github, cx);
                if std::mem::replace(&mut is_in, is_now) != is_now {
                    this.start_again(cx);
                }
            }),
        ];
        let mut this = Self {
            github,
            git,
            focus: cx.focus_handle().tab_stop(true),
            kind,
            which: Which::Open,
            filter,
            own: None,
            origin: None,
            shows_own: false,
            found: Vec::new(),
            has_more: false,
            was_read: false,
            problem: None,
            selected: 0,
            reading: None,
            scroll: UniformListScrollHandle::new(),
            width: f32::MAX,
            _events: events,
        };
        this.look_at_project(cx);
        this
    }

    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Pull => t("Pull requests"),
            Kind::Issue => t("Issues"),
        }
    }

    pub fn icon(&self) -> &'static str {
        match self.kind {
            Kind::Pull => "git-pull-request",
            Kind::Issue => "circle-dot",
        }
    }

    pub fn show(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if self.kind != kind {
            self.kind = kind;
            self.start_again(cx);
        } else {
            self.read(Duration::ZERO, cx);
        }
    }

    /// Something on GitHub changed because of this person.
    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        self.read(Duration::ZERO, cx);
    }

    /// The repository whose topics are listed.
    pub fn repository(&self) -> Option<&String> {
        let origin = self.origin.as_ref().filter(|_| !self.shows_own);
        origin.or(self.own.as_ref())
    }

    fn look_at_project(&mut self, cx: &mut Context<Self>) {
        let own = own_repository(&self.git, &self.github, cx);
        if self.own != own {
            self.own = own;
            self.origin = None;
            self.start_again(cx);
        }
    }

    fn start_again(&mut self, cx: &mut Context<Self>) {
        self.found.clear();
        self.was_read = false;
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.read(Duration::ZERO, cx);
        cx.notify();
    }

    fn wanted(&self, cx: &App) -> Filter {
        Filter {
            kind: self.kind,
            which: self.which,
            words: self.filter.read(cx).value().trim().to_owned(),
        }
    }

    fn read(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let Some(own) = self.own.clone() else {
            self.reading = None;
            return;
        };
        let (known, shows_own) = (self.origin.clone(), self.shows_own);
        let wanted = self.wanted(cx);
        self.problem = None;
        self.reading = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(work) = this.update(cx, |this, cx| {
                this.github.update(cx, |github, cx| {
                    github.look(
                        move |server, key| {
                            let origin = match known {
                                Some(origin) => Some(origin),
                                None => server.rights(&own, key)?.origin,
                            };
                            let place = origin.as_ref().filter(|_| !shows_own).unwrap_or(&own);
                            let found = server.topics(place, &wanted, 1, key)?;
                            Ok((origin, found))
                        },
                        cx,
                    )
                })
            }) else {
                return;
            };
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                this.was_read = true;
                match found {
                    Ok((origin, found)) => {
                        this.origin = origin;
                        this.has_more = found.len() == PAGE;
                        this.found = found;
                        this.selected = this.selected.min(this.found.len().saturating_sub(1));
                    }
                    Err(problem) => this.fail(&problem),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn fail(&mut self, problem: &Problem) {
        self.found.clear();
        self.has_more = false;
        self.problem = Some(problem.to_string());
    }

    fn read_more(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.repository().cloned() else {
            return;
        };
        let wanted = self.wanted(cx);
        let page = self.found.len() / PAGE + 1;
        let work = self.github.update(cx, |github, cx| {
            github.look(
                move |server, key| server.topics(&place, &wanted, page, key),
                cx,
            )
        });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                match found {
                    Ok(found) => {
                        this.has_more = found.len() == PAGE;
                        // One that changed meanwhile can come twice.
                        for topic in found {
                            if this.found.iter().all(|known| known.number != topic.number) {
                                this.found.push(topic);
                            }
                        }
                    }
                    Err(problem) => {
                        eprintln!("More topics can't be read: {problem}");
                        this.has_more = false;
                    }
                }
                cx.notify();
            });
        }));
    }

    fn open(&mut self, at: usize, cx: &mut Context<Self>) {
        let (Some(repository), Some(topic)) = (self.repository().cloned(), self.found.get(at))
        else {
            return;
        };
        let (number, kind) = (topic.number, topic.kind);
        self.selected = at;
        cx.emit(TopicsEvent::Open(Id { repository, number }, kind));
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.found.len().saturating_sub(1);
        self.selected = match event.keystroke.key.as_str() {
            "down" => self.selected + 1,
            "up" => self.selected.saturating_sub(1),
            "pagedown" => self.selected + 10,
            "pageup" => self.selected.saturating_sub(10),
            "home" => 0,
            "end" => last,
            "enter" => return self.open(self.selected, cx),
            _ => return,
        }
        .min(last);
        cx.stop_propagation();
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let is_in = is_signed_in(&self.github, cx);
        let kinds = [(Kind::Pull, t("Pull requests")), (Kind::Issue, t("Issues"))];
        let kinds = kinds.map(|(kind, words)| {
            choice(words, self.kind == kind, cx).on_click(cx.listener(move |this, _, _, cx| {
                this.show(kind, cx);
            }))
        });
        let for_me = match self.kind {
            Kind::Pull => t("To review"),
            Kind::Issue => t("For me"),
        };
        let mut which = vec![(Which::Open, t("Open")), (Which::Closed, t("Closed"))];
        if is_in {
            which.extend([(Which::Mine, t("Mine")), (Which::ForMe, for_me)]);
        }
        let which = which.into_iter().map(|(which, words)| {
            choice(words, self.which == which, cx).on_click(cx.listener(move |this, _, _, cx| {
                if this.which != which {
                    this.which = which;
                    this.start_again(cx);
                }
            }))
        });
        let which: Vec<_> = which.collect();
        let new = match self.kind {
            Kind::Pull => t("New pull request"),
            Kind::Issue => t("New issue"),
        };
        row()
            .flex_none()
            .flex_wrap()
            .px(u(14.))
            .py(u(8.))
            .gap(u(10.))
            .border_b_1()
            .border_color(c(look.edge))
            .child(row().flex_none().gap(u(2.)).children(kinds))
            .child(div().w(px(1.)).h(u(18.)).bg(c(look.line)))
            .child(row().flex_none().gap(u(2.)).children(which))
            .child(
                div()
                    .flex_1()
                    .min_w(u(150.))
                    .max_w(u(300.))
                    .child(Input::new(&self.filter).small().cleanable(true)),
            )
            .child(div().flex_1())
            .child(
                icon_button("read-again", "refresh-cw", t("Read the list again"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.look_again(cx))),
            )
            .child(
                main_button("new-topic", "plus", new, cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(repository) = this.repository().cloned() {
                            cx.emit(TopicsEvent::New(this.kind, repository));
                        }
                    },
                )),
            )
    }

    /// Whose list it is, for a copy of another repository.
    fn render_place(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = look(cx).clone();
        let (own, origin) = (self.own.clone()?, self.origin.clone()?);
        let place = |name: String, is_own: bool| {
            choice(name, self.shows_own == is_own, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    if this.shows_own != is_own {
                        this.shows_own = is_own;
                        this.start_again(cx);
                    }
                },
            ))
        };
        Some(
            row()
                .flex_none()
                .px(u(14.))
                .py(u(6.))
                .gap(u(6.))
                .border_b_1()
                .border_color(c(look.edge))
                .child(text(t("Your repository is a copy. Show"), 12.5, look.muted))
                .child(place(origin, false))
                .child(place(own, true)),
        )
    }

    fn render_line(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let topic = &self.found[at];
        let is_selected = at == self.selected;
        let hover = c(look.hover);
        let comments = (topic.comments > 0).then(|| {
            row()
                .flex_none()
                .gap(u(5.))
                .child(icon("message-square", 13., look.muted))
                .child(text(topic.comments.to_string(), 12., look.muted))
        });
        let detail = t!(
            "#{number} by {author}, {moment}",
            number = topic.number,
            author = topic.author,
            moment = moment(topic.changed)
        );
        let labels = (self.width >= WIDE && !topic.labels.is_empty()).then(|| {
            row()
                .flex_none()
                .gap(u(5.))
                .children(topic.labels.iter().take(3).map(|it| label(it, &look)))
        });
        let page = self.page_of(topic, cx);
        div()
            .id(("topic", at))
            .w_full()
            .h(u(LINE))
            .px(u(8.))
            .py(u(1.))
            .child(
                row()
                    .id(("open-topic", at))
                    .role(Role::ListItem)
                    .aria_label(format!("{} {}", topic.state.words(), topic.title))
                    .size_full()
                    .px(u(10.))
                    .gap(u(12.))
                    .rounded(u(8.))
                    .overflow_hidden()
                    .when(is_selected, |line| line.bg(c(look.pick)))
                    .when(!is_selected, |line| {
                        line.hover(move |style| style.bg(hover))
                    })
                    .child(sign(topic.kind, topic.state, 17., &look))
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .gap(u(1.))
                            .child(
                                text(topic.title.clone(), 13.5, look.fg)
                                    .font_weight(medium())
                                    .truncate(),
                            )
                            .child(text(detail, 12., look.muted).truncate()),
                    )
                    .children(labels)
                    .children(comments)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.open(at, cx);
                    })),
            )
            .context_menu(move |menu, _, _| {
                let (shown, copied) = (page.clone(), page.clone());
                menu.item(
                    menu_item(t("Show it on GitHub")).on_click(move |_, _, cx| cx.open_url(&shown)),
                )
                .item(menu_item(t("Copy its address")).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                }))
            })
            .into_any_element()
    }

    fn page_of(&self, topic: &Topic, cx: &App) -> String {
        let repository = self.repository().cloned().unwrap_or_default();
        address(&self.github, topic.kind, &repository, topic.number, cx)
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = look(cx).muted;
        let note = |words: String| {
            column()
                .items_start()
                .p(u(28.))
                .gap(u(14.))
                .child(paragraph(words, 13.5, muted).max_w(u(560.)))
        };
        let is_in = is_signed_in(&self.github, cx);
        if let git::State::Untrusted(root) = self.git.read(cx).state() {
            let root = root.clone();
            let words = t(
                "Clover Notebook only looks at the repository of this folder once you trust it. A repository can make Git start other programs.",
            );
            let trust = main_button("trust", "shield-check", t("Trust this folder"), cx).on_click(
                cx.listener(move |_, _, _, cx| {
                    cx.emit(TopicsEvent::Trust(root.clone()));
                }),
            );
            return note(words.into()).child(trust).into_any_element();
        }
        if self.own.is_none() {
            let words = if self.git.read(cx).is_ready() {
                t(
                    "This project isn't on GitHub. Once it is, its pull requests and issues are here.",
                )
            } else {
                t("Open a project that is on GitHub. Then its pull requests and issues are here.")
            };
            return note(words.into()).into_any_element();
        }
        if let Some(problem) = &self.problem {
            let mut words = problem.clone();
            if !is_in {
                words.push_str(" Private repositories can only be seen after signing in.");
            }
            let sign_in = quiet_button("sign-in", "folder-git-2", t("Sign in to GitHub"), cx)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(TopicsEvent::SignIn)));
            return note(words)
                .when(!is_in, |note| note.child(sign_in))
                .into_any_element();
        }
        if self.found.is_empty() {
            if !self.was_read {
                return note(t("Asking GitHub…").into()).into_any_element();
            }
            let is_pull = self.kind == Kind::Pull;
            let words = match (self.wanted(cx).words.is_empty(), self.which) {
                (false, _) if is_pull => t("No pull request here has these words."),
                (false, _) => t("No issue here has these words."),
                (_, Which::Open) if is_pull => t("There is no open pull request."),
                (_, Which::Open) => t("There is no open issue."),
                (_, Which::Closed) if is_pull => t("There is no closed pull request."),
                (_, Which::Closed) => t("There is no closed issue."),
                (_, Which::Mine) if is_pull => t("There is no pull request of yours here yet."),
                (_, Which::Mine) => t("There is no issue of yours here yet."),
                (_, Which::ForMe) if is_pull => t("Nobody waits for your review."),
                (_, Which::ForMe) => t("No open issue is given to you."),
            };
            return note(words.to_owned()).into_any_element();
        }
        uniform_list(
            "topics",
            self.found.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                if this.has_more && this.reading.is_none() && range.end + 10 > this.found.len() {
                    this.read_more(cx);
                }
                (range.start..range.end.min(this.found.len()))
                    .map(|at| this.render_line(at, cx))
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .pt(u(6.))
        .into_any_element()
    }
}

impl Render for Topics {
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
        let list = div()
            .id("topic-list")
            .role(Role::List)
            .aria_label(self.name())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .flex_1()
            .min_h_0()
            .child(self.render_list(cx));
        column()
            .relative()
            .size_full()
            .child(measure.absolute().size_full())
            .child(self.render_bar(cx))
            .children(self.render_place(cx))
            .child(list)
    }
}

/// The repository of the open project at GitHub. `origin` counts first, as for Git.
pub fn own_repository(git: &Entity<Git>, github: &Entity<GitHub>, cx: &App) -> Option<String> {
    let picture = git.read(cx).picture().clone();
    let github = github.read(cx);
    let mut servers: Vec<_> = picture.servers.iter().collect();
    servers.sort_by_key(|(name, _)| name != "origin");
    servers
        .into_iter()
        .find_map(|(_, address)| github.repository_at(address))
}

fn is_signed_in(github: &Entity<GitHub>, cx: &App) -> bool {
    *github.read(cx).state() == github::State::SignedIn
}

fn address(github: &Entity<GitHub>, kind: Kind, repository: &str, number: u64, cx: &App) -> String {
    let kind = match kind {
        Kind::Pull => "pull",
        Kind::Issue => "issues",
    };
    github
        .read(cx)
        .page_of(&format!("{repository}/{kind}/{number}"))
}

/// Such as "14:05" or "24 December".
fn moment(seconds: i64) -> String {
    let when = time(seconds);
    match day(when) {
        day if day == "Today" => clock(when),
        day => day,
    }
}

/// One of several words that exclude each other.
fn choice(words: impl Into<SharedString>, is_on: bool, cx: &App) -> Stateful<Div> {
    let look = look(cx);
    let hover = c(look.hover);
    let words = words.into();
    row()
        .id(words.clone())
        .role(Role::RadioButton)
        .reachable(cx)
        .aria_label(words.clone())
        .h(u(26.))
        .px(u(10.))
        .flex_none()
        .rounded(u(6.))
        .when(is_on, |it| it.bg(c(look.pick)))
        .when(!is_on, |it| it.hover(move |style| style.bg(hover)))
        .child(text(words, 12.5, if is_on { look.fg } else { look.muted }))
}

fn color_of(state: State, look: &Look) -> Color {
    match state {
        State::Open => look.accent,
        State::Draft => look.muted,
        State::Merged | State::Done => look.keyword,
        State::Closed => look.bad,
    }
}

pub fn sign(kind: Kind, state: State, size: f32, look: &Look) -> Svg {
    let name = match (kind, state) {
        (Kind::Pull, State::Draft) => "git-pull-request-draft",
        (Kind::Pull, State::Merged) => "git-merge",
        (Kind::Pull, State::Closed) => "git-pull-request-closed",
        (Kind::Pull, _) => "git-pull-request",
        (Kind::Issue, State::Done) => "circle-check",
        (Kind::Issue, State::Closed) => "circle-slash",
        (Kind::Issue, _) => "circle-dot",
    };
    icon(name, size, color_of(state, look))
}

/// A label in the color that it has on GitHub.
fn label(label: &Label, look: &Look) -> Div {
    let color = Color(label.color << 8 | 0xff);
    row()
        .h(u(20.))
        .px(u(8.))
        .gap(u(6.))
        .max_w(u(160.))
        .flex_none()
        .rounded_full()
        .bg(c(color).opacity(0.16))
        .child(div().size(u(7.)).flex_none().rounded_full().bg(c(color)))
        .child(
            text(label.name.clone(), 11.5, look.soft)
                .min_w_0()
                .truncate(),
        )
}
