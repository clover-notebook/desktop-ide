//! The panel of GitHub: who is signed in, and the repositories to choose from.

use std::ops::Range;
use std::path::PathBuf;

use clover_github::repositories::{Repository, is_full_name};
use clover_github::sign_in::{Code, Keys};
use clover_settings::commands::Command;
use clover_words::t;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{Sizable, WindowExt};
use gpui_kit::{prelude::*, *};

use crate::fuzzy;
use crate::git::Git;
use crate::git_panel::offer_git;
use crate::github::{GitHub, State};
use crate::look::{c, look, u, zoom};
use crate::preferences::Do;
use crate::sides::Sides;
use crate::sync::Sync;
use crate::sync_form::words_about;
use crate::topics::own_repository;
use crate::walk::Walk;
use crate::widgets::Titled;
use crate::widgets::medium;
use crate::widgets::menu_item;
use crate::widgets::{
    ProgressLine, Reachable, column, heading, hint, icon, icon_button, main_button, paragraph,
    quiet_button, row, text,
};

const LINE: f32 = 46.;
/// Where people make a key of their own, with the right boxes ticked.
const NEW_KEY: &str = "https://github.com/settings/tokens/new?description=Clover%20Notebook&scopes=repo,workflow,read:org";

pub enum GitHubPanelEvent {
    /// Opens a folder of this computer.
    Open(PathBuf),
    /// Asks where to put a repository, and downloads it.
    Get(Repository),
    /// The same for one that is only known by its name.
    Find(String),
    /// The folder isn't there anymore, or the person doesn't want it in the list.
    Forget(String),
    New,
}

impl EventEmitter<GitHubPanelEvent> for GitHubPanel {}

#[derive(Clone)]
enum Line {
    Heading(&'static str),
    Copy(String, PathBuf),
    Online(Repository),
    /// A full name that is in no list.
    Name(String),
}

pub struct GitHubPanel {
    github: Entity<GitHub>,
    git: Entity<Git>,
    sync: Entity<Sync>,
    filter: Entity<InputState>,
    lines: Vec<Line>,
    walk: Walk,
    _events: [Subscription; 4],
}

impl GitHubPanel {
    pub fn new(
        github: Entity<GitHub>,
        git: Entity<Git>,
        sync: Entity<Sync>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(t("Find a repository")));
        let events = [
            cx.observe(&github, |this, _, cx| this.find(cx)),
            cx.observe(&git, |_, _, cx| cx.notify()),
            cx.observe(&sync, |_, _, cx| cx.notify()),
            cx.subscribe_in(&filter, window, |this, _, event, _, cx| match event {
                InputEvent::Change => {
                    this.walk.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    this.find(cx);
                }
                InputEvent::PressEnter { .. } => {
                    let is_choice = |line: &&Line| !matches!(line, Line::Heading(_));
                    if let Some(line) = this.lines.iter().find(is_choice).cloned() {
                        this.choose(line, cx);
                    }
                }
                _ => {}
            }),
        ];
        let mut this = Self {
            github,
            git,
            sync,
            filter,
            lines: Vec::new(),
            walk: Walk::default(),
            _events: events,
        };
        this.find(cx);
        this
    }

