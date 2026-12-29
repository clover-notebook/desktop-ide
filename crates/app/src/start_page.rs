//! What the app shows while no file is open.

use std::path::{Path, PathBuf};

use clover_settings::commands::Command;
use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::{prelude::*, *};

use crate::art::SceneKind;
use crate::art::view::ArtView;
use crate::look::{c, look, u};
use crate::places;
use crate::preferences::{Do, shortcut};
use crate::tour::{Spot, blue, mark};
use crate::widgets::medium;
use crate::widgets::{column, heading, icon, logo, paragraph, row, text};

pub enum StartEvent {
    NewProgram { cpp: bool },
    OpenFolder(PathBuf),
    OpenFile(PathBuf),
}

pub struct StartPage {
    pub folders: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
    pub has_folder: bool,
    art: Entity<ArtView>,
}

impl EventEmitter<StartEvent> for StartPage {}

/// "~/projects" is easier to read than the whole path.
fn short(path: &Path) -> String {
    match path.strip_prefix(places::home()) {
        Ok(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        Err(_) => path.display().to_string(),
    }
}

impl StartPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            folders: Vec::new(),
            files: Vec::new(),
            has_folder: false,
            art: cx.new(|_| ArtView::new(SceneKind::Hills)),
        }
    }

    fn card(
        &self,
        id: &'static str,
        sign: &str,
        title: &'static str,
        detail: impl Into<SharedString>,
        color: Color,
        cx: &App,
    ) -> Stateful<Div> {
        let look = look(cx);
        let hover = c(look.hover);
        row()
            .id(id)
            .role(Role::Button)
            .aria_label(title)
            .gap(u(13.))
            .h(u(58.))
            .px(u(14.))
            .rounded(u(11.))
            .bg(c(look.panel))
            .border_1()
            .border_color(c(look.edge))
            .hover(move |style| style.bg(hover))
            .child(
                row()
                    .justify_center()
                    .size(u(32.))
                    .flex_none()
                    .rounded(u(8.))
                    .bg(c(color).opacity(0.14))
                    .child(icon(sign, 17., color)),
            )
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(u(2.))
                    .child(text(title, 13.5, look.fg).font_weight(medium()).truncate())
                    .child(text(detail, 12., look.muted).truncate()),
            )
    }

    fn recent(
        &self,
        index: usize,
        path: &Path,
        is_folder: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let look = look(cx);
        let hover = c(look.hover);
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let place = path.parent().map(short).unwrap_or_default();
        let sign = if is_folder { "folder" } else { "file" };
        let path = path.to_owned();
        row()
            .id((sign, index))
            .role(Role::Link)
            .aria_label(name.clone())
            .h(u(32.))
            .px(u(10.))
            .gap(u(10.))
            .rounded(u(7.))
            .overflow_hidden()
            .hover(move |style| style.bg(hover))
            .child(icon(sign, 15., look.muted))
            .child(text(name, 13., look.fg))
            .child(text(place, 12., look.hint).flex_1().min_w_0().truncate())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(if is_folder {
                    StartEvent::OpenFolder(path.clone())
                } else {
                    StartEvent::OpenFile(path.clone())
                });
            }))
    }
}

/// Two cards beside each other.
fn pair(one: Stateful<Div>, other: Stateful<Div>) -> Div {
    row()
        .gap(u(9.))
        .child(one.flex_1().min_w_0())
        .child(other.flex_1().min_w_0())
}

