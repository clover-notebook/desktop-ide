//! The panel of Git: the branch, what changed, and the next commit.

mod places;

use std::ops::Range;
use std::path::PathBuf;

use clover_git::branches::Branch;
use clover_git::status::{Change, Doing, Kind, Status};
use clover_git::worktrees::Worktree;
use clover_settings::commands::Command;
use clover_settings::themes::Color;
use clover_words::{plural, t};
use clover_workspace::compare;
use gpui_kit::component::Sizable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{prelude::*, *};

use crate::fuzzy;
use crate::git::{Git, State};
use crate::look::{Look, c, look, u};
use crate::preferences::Do;
use crate::sides::Sides;
use crate::walk::Walk;
use crate::widgets::{ProgressLine, Reachable, menu_item};
use crate::widgets::{
    changed_lines, column, command_button, heading, hint, icon, icon_button, main_button,
    paragraph, quiet_button, row, text,
};

const LINE: f32 = 28.;
/// More branches than this are only found by typing.
const MOST_BRANCHES: usize = 60;

pub enum GitPanelEvent {
    Trust(PathBuf),
    Create,
    LookAgain,
    /// Opens the installer of Apple, which has Git.
    /// Shows what changed in a file.
    Compare(Change),
    Open(PathBuf),
    /// Puts files into the next commit, or leaves them out.
    Choose(Vec<Change>, bool),
    Undo(Vec<Change>),
    /// Solves a conflict with one side: mine, or the one that comes in.
    Take(Change, bool),
    Commit,
    /// The next commit replaces the last one.
    Amend(bool),
    GiveUp(Doing),
    Switch(Branch),
    RenameBranch(String),
    DeleteBranch(String),
    Merge(String),
    BringBack(usize),
    DropAside(usize, String),
    /// Gives a branch a folder of its own.
    OpenBeside(Branch),
    /// Opens another folder of this repository, or a repository inside of it.
    OpenFolder(PathBuf),
    RemoveFolder(Worktree),
    /// Those that aren't there anymore.
    ForgetFolders,
    BringSubmodules(Vec<String>),
    Stop,
}

impl EventEmitter<GitPanelEvent> for GitPanel {}

pub struct GitPanel {
    git: Entity<Git>,
    pub message: Entity<TextareaState>,
    pub amend: bool,
    /// What Git was in the middle of, to notice when something new begins.
    pub doing: Option<Doing>,
    /// The file that is compared in the tab in front.
    pub compared: Option<PathBuf>,
    /// The list of branches is open.
    branches: bool,
    filter: Entity<InputState>,
    aside: bool,
    /// Whether someone opened or closed the list of repositories inside of this one.
    submodules: Option<bool>,
    walk: Walk,
    _events: [Subscription; 3],
}

/// The color of a kind of change, here and in the files panel.
pub fn color_of(kind: Kind, look: &Look) -> Color {
    match kind {
        Kind::Added | Kind::New => look.accent,
        Kind::Changed | Kind::Renamed => look.warn,
        Kind::Deleted | Kind::Conflict => look.bad,
    }
}

