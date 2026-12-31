//! What the app shows while no file is open.

use std::path::{Path, PathBuf};

use clover_settings::commands::Command;
use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::{prelude::*, *};

use crate::art::SceneKind;
use crate::art::view::ArtView;
use crate::look::{Look, c, look, u};
use crate::news::{self, NEWS};
use crate::places;
use crate::preferences::{Do, shortcut};
use crate::tour::{Spot, blue, mark};
use crate::updates::Version;
use crate::widgets::{Reachable, column, heading, icon, logo, medium, paragraph, row, text};

/// So much of both fits beside the other columns without scrolling.
const RECENT: usize = 9;
const COLUMN: f32 = 280.;

pub enum StartEvent {
    NewProgram { cpp: bool },
    OpenFolder(PathBuf),
    OpenFile(PathBuf),
}

pub struct StartPage {
    pub folders: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
    /// A newer version of the app.
    pub newer: Option<Version>,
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
            newer: None,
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
            .reachable(cx)
            .aria_label(title)
            .gap(u(10.))
            .h(u(54.))
            .px(u(10.))
            .rounded(u(11.))
            .bg(c(look.panel))
            .border_1()
            .border_color(c(look.edge))
            .hover(move |style| style.bg(hover))
            .child(
                row()
                    .justify_center()
                    .size(u(30.))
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
            .reachable(cx)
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
        .gap(u(8.))
        .child(one.flex_1().min_w_0())
        .child(other.flex_1().min_w_0())
}

/// One of the columns, which go below each other in a narrow window.
fn part(words: &str, cx: &App) -> Div {
    column()
        .flex_1()
        .min_w(u(COLUMN))
        .gap(u(8.))
        .child(heading(words, cx).pb(u(4.)))
}

fn does(command: Command) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |_, window, cx| window.dispatch_action(Box::new(Do(command)), cx)
}