    /// Forgets what was typed.
    pub fn show_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter
            .update(cx, |field, cx| field.set_value("", window, cx));
    }

    /// The lines that fit what was typed.
    fn find(&mut self, cx: &mut Context<Self>) {
        let typed = self.filter.read(cx).value().trim().to_owned();
        let fits = |name: &str| typed.is_empty() || fuzzy::score(&typed, name).is_some();
        let github = self.github.read(cx);
        let mut lines = Vec::new();
        let copies = github.copies.iter().filter(|(name, _)| fits(name));
        let copies = copies.map(|(name, folder)| Line::Copy(name.clone(), folder.clone()));
        lines.extend(copies);
        if !lines.is_empty() {
            lines.insert(0, Line::Heading(t("On this computer")));
        }
        let all = github.repositories().cloned().unwrap_or_default();
        let online = all
            .iter()
            .filter(|it| github.copy_of(&it.name).is_none() && fits(&it.name));
        let online: Vec<_> = online.cloned().map(Line::Online).collect();
        if !online.is_empty() {
            lines.push(Line::Heading(t("On GitHub")));
            lines.extend(online);
        }
        let is_known = |name: &str| {
            github.copy_of(name).is_some()
                || all.iter().any(|it| it.name.eq_ignore_ascii_case(name))
        };
        if is_full_name(&typed) && !is_known(&typed) {
            lines.push(Line::Name(typed));
        }
        self.lines = lines;
        cx.notify();
    }

    fn choose(&self, line: Line, cx: &mut Context<Self>) {
        // One download after the other.
        let is_busy = self.github.read(cx).download.is_some();
        match line {
            Line::Copy(_, folder) => cx.emit(GitHubPanelEvent::Open(folder)),
            Line::Online(repository) if !is_busy => cx.emit(GitHubPanelEvent::Get(repository)),
            Line::Name(name) if !is_busy => cx.emit(GitHubPanelEvent::Find(name)),
            _ => {}
        }
    }

    fn render_account(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let github = self.github.read(cx);
        let account = github.account()?;
        let letter = account.login.chars().next().unwrap_or('?');
        let picture = match &github.picture {
            Some(picture) => img(picture.clone())
                .size(u(32.))
                .rounded_full()
                .into_any_element(),
            None => row()
                .size(u(32.))
                .justify_center()
                .rounded_full()
                .bg(c(look.pick))
                .child(text(letter.to_uppercase().to_string(), 14., look.soft))
                .into_any_element(),
        };
        let page = account.page();
        Some(
            row()
                .flex_none()
                .px(u(14.))
                .pb(u(12.))
                .gap(u(10.))
                .child(picture)
                .child(
                    column()
                        .id("account")
                        .role(Role::Link)
                        .reachable(cx)
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .tooltip(hint(t("Open your page on GitHub")))
                        .on_click(move |_, _, cx| cx.open_url(&page))
                        .child(text(t("Connected as"), 11.5, look.muted))
                        .child(
                            text(account.login.clone(), 13.5, look.fg)
                                .font_weight(medium())
                                .truncate(),
                        ),
                )
                .child(
                    icon_button("sign-out", "log-out", t("Sign out"), cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.github.update(cx, |github, cx| github.sign_out(cx));
                        },
                    )),
                )
                .into_any_element(),
        )
    }

    fn render_sign_in(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let words = t(
            "Sign in once. Then your repositories are here to choose from, and pulling and pushing just works.",
        );
        let github = self.github.clone();
        let key = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            ask_key(github.clone(), window, cx);
        };
        let place = column()
            .flex_none()
            .px(u(14.))
            .pb(u(14.))
            .gap(u(12.))
            .child(paragraph(words, 13., look.soft));
        if self.github.read(cx).has_codes() {
            let (id, sign, words) = ("sign-in", "folder-git-2", t("Sign in to GitHub"));
            // Without Git, the button that installs it comes first.
            let button = match self.git.read(cx).lacks_program() {
                true => quiet_button(id, sign, words, cx),
                false => main_button(id, sign, words, cx),
            };
            let button = button.on_click(cx.listener(|this, _, _, cx| {
                this.github.update(cx, |github, cx| github.sign_in(cx));
            }));
            place.child(row().child(button)).child(
                row().child(quiet_button("key", "", t("Use a key instead"), cx).on_click(key)),
            )
        } else {
            place.child(
                row().child(main_button("key", "", t("Sign in with a key"), cx).on_click(key)),
            )
        }
        .into_any_element()
    }

    fn render_code(&self, code: &Code, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let (words, page) = (code.words.clone(), code.page.clone());
        column()
            .flex_none()
            .px(u(14.))
            .pb(u(14.))
            .gap(u(12.))
            .child(paragraph(t("Type this code on GitHub:"), 13., look.soft))
            .child(
                row()
                    .justify_center()
                    .py(u(14.))
                    .rounded(u(10.))
                    .bg(c(look.field))
                    .border_1()
                    .border_color(c(look.line))
                    .child(
                        text(code.words.clone(), 24., look.accent)
                            .font(look.code_font.clone())
                            .font_weight(FontWeight::BOLD),
                    ),
            )
            .child(row().child(
                main_button("copy-code", "copy", t("Copy it and open GitHub"), cx).on_click(
                    move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(words.clone()));
                        cx.open_url(&page);
                    },
                ),
            ))
            .child(paragraph(
                t("Only type it on github.com, and only if you started this yourself. This window goes on by itself."),
                12.,
                look.muted,
            ))
            .child(row().child(quiet_button("cancel", "", t("Cancel"), cx).on_click(cx.listener(
                |this, _, _, cx| this.github.update(cx, |github, cx| github.cancel(cx)),
            ))))
            .into_any_element()
    }

    fn render_download(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let download = self.github.read(cx).download.as_ref()?;
        let percent = download.percent();
        Some(
            column()
                .flex_none()
                .px(u(14.))
                .pb(u(12.))
                .gap(u(8.))
                .child(
                    row()
                        .gap(u(8.))
                        .child(icon("cloud-download", 14., look.accent))
                        .child(
                            text(download.name.clone(), 12.5, look.fg)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .child(text(format!("{percent}%"), 12., look.muted))
                        .child(
                            icon_button("stop-download", "x", t("Stop"), cx)
                                .size(u(22.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.github.update(cx, |github, _| github.stop_download());
                                })),
                        ),
                )
                .child(ProgressLine {
                    id: "download-progress".into(),
                    percent,
                })
                .into_any_element(),
        )
    }

    fn render_line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let line = self.lines[index].clone();
        let (sign, name, detail, tip, is_private) = match &line {
            Line::Heading(words) => {
                return row()
                    .w_full()
                    .h(u(LINE))
                    .items_end()
                    .px(u(14.))
                    .pb(u(6.))
                    .child(heading(words, cx))
                    .into_any_element();
            }
            Line::Copy(name, folder) => (
                "folder",
                name.clone(),
                owner(name),
                folder.display().to_string(),
                false,
            ),
            Line::Online(repository) => {
                let description = repository.description.clone().unwrap_or_default();
                let words = match description.is_empty() {
                    true => owner(&repository.name),
                    false => format!("{} · {description}", owner(&repository.name)),
                };
                let tip = t!("Download {name}", name = repository.name);
                (
                    "cloud-download",
                    repository.name.clone(),
                    words,
                    tip,
                    repository.is_private,
                )
            }
            Line::Name(name) => (
                "search",
                name.clone(),
                t("Look for this repository").into(),
                t!("Look for {name}", name),
                false,
            ),
        };
        let short = name.rsplit('/').next().unwrap_or(&name).to_owned();
        let menu = match &line {
            Line::Copy(name, _) => Some((name.clone(), format!("https://github.com/{name}"))),
            _ => None,
        };
        let page = format!("https://github.com/{name}");
        let this = cx.entity();
        let chosen = line.clone();
        let button = row()
            .id(("choose", index))
            .role(Role::Button)
            .aria_label(name.clone())
            .size_full()
            .px(u(8.))
            .gap(u(10.))
            .rounded(u(8.))
            .hover(move |style| style.bg(hover))
            .tooltip(hint(tip))
            .child(icon(sign, 15., look.muted))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(text(short, 13., look.fg).truncate())
                    .child(text(detail, 11.5, look.muted).truncate()),
            )
            .when(is_private, |line| line.child(icon("lock", 12., look.hint)))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(chosen.clone(), cx)));
        div()
            .id(("repository", index))
            .w_full()
            .h(u(LINE))
            .px(u(6.))
            .child(self.walk.line(index, button, cx))
            .context_menu(move |popup, _, _| {
                let page = page.clone();
                let popup = popup.item(
                    menu_item(t("Show it on GitHub")).on_click(move |_, _, cx| cx.open_url(&page)),
                );
                let Some((name, _)) = menu.clone() else {
                    return popup;
                };
                let this = this.clone();
                popup.item(
                    menu_item(t("Take it out of this list")).on_click(move |_, _, cx| {
                        let name = name.clone();
                        this.update(cx, |_, cx| cx.emit(GitHubPanelEvent::Forget(name)));
                    }),
                )
            })
            .into_any_element()
    }

    fn render_list(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let github = self.github.read(cx);
        if self.lines.is_empty() {
            let is_empty = self.filter.read(cx).value().trim().is_empty();
            let words = if github.is_loading() {
                t("Reading your repositories…")
            } else if *github.state() != State::SignedIn && is_empty {
                t(
                    "Without signing in, you can type the name of any public repository above, such as raysan5/raylib.",
                )
            } else if is_empty {
                t("You have no repository yet. Make one with the plus above.")
            } else {
                t(
                    "Nothing found. For someone else's repository, type its full name, such as raysan5/raylib.",
                )
            };
            return div()
                .flex_1()
                .px(u(14.))
                .py(u(8.))
                .child(paragraph(words, 12.5, look.muted))
                .into_any_element();
        }
        let list = uniform_list(
            "repositories",
            self.lines.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                (range.start..range.end.min(this.lines.len()))
                    .map(|index| this.render_line(index, cx))
                    .collect()
            }),
        )
        .track_scroll(&self.walk.scroll)
        .size_full();
        let lines = self.lines.iter();
        let headings: Vec<_> = lines.map(|line| matches!(line, Line::Heading(_))).collect();
        let is_line = move |at: usize| !headings[at];
        self.walk
            .around(list, self.lines.len(), is_line, window, cx)
            .into_any_element()
    }
}