impl GitPanel {
    pub fn new(git: Entity<Git>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 10)
                .placeholder(t("What changes, and why"))
        });
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(t("Find a branch")));
        let events = [
            cx.observe(&git, |_, _, cx| cx.notify()),
            cx.subscribe_in(&message, window, |_, _, event, _, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter {
                    secondary: true, ..
                } => cx.emit(GitPanelEvent::Commit),
                _ => {}
            }),
            cx.subscribe_in(&filter, window, |this, _, event, _, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    if let Some(branch) = this.found_branches(cx).0.into_iter().next() {
                        this.switch(branch, cx);
                    }
                }
                _ => {}
            }),
        ];
        Self {
            git,
            message,
            amend: false,
            doing: None,
            compared: None,
            branches: false,
            filter,
            aside: false,
            submodules: None,
            walk: Walk::default(),
            _events: events,
        }
    }

    pub fn show_branches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.branches = true;
        self.filter.update(cx, |filter, cx| {
            filter.set_value("", window, cx);
            filter.focus(window, cx);
        });
        cx.notify();
    }

    fn switch(&mut self, branch: Branch, cx: &mut Context<Self>) {
        self.branches = false;
        if let Some(folder) = self.folder_with(&branch, cx) {
            // Git has each branch in one folder only.
            cx.emit(GitPanelEvent::OpenFolder(folder));
        } else if !branch.is_current {
            cx.emit(GitPanelEvent::Switch(branch));
        }
        cx.notify();
    }

    /// Another folder that has this branch.
    fn folder_with(&self, branch: &Branch, cx: &App) -> Option<PathBuf> {
        let mut folders = self.git.read(cx).picture().folders.iter();
        let found = folders.find(|folder| {
            let is_other = !folder.is_here && !folder.is_gone && !branch.is_remote;
            is_other && folder.branch.as_ref() == Some(&branch.name)
        })?;
        Some(found.folder.clone())
    }

    /// The branches that fit what was typed, and how many more there are.
    fn found_branches(&self, cx: &App) -> (Vec<Branch>, usize) {
        let typed = self.filter.read(cx).value();
        let all = &self.git.read(cx).picture().branches;
        // One of the server that is also here would only be there twice.
        let is_here = |name: &str| {
            let name = name.split_once('/').map_or(name, |(_, name)| name);
            all.iter()
                .any(|other| !other.is_remote && other.name == name)
        };
        let shown = all
            .iter()
            .filter(|branch| !branch.is_remote || !is_here(&branch.name))
            .filter(|branch| {
                typed.trim().is_empty() || fuzzy::score(typed.trim(), &branch.name).is_some()
            });
        let mut found: Vec<_> = shown.cloned().collect();
        let more = found.len().saturating_sub(MOST_BRANCHES);
        found.truncate(MOST_BRANCHES);
        (found, more)
    }

    fn render_missing(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let state = self.git.read(cx).state().clone();
        let words = |words: &str| paragraph(words.to_owned(), 13., look.soft);
        let place = column().px(u(14.)).gap(u(12.));
        let place = match state {
            State::Ready => return None,
            State::Looking => place,
            State::NoFolder => place
                .child(words(t("Open a folder to see its changes and its history.")))
                .child(row().child(quiet_button("open", "folder", t("Open folder"), cx).on_click(
                    |_, window, cx| {
                        window.dispatch_action(Box::new(Do(Command::OpenFolder)), cx);
                    },
                ))),
            State::NoGit => return Some(offer_git(&self.git, cx)),
            State::Untrusted(root) => place
                .child(words(t("This folder has a Git repository. A repository can make Git start other programs, so it is only read once you trust it.")))
                .child(row().child(main_button("trust", "shield-check", t("Trust this folder"), cx).on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(GitPanelEvent::Trust(root.clone()))),
                ))),
            State::NoRepository => place
                .child(words(t("Git keeps every version of your project that you commit, and lets you work on it with others.")))
                .child(row().child(main_button("create", "git-branch-plus", t("Create a repository"), cx).on_click(
                    cx.listener(|_, _, _, cx| cx.emit(GitPanelEvent::Create)),
                ))),
            State::Failed(problem) => place
                .child(words(t("Git can't read this repository:")))
                .child(paragraph(problem, 12.5, look.bad))
                .child(row().child(quiet_button("again", "refresh-cw", t("Try again"), cx).on_click(
                    cx.listener(|_, _, _, cx| cx.emit(GitPanelEvent::LookAgain)),
                ))),
        };
        Some(place.into_any_element())
    }

    fn render_branch(&self, status: &Status, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let git = self.git.read(cx);
        let has_server = git.picture().has_server;
        let has_news = git.has_news();
        let sign = if self.branches {
            "chevron-up"
        } else {
            "chevron-down"
        };
        let words = match &status.branch {
            Some(branch) => branch.clone(),
            None => t!("Commit {place}", place = status.place()),
        };
        let field = |id: &'static str| {
            row()
                .id(id)
                .role(Role::Button)
                .reachable(cx)
                .h(u(32.))
                .px(u(10.))
                .gap(u(8.))
                .rounded(u(8.))
                .border_1()
                .border_color(c(look.line))
        };
        let branch = field("branch")
            .aria_label(t!("Branch {words}", words))
            .flex_1()
            .min_w_0()
            .bg(c(look.field))
            .hover(move |style| style.bg(hover))
            .child(icon("git-branch", 14., look.accent))
            .child(text(words, 13., look.fg).flex_1().min_w_0().truncate())
            .child(icon(sign, 13., look.muted))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.branches {
                    this.branches = false;
                    cx.notify();
                } else {
                    this.show_branches(window, cx);
                }
            }));
        let number = |count: usize| (count > 0).then(|| text(count.to_string(), 12.5, look.fg));
        let server = has_server.then(|| {
            row()
                .flex_none()
                .gap(u(4.))
                .child(
                    field("pull")
                        .aria_label(t("Pull"))
                        .tooltip(hint(if status.behind > 0 || has_news {
                            t("Pull the new commits of the server")
                        } else {
                            t("Pull: look for new commits on the server")
                        }))
                        .gap(u(4.))
                        .hover(move |style| style.bg(hover))
                        .child(icon(
                            "arrow-down",
                            14.,
                            if has_news { look.accent } else { look.muted },
                        ))
                        .children(number(status.behind))
                        .on_click(command(Command::Pull)),
                )
                .child(
                    field("push")
                        .aria_label(t("Push"))
                        .tooltip(hint(if status.upstream.is_none() {
                            t("Push this branch to the server for the first time")
                        } else {
                            t("Push your commits to the server")
                        }))
                        .gap(u(4.))
                        .hover(move |style| style.bg(hover))
                        .child(icon("arrow-up", 14., look.muted))
                        .children(number(status.ahead))
                        .on_click(command(Command::Push)),
                )
        });
        row()
            .flex_none()
            .px(u(12.))
            .pb(u(10.))
            .gap(u(6.))
            .child(branch)
            .children(server)
            .into_any_element()
    }

    fn render_branches(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let (found, more) = self.found_branches(cx);
        let has_server = self.git.read(cx).picture().has_server;
        let action = |id: &'static str, sign: &str, words: &'static str| {
            row()
                .id(id)
                .role(Role::Button)
                .reachable(cx)
                .aria_label(words)
                .h(u(LINE))
                .flex_none()
                .px(u(14.))
                .gap(u(8.))
                .hover(move |style| style.bg(hover))
                .child(icon(sign, 14., look.muted))
                .child(text(words, 13., look.soft))
        };
        let mut list = column()
            .id("branches")
            .flex_none()
            .max_h(relative(0.55))
            .overflow_y_scroll()
            .pb(u(8.))
            .mb(u(4.))
            .border_b_1()
            .border_color(c(look.edge))
            .child(
                div()
                    .px(u(12.))
                    .py(u(5.))
                    .child(Input::new(&self.filter).small()),
            )
            .child(
                action("new", "git-branch-plus", t("New branch…")).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.branches = false;
                        window.dispatch_action(Box::new(Do(Command::NewBranch)), cx);
                        cx.notify();
                    },
                )),
            )
            .when(!has_server, |list| {
                list.child(
                    action("server", "cloud-upload", t("Put it on a server…"))
                        .on_click(command(Command::Publish)),
                )
            });
        if found.is_empty() {
            list = list.child(note(t("No branch has this name."), cx));
        }
        for (index, branch) in found.into_iter().enumerate() {
            list = list.child(self.render_one_branch(index, branch, cx));
        }
        if more > 0 {
            list = list.child(note(&t!("And {more} more. Type to find them.", more), cx));
        }
        list = list.children(self.render_folders(cx));
        list.into_any_element()
    }

    fn render_one_branch(
        &self,
        index: usize,
        branch: Branch,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let is_elsewhere = self.folder_with(&branch, cx).is_some();
        let sign = if branch.is_current {
            icon("check", 14., look.accent)
        } else if branch.is_remote {
            icon("cloud-upload", 14., look.hint)
        } else if is_elsewhere {
            icon("folder", 14., look.hint)
        } else {
            icon("git-branch", 14., look.hint)
        };
        let color = if branch.is_current {
            look.fg
        } else {
            look.soft
        };
        let this = cx.entity();
        let clicked = branch.clone();
        row()
            .id(("branch", index))
            .role(Role::Button)
            .reachable(cx)
            .aria_label(branch.name.clone())
            .h(u(LINE))
            .w_full()
            .flex_none()
            .px(u(14.))
            .gap(u(8.))
            .overflow_hidden()
            .hover(move |style| style.bg(hover))
            .child(sign)
            .child(text(branch.name.clone(), 13., color).truncate())
            .on_click(cx.listener(move |this, _, _, cx| this.switch(clicked.clone(), cx)))
            .context_menu(move |menu, _, _| {
                let item = |words: String, make: fn(String) -> GitPanelEvent| {
                    let (this, name) = (this.clone(), branch.name.clone());
                    menu_item(words).on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            this.branches = false;
                            cx.emit(make(name.clone()));
                            cx.notify();
                        });
                    })
                };
                let mut menu = menu;
                if !branch.is_current {
                    let (this, beside) = (this.clone(), branch.clone());
                    if !is_elsewhere {
                        menu = menu.item(menu_item(t("Open in a folder of its own")).on_click(
                            move |_, _, cx| {
                                this.update(cx, |this, cx| {
                                    this.branches = false;
                                    cx.emit(GitPanelEvent::OpenBeside(beside.clone()));
                                    cx.notify();
                                });
                            },
                        ));
                    }
                    menu = menu.item(item(
                        t("Merge into the current branch").into(),
                        GitPanelEvent::Merge,
                    ));
                }
                if !branch.is_remote {
                    menu = menu.item(item(t("Rename…").into(), GitPanelEvent::RenameBranch));
                }
                if !branch.is_remote && !branch.is_current {
                    menu = menu.item(item(t("Delete…").into(), GitPanelEvent::DeleteBranch));
                }
                let name = branch.name.clone();
                menu.item(menu_item(t("Copy name")).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
                }))
            })
            .into_any_element()
    }

    /// Something that has to be finished or given up first.
    fn render_doing(&self, status: &Status, cx: &mut Context<Self>) -> Option<AnyElement> {
        let doing = status.doing?;
        let look = look(cx).clone();
        let words = if status.has_conflicts() {
            t(
                "Both sides changed the files with “!”. Click each to put both together, or choose a side with a right click.",
            )
        } else if doing == Doing::Merge {
            t("All conflicts are solved. Commit to finish.")
        } else {
            t("All conflicts are solved. Go on to finish.")
        };
        Some(
            column()
                .flex_none()
                .mx(u(12.))
                .mb(u(10.))
                .p(u(12.))
                .gap(u(8.))
                .rounded(u(8.))
                .bg(c(look.warn).opacity(0.1))
                .child(
                    row()
                        .gap(u(8.))
                        .child(icon("git-merge", 14., look.warn))
                        .child(text(doing.words(), 13., look.fg).font_weight(FontWeight::SEMIBOLD)),
                )
                .child(paragraph(words, 12.5, look.soft))
                .child(row().child(
                    quiet_button("give-up", "undo-2", t("Give up"), cx).on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(GitPanelEvent::GiveUp(doing))),
                    ),
                ))
                .into_any_element(),
        )
    }

    fn all_changes(&self, cx: &App) -> Vec<Change> {
        self.git.read(cx).picture().status.changes.clone()
    }

    fn render_heading(&self, status: &Status, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let count = status.changes.len();
        let is_whole = |change: &Change| change.chosen.is_some() && change.open.is_none();
        let every = count > 0 && status.changes.iter().all(is_whole);
        row()
            .h(u(32.))
            .flex_none()
            .ps(u(14.))
            .pe(u(10.))
            .gap(u(9.))
            .when(count > 0, |line| {
                line.child(
                    Checkbox::new("choose-all")
                        .small()
                        .accessibility_label(t("Take all changes into the next commit"))
                        .checked(every)
                        .indeterminate(!every && status.has_chosen())
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            cx.emit(GitPanelEvent::Choose(this.all_changes(cx), *on));
                        })),
                )
            })
            .child(heading(t("Changes"), cx))
            .child(div().flex_1())
            .child(text(
                match count {
                    0 => t("none").to_owned(),
                    count => plural(count, "{count} file", "{count} files", &[]),
                },
                12.,
                look.muted,
            ))
            .when(count > 0, |line| {
                line.child(
                    icon_button("undo-all", "undo-2", t("Undo all changes"), cx)
                        .size(u(24.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.emit(GitPanelEvent::Undo(this.all_changes(cx)));
                        })),
                )
            })
            .into_any_element()
    }

    fn render_change(&self, index: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let picture = self.git.read(cx).picture().clone();
        let change = picture.status.changes[index].clone();
        let kind = change.kind();
        let color = color_of(kind, &look);
        let (folder, name) = match change.name.rsplit_once('/') {
            Some((folder, name)) => (folder.to_owned(), name.to_owned()),
            None => (String::new(), change.name.clone()),
        };
        let about = match &change.before {
            Some(before) => t!("{words}, before: {before}", words = kind.words(), before),
            None => kind.words().to_owned(),
        };
        let is_part = change.chosen.is_some() && change.open.is_some();
        let hover = c(look.hover);
        let marked = self.compared.as_ref() == Some(&change.path);
        let (chosen, undone, clicked) = (change.clone(), change.clone(), change.clone());
        let ticked = change.clone();
        let choose = Checkbox::new(("choose", index))
            // The space bar does it for the whole line.
            .tab_stop(false)
            .small()
            .accessibility_label(t!("Take {name} into the next commit", name))
            .checked(change.chosen.is_some())
            .indeterminate(is_part)
            .when(is_part, |choose| {
                choose.tooltip(t(
                    "It changed again since you ticked it. Click to take the newest text.",
                ))
            })
            .on_click(cx.listener(move |_, on: &bool, _, cx| {
                cx.emit(GitPanelEvent::Choose(vec![chosen.clone()], *on));
            }));
        // Git counts the noted commit of a submodule as one line.
        let lines = picture.lines.get(&change.name);
        let lines = lines.filter(|_| change.submodule.is_none());
        let lines = lines.map(|(added, removed)| compare::Change {
            added: *added,
            removed: *removed,
        });
        let is_on = self.walk.is_on(index, window, cx);
        let undo = row()
            .absolute()
            .end(u(30.))
            .bg(c(look.side))
            .rounded(u(7.))
            .when(!is_on, |undo| {
                undo.invisible()
                    .group_hover("change", |style| style.visible())
            })
            .child(
                self.walk.button(
                    index,
                    icon_button(
                        ("undo", index),
                        "undo-2",
                        t("Undo the changes of this file"),
                        cx,
                    )
                    .size(u(24.))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(GitPanelEvent::Undo(vec![undone.clone()]));
                    })),
                ),
            );
        let this = cx.entity();
        let line = row()
            .id(("change", index))
            .group("change")
            .role(Role::Button)
            .aria_label(format!("{name}, {}", kind.words()))
            .relative()
            .h(u(LINE))
            .w_full()
            .ps(u(14.))
            .pe(u(12.))
            .gap(u(9.))
            .overflow_hidden()
            .when(marked, |line| line.bg(c(look.pick)))
            .hover(move |style| style.bg(hover))
            .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "space" && this.walk.is_at_line(window) {
                    let is_on = ticked.chosen.is_none();
                    cx.emit(GitPanelEvent::Choose(vec![ticked.clone()], is_on));
                    cx.stop_propagation();
                }
            }))
            .child(div().flex_none().child(choose))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(u(8.))
                    .child(
                        text(name, 13., look.fg)
                            .flex_none()
                            .max_w_full()
                            .truncate()
                            .when(kind == Kind::Deleted, |name| name.line_through()),
                    )
                    .child(text(folder, 12., look.hint).min_w_0().truncate()),
            )
            // The button to undo takes their place.
            .children(lines.map(|lines| {
                changed_lines(lines, cx)
                    .group_hover("change", |style| style.invisible())
                    .when(is_on, |lines| lines.invisible())
            }))
            .child(
                div()
                    .id(("kind", index))
                    .w(u(12.))
                    .flex_none()
                    .tooltip(hint(about))
                    .child(
                        text(kind.letter(), 12., color)
                            .font(look.code_font.clone())
                            .font_weight(FontWeight::BOLD),
                    ),
            )
            .child(undo)
            .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                // A second click goes on in the file itself.
                let has_text = kind != Kind::Deleted && clicked.submodule.is_none();
                if event.click_count() > 1 && has_text {
                    cx.emit(GitPanelEvent::Open(clicked.path.clone()));
                } else {
                    cx.emit(GitPanelEvent::Compare(clicked.clone()));
                }
            }));
        self.walk
            .line(index, line, cx)
            .context_menu(move |menu, _, _| {
                let item = |words: &'static str, make: fn(Change) -> GitPanelEvent| {
                    let (this, change) = (this.clone(), change.clone());
                    menu_item(words).on_click(move |_, _, cx| {
                        this.update(cx, |_, cx| cx.emit(make(change.clone())));
                    })
                };
                let mut menu = menu;
                if kind == Kind::Conflict {
                    menu = menu
                        .item(item(t("Take my version"), |change| {
                            GitPanelEvent::Take(change, true)
                        }))
                        .item(item(t("Take the version that comes in"), |change| {
                            GitPanelEvent::Take(change, false)
                        }))
                        .separator();
                }
                if kind != Kind::Deleted && change.submodule.is_none() {
                    menu = menu.item(item(t("Open the file"), |change| {
                        GitPanelEvent::Open(change.path)
                    }));
                }
                menu.item(item(t("Show what changed"), GitPanelEvent::Compare))
                    .separator()
                    .item(item(t("Undo the changes…"), |change| {
                        GitPanelEvent::Undo(vec![change])
                    }))
            })
            .into_any_element()
    }

    fn render_changes(
        &self,
        status: &Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if status.changes.is_empty() {
            let words = match (&status.commit, status.ahead) {
                (None, _) => {
                    t("There is no commit yet. The first one can have all files of the folder.")
                }
                (_, 0) => t("Everything is committed."),
                _ => t("Everything is committed. Push it to put it on the server too."),
            };
            return div().flex_1().child(note(words, cx)).into_any_element();
        }
        let list = uniform_list(
            "changes",
            status.changes.len(),
            cx.processor(|this, range: Range<usize>, window, cx| {
                let count = this.git.read(cx).picture().status.changes.len();
                (range.start..range.end.min(count))
                    .map(|index| this.render_change(index, window, cx))
                    .collect()
            }),
        )
        .track_scroll(&self.walk.scroll)
        .size_full();
        let count = status.changes.len();
        self.walk
            .around(list, count, |_| true, window, cx)
            .into_any_element()
    }

    fn render_commit(&self, status: &Status, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let busy = self.git.read(cx).busy();
        let is_continued = status.doing.is_some_and(|doing| doing != Doing::Merge);
        let chosen = status.changes.iter().filter(|c| c.chosen.is_some()).count();
        let words = if is_continued {
            t("Go on").to_owned()
        } else if self.amend {
            t("Replace the last commit").to_owned()
        } else {
            match chosen {
                0 if status.changes.is_empty() => t("Commit").to_owned(),
                0 => t("Commit everything").to_owned(),
                count => plural(count, "Commit {count} file", "Commit {count} files", &[]),
            }
        };
        let can = busy.is_none()
            && !status.has_conflicts()
            && (!status.changes.is_empty() || status.doing.is_some() || self.amend);
        let button = main_button("commit", "git-commit-horizontal", &words, cx)
            .flex_1()
            .justify_center()
            .when(!can, |button| button.opacity(0.45))
            .when(can, |button| {
                button.on_click(cx.listener(|_, _, _, cx| cx.emit(GitPanelEvent::Commit)))
            });
        let amend = (status.commit.is_some() && status.doing.is_none()).then(|| {
            Checkbox::new("amend")
                .small()
                .label(t("Change the last commit instead"))
                .checked(self.amend)
                .on_click(cx.listener(|_, on: &bool, _, cx| cx.emit(GitPanelEvent::Amend(*on))))
        });
        let busy = busy.map(|words| {
            row()
                .gap(u(8.))
                .child(icon("refresh-cw", 13., look.accent))
                .child(text(format!("{words}…"), 12.5, look.soft).flex_1())
                .child(
                    icon_button("stop-git", "x", t("Stop"), cx)
                        .size(u(22.))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(GitPanelEvent::Stop))),
                )
        });
        column()
            .flex_none()
            .p(u(12.))
            .gap(u(10.))
            .border_t_1()
            .border_color(c(look.edge))
            .when(!is_continued, |place| {
                place.child(
                    Textarea::new(&self.message)
                        .aria_label(t("Message of the commit"))
                        .text_size(u(13.)),
                )
            })
            .children(amend)
            .child(row().child(button))
            .children(busy)
            .into_any_element()
    }

    fn render_aside(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let entries = self.git.read(cx).picture().aside.clone();
        if entries.is_empty() {
            return None;
        }
        let sign = if self.aside {
            "chevron-down"
        } else {
            "chevron-right"
        };
        let head = row()
            .id("aside")
            .role(Role::Button)
            .reachable(cx)
            .aria_label(t("Changes that are put aside"))
            .h(u(32.))
            .flex_none()
            .px(u(12.))
            .gap(u(8.))
            .hover(move |style| style.bg(hover))
            .child(icon(sign, 13., look.muted))
            .child(icon("archive", 14., look.muted))
            .child(text(t("Put aside"), 13., look.soft).flex_1())
            .child(text(entries.len().to_string(), 12., look.muted))
            .on_click(cx.listener(|this, _, _, cx| {
                this.aside ^= true;
                cx.notify();
            }));
        let lines = entries.into_iter().enumerate().map(|(index, name)| {
            // Git writes "On main: name", or only where it was.
            let words = name.split_once(": ").map_or(&*name, |(_, words)| words);
            let words = words.to_owned();
            let dropped = words.clone();
            row()
                .id(("aside", index))
                .h(u(LINE))
                .flex_none()
                .ps(u(33.))
                .pe(u(8.))
                .gap(u(4.))
                .tooltip(hint(name))
                .child(text(words, 13., look.fg).flex_1().min_w_0().truncate())
                .child(
                    icon_button(("bring", index), "archive-restore", t("Bring back"), cx)
                        .size(u(24.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(GitPanelEvent::BringBack(index));
                        })),
                )
                .child(
                    icon_button(("drop", index), "trash", t("Delete"), cx)
                        .size(u(24.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(GitPanelEvent::DropAside(index, dropped.clone()));
                        })),
                )
        });
        let lines: Vec<_> = lines.collect();
        Some(
            column()
                .id("aside-place")
                .flex_none()
                .max_h(relative(0.35))
                .overflow_y_scroll()
                .border_t_1()
                .border_color(c(look.edge))
                .child(head)
                .when(self.aside, |place| place.children(lines).pb(u(6.)))
                .into_any_element(),
        )
    }
}