impl Render for StartPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let run = shortcut(Command::Run, cx).unwrap_or_default();
        let keys = |command| shortcut(command, cx).unwrap_or_default();
        let blue = blue(&look);
        let green = look.accent;
        let command = |command: Command| {
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                window.dispatch_action(Box::new(Do(command)), cx);
            }
        };
        let new = |cpp| {
            cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(StartEvent::NewProgram { cpp }))
        };
        let start = column()
            .flex_1()
            .min_w(u(280.))
            .gap(u(9.))
            .child(heading(t("Get started"), cx).pb(u(3.)))
            .child(
                self.card(
                    "tutorial",
                    "graduation-cap",
                    t("Source file tutorial"),
                    t!("A small program, run it with {run}", run),
                    blue,
                    cx,
                )
                .on_click(command(Command::Tutorial)),
            )
            .child(
                self.card(
                    "notebook-tutorial",
                    "graduation-cap",
                    t("Notebook tutorial"),
                    t("Notes, code and results on one page"),
                    blue,
                    cx,
                )
                .on_click(command(Command::NotebookTutorial)),
            )
            .child(
                self.card(
                    "tour",
                    "map",
                    t("Guided tour"),
                    t("Where everything is, in a minute"),
                    green,
                    cx,
                )
                .on_click(command(Command::Tour)),
            )
            .child(
                column()
                    .relative()
                    .gap(u(9.))
                    .child(pair(
                        self.card(
                            "new-c",
                            "file-plus-corner",
                            t("C program"),
                            t("One file"),
                            green,
                            cx,
                        )
                        .on_click(new(false)),
                        self.card(
                            "new-cpp",
                            "file-plus-corner",
                            t("C++ program"),
                            t("One file"),
                            green,
                            cx,
                        )
                        .on_click(new(true)),
                    ))
                    .child(pair(
                        self.card(
                            "new-c-notebook",
                            "notebook-text",
                            t("C notebook"),
                            t("Code, text, results"),
                            green,
                            cx,
                        )
                        .on_click(command(Command::NewNotebook)),
                        self.card(
                            "new-cpp-notebook",
                            "notebook-text",
                            t("C++ notebook"),
                            t("Code, text, results"),
                            green,
                            cx,
                        )
                        .on_click(command(Command::NewCppNotebook)),
                    ))
                    .children(mark(Spot::NewFiles, cx)),
            )
            .child(
                self.card(
                    "new-project",
                    "folder-plus",
                    t("New project"),
                    t("Program, game, app with buttons, library or notebook"),
                    green,
                    cx,
                )
                .on_click(command(Command::NewProject)),
            )
            .child(pair(
                self.card(
                    "open-folder",
                    "folder-open",
                    t("Open folder"),
                    keys(Command::OpenFolder),
                    green,
                    cx,
                )
                .on_click(command(Command::OpenFolder)),
                self.card(
                    "open-file",
                    "file",
                    t("Open file"),
                    keys(Command::OpenFile),
                    green,
                    cx,
                )
                .on_click(command(Command::OpenFile)),
            ))
            .child(
                self.card(
                    "from-github",
                    "folder-git-2",
                    t("From GitHub"),
                    t("Your repositories, and everybody's"),
                    green,
                    cx,
                )
                .on_click(command(Command::GitHubPanel)),
            );
        let nothing = self.folders.is_empty() && self.files.is_empty();
        let folders: Vec<_> = self.folders.iter().take(5).cloned().collect();
        let files: Vec<_> = self.files.iter().take(5).cloned().collect();
        let recent = column()
            .flex_1()
            .min_w(u(260.))
            .gap(u(3.))
            // In a low window the drawing reaches up here.
            .bg(c(look.bg))
            .rounded(u(8.))
            .child(heading(t("Recent"), cx).pb(u(9.)))
            .when(nothing, |list| {
                list.child(paragraph(
                    t("What you open shows up here."),
                    13.,
                    look.muted,
                ))
            })
            .children(
                folders
                    .iter()
                    .enumerate()
                    .map(|(index, path)| self.recent(index, path, true, cx)),
            )
            .children(
                files
                    .iter()
                    .enumerate()
                    .map(|(index, path)| self.recent(index, path, false, cx)),
            );
        let title = row().gap(u(16.)).child(logo(52., cx)).child(
            column()
                .gap(u(3.))
                .child(text("Clover Notebook", 27., look.fg).font_weight(FontWeight::BOLD))
                .child(text(t("C and C++, ready when you are"), 14., look.muted)),
        );
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(c(look.bg))
            .when(look.art, |page| {
                page.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .w_full()
                        .h(relative(0.42))
                        .child(self.art.clone()),
                )
            })
            .child(
                div()
                    .id("start")
                    .absolute()
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        column()
                            .mx_auto()
                            .w_full()
                            .max_w(u(920.))
                            .px(u(32.))
                            .pt(u(56.))
                            .pb(u(40.))
                            .gap(u(36.))
                            .child(title)
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_start()
                                    .gap(u(36.))
                                    .child(start)
                                    .child(recent),
                            ),
                    ),
            )
    }
}