fn owner(name: &str) -> String {
    name.split('/').next().unwrap_or_default().to_owned()
}

/// For people whose organization doesn't allow signing in with a code.
fn ask_key(github: Entity<GitHub>, window: &mut Window, cx: &mut App) {
    let field = cx.new(|cx| {
        InputState::new(window, cx)
            .masked(true)
            .placeholder("ghp_…")
    });
    let first = field.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let look = look(cx);
        let done = {
            let (github, field) = (github.clone(), field.clone());
            move |cx: &mut App| {
                let key = field.read(cx).value().trim().to_owned();
                if !key.is_empty() {
                    github.update(cx, |github, cx| github.use_keys(Keys::own(&key), cx));
                }
                !key.is_empty()
            }
        };
        let enter = done.clone();
        let words = t("Make a key on GitHub and paste it here. It is like a password: never show it to anyone, and never put it in a file or a message. The app keeps it in the safe of your system.");
        dialog
            .w(px(480. * zoom(cx)))
            .titled(t("Sign in with a key"))
            .child(paragraph(words, 13.5, look.soft))
            .child(
                row().py(u(10.)).child(
                    quiet_button("make-key", "", t("Make a key on GitHub"), cx)
                        .on_click(|_, _, cx| cx.open_url(NEW_KEY)),
                ),
            )
            .child(Input::new(&field))
            .footer(
                row()
                    .at_end()
                    .gap(u(8.))
                    .pt(u(6.))
                    .child(
                        quiet_button("cancel", "", t("Cancel"), cx)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(main_button("use-key", "", t("Sign in"), cx).on_click(
                        move |_, window, cx| {
                            if done(cx) {
                                window.close_dialog(cx);
                            }
                        },
                    )),
            )
            .close_button(false)
            .on_ok(move |_, _, cx| enter(cx))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

impl Render for GitHubPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let github = self.github.read(cx);
        let state = github.state().clone();
        let is_in = state == State::SignedIn;
        let problem = github.problem.clone();
        if is_in && github.repositories().is_none() && !github.is_loading() && problem.is_none() {
            // The list is only read once someone looks at it.
            self.github.update(cx, |github, cx| github.load(cx));
        }
        let head = row()
            .h(u(38.))
            .flex_none()
            .ps(u(14.))
            .pe(u(8.))
            .child(heading("GitHub", cx))
            .child(div().flex_1())
            .when(is_in, |head| {
                head.child(
                    icon_button("new-repository", "plus", t("New repository…"), cx)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(GitHubPanelEvent::New))),
                )
                .child(
                    icon_button("read-again", "refresh-cw", t("Read the list again"), cx).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.github.update(cx, |github, cx| github.load(cx));
                        }),
                    ),
                )
            });
        let top = match &state {
            State::SignedOut => Some(self.render_sign_in(cx)),
            State::Asking => Some(
                div()
                    .px(u(14.))
                    .pb(u(14.))
                    .child(paragraph(t("Asking GitHub…"), 13., look.muted))
                    .into_any_element(),
            ),
            State::Typing(code) => Some(self.render_code(code, cx)),
            State::SignedIn => self.render_account(cx),
        };
        let is_there = own_repository(&self.git, &self.github, cx).is_some();
        let lacks_git = self.git.read(cx).lacks_program();
        let git = lacks_git.then(|| offer_git(&self.git, cx));
        let topics = is_there.then(|| {
            let line = |sign, words: &'static str, command: Command| {
                row()
                    .id(words)
                    .role(Role::Button)
                    .reachable(cx)
                    .aria_label(words)
                    .h(u(30.))
                    .px(u(8.))
                    .gap(u(9.))
                    .rounded(u(7.))
                    .hover(|style| style.bg(c(look.hover)))
                    .child(icon(sign, 15., look.muted))
                    .child(text(words, 13., look.fg))
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(Do(command)), cx);
                    })
            };
            column()
                .flex_none()
                .px(u(8.))
                .pb(u(10.))
                .child(line(
                    "git-pull-request",
                    t("Pull requests"),
                    Command::PullRequests,
                ))
                .child(line("circle-dot", t("Issues"), Command::Issues))
        });
        let sync = is_in.then(|| {
            let (words, is_bad) = words_about(self.sync.read(cx), cx);
            let tip = words.clone();
            // The whole problem is in the window.
            let (words, color) = match is_bad {
                true => (t("Stopped").into(), look.bad),
                false => (words, look.muted),
            };
            row()
                .id("sync")
                .role(Role::Button)
                .reachable(cx)
                .aria_label(t("Sync with your other computers"))
                .flex_none()
                .h(u(30.))
                .mx(u(8.))
                .mb(u(if is_there { 0. } else { 10. }))
                .px(u(8.))
                .gap(u(9.))
                .rounded(u(7.))
                .hover(|style| style.bg(c(look.hover)))
                .tooltip(hint(tip))
                .child(icon("refresh-cw", 15., look.muted))
                .child(text(t("Sync"), 13., look.fg))
                .child(
                    text(words, 12., color)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_end(),
                )
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(Do(Command::Sync)), cx);
                })
        });
        let problem = problem.map(|problem| {
            div()
                .flex_none()
                .px(u(14.))
                .pb(u(12.))
                .child(paragraph(problem, 12.5, look.bad))
        });
        column()
            .size_full()
            .child(head)
            .children(git)
            .children(top)
            .children(problem)
            .children(sync)
            .children(topics)
            .child(
                div()
                    .flex_none()
                    .px(u(12.))
                    .pb(u(8.))
                    .child(Input::new(&self.filter).small()),
            )
            .children(self.render_download(cx))
            .child(self.render_list(window, cx))
    }
}