fn note(words: &str, cx: &App) -> Div {
    div()
        .px(u(14.))
        .py(u(6.))
        .child(paragraph(words.to_owned(), 12.5, look(cx).muted))
}

fn command(command: Command) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |_, window, cx| window.dispatch_action(Box::new(Do(command)), cx)
}

/// For computers without Git: what it is good for, and one button that gets it.
pub fn offer_git(git: &Entity<Git>, cx: &App) -> AnyElement {
    let look = look(cx).clone();
    let state = git.read(cx);
    let place = column().flex_none().px(u(14.)).pb(u(14.)).gap(u(12.));
    if let Some(percent) = state.percent() {
        let stop = git.clone();
        let stop = icon_button("stop-git", "x", t("Stop"), cx)
            .on_click(move |_, _, cx| stop.read(cx).stop_getting());
        let words = t!("Installing Git…  {percent} %", percent);
        return place
            .child(
                row()
                    .gap(u(8.))
                    .child(text(words, 13., look.fg).flex_1().truncate())
                    .child(stop),
            )
            .child(ProgressLine {
                id: "git-progress".into(),
                percent,
            })
            .into_any_element();
    }
    let problem = state.problem.clone();
    let wanted = git.clone();
    let button = main_button("install-git", "download", t("Install Git"), cx)
        .on_click(move |_, _, cx| wanted.update(cx, |git, cx| git.get_program(cx)).detach());
    let words = [
        t("Git isn't on this computer yet."),
        t(
            "It downloads repositories and keeps every version that you commit. Clover Notebook can install it for you, and nothing else on the computer changes.",
        ),
    ];
    place
        .child(text(words[0], 13.5, look.fg).font_weight(FontWeight::SEMIBOLD))
        .child(paragraph(words[1], 13., look.soft))
        .children(problem.map(|problem| paragraph(problem, 12.5, look.bad)))
        .child(row().child(button))
        .into_any_element()
}

impl Render for GitPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let picture = self.git.read(cx).picture().clone();
        let status = &picture.status;
        let missing = self.render_missing(cx);
        let is_ready = missing.is_none();
        let head = row()
            .h(u(38.))
            .flex_none()
            .ps(u(14.))
            .pe(u(8.))
            .child(heading("Git", cx))
            .child(div().flex_1())
            .when(is_ready, |head| {
                head.child(command_button("git-graph", Command::Commits, cx))
                    .children(
                        (!status.changes.is_empty())
                            .then(|| command_button("archive", Command::PutAside, cx)),
                    )
                    .children(
                        picture
                            .has_server
                            .then(|| command_button("refresh-cw", Command::Fetch, cx)),
                    )
            });
        let panel = column().size_full().child(head);
        if let Some(missing) = missing {
            return panel.child(missing);
        }
        panel
            .child(self.render_branch(status, cx))
            .children(self.branches.then(|| self.render_branches(cx)))
            .children(self.render_doing(status, cx))
            .child(self.render_heading(status, cx))
            .child(self.render_changes(status, window, cx))
            .children(self.render_submodules(cx))
            .children(self.render_aside(cx))
            .child(self.render_commit(status, cx))
    }
}