impl StartPage {
    /// Everything that begins or opens something.
    fn render_start(&self, look: &Look, cx: &mut Context<Self>) -> Div {
        let color = look.accent;
        let keys = |command| shortcut(command, cx).unwrap_or_default();
        let new = |cpp| {
            cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(StartEvent::NewProgram { cpp }))
        };
        let programs = pair(
            self.card(
                "new-c",
                "file-plus-corner",
                t("C program"),
                t("One file"),
                color,
                cx,
            )
            .on_click(new(false)),
            self.card(
                "new-cpp",
                "file-plus-corner",
                t("C++ program"),
                t("One file"),
                color,
                cx,
            )
            .on_click(new(true)),
        );
        let about = t("Code and text");
        let notebooks = pair(
            self.card(
                "new-c-notebook",
                "notebook-text",
                t("C notebook"),
                about,
                color,
                cx,
            )
            .on_click(does(Command::NewNotebook)),
            self.card(
                "new-cpp-notebook",
                "notebook-text",
                t("C++ notebook"),
                about,
                color,
                cx,
            )
            .on_click(does(Command::NewCppNotebook)),
        );
        let project = self.card(
            "new-project",
            "folder-plus",
            t("New project"),
            t("Program, game, app or library"),
            color,
            cx,
        );
        let (folder, file) = (keys(Command::OpenFolder), keys(Command::OpenFile));
        let open = pair(
            self.card(
                "open-folder",
                "folder-open",
                t("Open folder"),
                folder,
                color,
                cx,
            )
            .on_click(does(Command::OpenFolder)),
            self.card("open-file", "file", t("Open file"), file, color, cx)
                .on_click(does(Command::OpenFile)),
        );
        let github = self.card(
            "from-github",
            "folder-git-2",
            t("From GitHub"),
            t("Your repositories, and everybody's"),
            color,
            cx,
        );
        part(t("Start"), cx)
            .child(
                column()
                    .relative()
                    .gap(u(8.))
                    .child(programs)
                    .child(notebooks)
                    .children(mark(Spot::NewFiles, cx)),
            )
            .child(project.on_click(does(Command::NewProject)))
            .child(open)
            .child(github.on_click(does(Command::GitHubPanel)))
    }

    fn render_recent(&self, look: &Look, cx: &mut Context<Self>) -> Div {
        // Many folders must not push out the files.
        let files = self.files.len().min(RECENT / 2);
        let folders: Vec<_> = self.folders.iter().take(RECENT - files).cloned().collect();
        let files = self.files.iter().take(RECENT - folders.len());
        let files: Vec<_> = files.cloned().collect();
        let nothing = folders.is_empty() && files.is_empty();
        // In a low window the drawing reaches up here.
        let mut list = part(t("Recent"), cx)
            .gap(u(2.))
            .rounded(u(8.))
            .bg(c(look.bg));
        if nothing {
            list = list.child(
                column()
                    .items_center()
                    .justify_center()
                    .gap(u(12.))
                    .h(u(178.))
                    .px(u(24.))
                    .rounded(u(11.))
                    .border_1()
                    .border_dashed()
                    .border_color(c(look.edge))
                    .child(icon("clock", 22., look.hint))
                    .child(
                        paragraph(t("What you open shows up here."), 13., look.muted).text_center(),
                    ),
            );
        }
        for (index, path) in folders.iter().enumerate() {
            list = list.child(self.recent(index, path, true, cx));
        }
        if !folders.is_empty() && !files.is_empty() {
            list = list.child(div().h(u(1.)).my(u(6.)).mx(u(10.)).bg(c(look.line)));
        }
        for (index, path) in files.iter().enumerate() {
            list = list.child(self.recent(index, path, false, cx));
        }
        list
    }

    /// How the app works, never how C does.
    fn render_learn(&self, look: &Look, cx: &mut Context<Self>) -> Div {
        let blue = blue(look);
        let run = shortcut(Command::Run, cx).unwrap_or_default();
        let first = self.card(
            "tutorial",
            "graduation-cap",
            t("Source file tutorial"),
            t!("A small program, run it with {run}", run),
            blue,
            cx,
        );
        let second = self.card(
            "notebook-tutorial",
            "graduation-cap",
            t("Notebook tutorial"),
            t("Notes, code and results on one page"),
            blue,
            cx,
        );
        let green = look.accent;
        let tour = self.card(
            "tour",
            "map",
            t("Guided tour"),
            t("Where everything is, in a minute"),
            green,
            cx,
        );
        let shortcuts = self.card(
            "shortcuts",
            "keyboard",
            t("Shortcuts"),
            t("See them all and change any"),
            green,
            cx,
        );
        let settings = self.card(
            "settings",
            "settings",
            t("Settings"),
            t("Themes, fonts, compiler and more"),
            green,
            cx,
        );
        part(t("Learn"), cx)
            .child(first.on_click(does(Command::Tutorial)))
            .child(second.on_click(does(Command::NotebookTutorial)))
            .child(tour.on_click(does(Command::Tour)))
            .child(shortcuts.on_click(does(Command::Shortcuts)))
            .child(settings.on_click(does(Command::Settings)))
    }

    fn render_news(&self, look: &Look, cx: &mut Context<Self>) -> Div {
        let link = |id: &'static str, words: SharedString| {
            div()
                .id(id)
                .role(Role::Link)
                .reachable(cx)
                .aria_label(words.clone())
                .cursor_pointer()
                .child(text(words, 12.5, look.accent))
        };
        let newer = self.newer.map(|version| {
            link("newer", t!("Version {version} is out", version).into())
                .on_click(does(Command::LookForUpdates))
        });
        let all = link("all-news", t("See all").into());
        let cards = NEWS.iter().take(3).enumerate().map(|(at, news)| {
            let hover = c(look.hover);
            column()
                .id(("news", at))
                .role(Role::Button)
                .reachable(cx)
                .aria_label(news.title)
                .flex_1()
                .min_w(u(COLUMN))
                .rounded(u(11.))
                .overflow_hidden()
                .bg(c(look.panel))
                .border_1()
                .border_color(c(look.edge))
                .hover(move |style| style.bg(hover))
                .child(news.banner(80., cx).rounded_t(u(10.)))
                .child(
                    column()
                        .gap(u(4.))
                        .px(u(14.))
                        .pt(u(10.))
                        .pb(u(13.))
                        .child(
                            row()
                                .gap(u(8.))
                                .child(
                                    text(news.title, 13.5, look.fg)
                                        .font_weight(medium())
                                        .min_w_0()
                                        .truncate(),
                                )
                                .child(text(news.version, 11., look.hint).flex_none()),
                        )
                        .child(paragraph(news.text, 12.5, look.muted)),
                )
                .on_click(move |_, window, cx| news::show(at, window, cx))
        });
        column()
            .gap(u(12.))
            .child(
                row()
                    .gap(u(16.))
                    .child(heading(t("What's new"), cx))
                    .children(newer)
                    .child(div().flex_1())
                    .child(all.on_click(|_, window, cx| news::show(0, window, cx))),
            )
            .child(
                row()
                    .flex_wrap()
                    .items_stretch()
                    .gap(u(24.))
                    .children(cards),
            )
    }
}

impl Render for StartPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let title = row().gap(u(16.)).child(logo(48., cx)).child(
            column()
                .gap(u(3.))
                .child(text("Clover Notebook", 25., look.fg).font_weight(FontWeight::BOLD))
                .child(text(t("C and C++, ready when you are"), 14., look.muted)),
        );
        let columns = row()
            .flex_wrap()
            .items_start()
            .gap_x(u(24.))
            .gap_y(u(32.))
            .child(self.render_start(&look, cx))
            .child(self.render_recent(&look, cx))
            .child(self.render_learn(&look, cx));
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
                            .max_w(u(1120.))
                            .px(u(32.))
                            .pt(u(44.))
                            .pb(u(40.))
                            .gap(u(32.))
                            .child(title)
                            .child(columns)
                            .child(self.render_news(&look, cx)),
                    ),
            )
    }
}
