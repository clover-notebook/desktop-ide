//! The window about sync: what goes to the other computers, and what can come here.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_sync::REPOSITORY;
use clover_sync::run::Other;
use clover_sync::state::Synced;
use clover_words::{plural, t};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, WindowExt};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::sync::{Sync, Wanted};
use crate::widgets::Titled;
use crate::widgets::{
    Reachable, column, heading, hint, icon, icon_button, paragraph, quiet_button, row, text,
};

pub enum Choice {
    /// Bring this project to this computer.
    Get(Other),
    Open(PathBuf),
}

type Choose = dyn Fn(Choice, &mut Window, &mut App);

/// A switch with its name and what it does.
struct Line {
    id: &'static str,
    name: String,
    words: String,
    is_on: bool,
    is_possible: bool,
}

struct SyncForm {
    sync: Entity<Sync>,
    /// The one that is open.
    folder: Option<PathBuf>,
    choose: Rc<Choose>,
}

pub fn open(
    sync: Entity<Sync>,
    folder: Option<PathBuf>,
    choose: impl Fn(Choice, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    sync.update(cx, Sync::look);
    let form = cx.new(|cx| {
        cx.observe(&sync, |_, _, cx| cx.notify()).detach();
        SyncForm {
            sync,
            folder,
            choose: Rc::new(choose),
        }
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .w(px(560. * zoom(cx)))
            .titled(t("Sync with your other computers"))
            .child(form.clone())
    });
}

/// "Synced 3 minutes ago", for the window and the panel.
pub fn words_about(sync: &Sync, cx: &App) -> (String, bool) {
    if let Some(problem) = &sync.problem {
        return (problem.clone(), true);
    }
    if sync.is_working() {
        return (t("Syncing…").into(), false);
    }
    if !sync.is_signed_in(cx) {
        return (t("Sign in to GitHub first").into(), false);
    }
    if !sync.state().is_on() {
        return (t("Off").into(), false);
    }
    let words = match sync.last.map(|last| last.elapsed().as_secs() / 60) {
        None => t("Waiting for GitHub").into(),
        Some(0) => t("Up to date").into(),
        Some(minutes) => plural(
            minutes as usize,
            "Up to date {count} minute ago",
            "Up to date {count} minutes ago",
            &[],
        ),
    };
    (words, false)
}

fn name_of(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

impl SyncForm {
    fn choice(&self, choice: Choice, window: &mut Window, cx: &mut App) {
        window.close_dialog(cx);
        let choose = self.choose.clone();
        window.defer(cx, move |window, cx| choose(choice, window, cx));
    }

    fn line(
        line: Line,
        change: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = look(cx).clone();
        row()
            .gap(u(12.))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(u(2.))
                    .child(text(line.name, 13.5, look.fg).truncate())
                    .child(paragraph(line.words, 12.5, look.muted)),
            )
            .child(
                Switch::new(line.id)
                    .checked(line.is_on)
                    .disabled(!line.is_possible)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| change(this, *on, cx))),
            )
    }

    fn render_here(&self, synced: &Synced, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let folder = synced.folder.clone();
        let report = &self.sync.read(cx).report;
        let problem = report.problems.iter().find(|(path, _)| *path == folder);
        let left_out = report.left_out.get(&folder);
        let place = folder.display().to_string();
        let detail = match (problem, left_out) {
            (Some((_, why)), _) => paragraph(why.clone(), 12., look.bad),
            (None, Some(names)) => {
                let count = names.len();
                let words = match count {
                    1 => t!("{names} stays only on one side", names = names[0]),
                    _ => t!(
                        "{names} and {count} more stay only on one side",
                        names = names[0],
                        count = count - 1
                    ),
                };
                text(words, 12., look.warn).truncate()
            }
            _ => text(place.clone(), 12., look.muted).truncate(),
        };
        let tip = match left_out {
            Some(names) => t!(
                "Links, files over 4 MB and names that not every system allows aren't synced: {names}",
                names = names
                    .iter()
                    .take(12)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            None => t!("Open {place}", place),
        };
        let (hover, opened, stopped) = (c(look.hover), folder.clone(), folder.clone());
        row()
            .gap(u(4.))
            .child(
                row()
                    .id(SharedString::from(format!("open {place}")))
                    .role(Role::Button)
                    .reachable(cx)
                    .aria_label(synced.name.clone())
                    .flex_1()
                    .min_w_0()
                    .px(u(8.))
                    .py(u(6.))
                    .gap(u(10.))
                    .rounded(u(8.))
                    .hover(move |style| style.bg(hover))
                    .tooltip(hint(tip))
                    .child(icon("folder", 15., look.muted))
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .child(text(synced.name.clone(), 13., look.fg).truncate())
                            .child(detail),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choice(Choice::Open(opened.clone()), window, cx);
                    })),
            )
            .child(
                icon_button(
                    SharedString::from(format!("stop {place}")),
                    "x",
                    t("Stop syncing it. It stays here and on GitHub."),
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let stop = Wanted::Stop(stopped.clone());
                    this.sync.update(cx, |sync, cx| sync.want(stop, cx));
                })),
            )
            .into_any_element()
    }

    fn render_other(&self, other: &Other, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let files = plural(other.files, "{count} file", "{count} files", &[]);
        let chosen = other.clone();
        row()
            .px(u(8.))
            .py(u(6.))
            .gap(u(10.))
            .child(icon("cloud-download", 15., look.muted))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(text(other.name.clone(), 13., look.fg).truncate())
                    .child(text(files, 12., look.muted)),
            )
            .child(
                quiet_button(
                    SharedString::from(format!("get {}", other.id)),
                    "",
                    t("Get it…"),
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choice(Choice::Get(chosen.clone()), window, cx);
                })),
            )
            .into_any_element()
    }
}

impl Render for SyncForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let sync = self.sync.read(cx);
        let (words, is_bad) = words_about(sync, cx);
        let (is_working, has_page) = (sync.is_working(), sync.page(cx));
        let has_settings = sync.state().has_settings;
        let is_on = sync.state().is_on();
        let here: Vec<_> = sync.state().folders.clone();
        let others = sync.report.others.clone();
        let open = self.folder.clone().map(|folder| {
            let is_on = sync.state().of(&folder).is_some();
            let problem = sync.problem_with(&folder).filter(|_| !is_on);
            (folder, is_on, problem)
        });
        let settings_problem = sync.report.problems.iter().find_map(|(path, why)| {
            let is_folder = here.iter().any(|it| it.folder == *path);
            (!is_folder).then(|| format!("{}: {why}", name_of(path)))
        });
        let head = row()
            .gap(u(8.))
            .child(div().flex_1().min_w_0().child(paragraph(
                words,
                12.5,
                if is_bad { look.bad } else { look.soft },
            )))
            .children(has_page.map(|page| {
                quiet_button("sync-page", "external-link", t("See it on GitHub"), cx)
                    .on_click(move |_, _, cx| cx.open_url(&page))
            }))
            .when(is_on && !is_working, |head| {
                head.child(
                    quiet_button("sync-now", "refresh-cw", t("Sync now"), cx)
                        .on_click(cx.listener(|this, _, _, cx| this.sync.update(cx, Sync::look))),
                )
            });
        let project = open.map(|(folder, is_on, problem)| {
            let words = problem.clone().unwrap_or_else(|| {
                t("All its files, except what tools made, such as the build folder.").into()
            });
            let name = t!("The open project, {name}", name = name_of(&folder));
            let change = move |this: &mut Self, on: bool, cx: &mut Context<Self>| {
                let wanted = match on {
                    true => Wanted::Share(Synced {
                        name: name_of(&folder),
                        folder: folder.clone(),
                        ..Synced::default()
                    }),
                    false => Wanted::Stop(folder.clone()),
                };
                this.sync.update(cx, |sync, cx| sync.want(wanted, cx));
            };
            let line = Line {
                id: "sync-project",
                name,
                words,
                is_on,
                is_possible: problem.is_none(),
            };
            Self::line(line, change, cx)
        });
        let line = Line {
            id: "sync-settings",
            name: t("Settings and snippets").into(),
            words: settings_problem.unwrap_or_else(|| {
                t("Themes, shortcuts, the editor and more. The size of the interface and paths, such as that of your compiler, stay as they are on each computer.").into()
            }),
            is_on: has_settings,
            is_possible: true,
        };
        let settings = Self::line(
            line,
            |this, on, cx| {
                this.sync
                    .update(cx, |sync, cx| sync.want(Wanted::Settings(on), cx));
            },
            cx,
        );
        let here: Vec<_> = here.iter().map(|it| self.render_here(it, cx)).collect();
        let others: Vec<_> = others.iter().map(|it| self.render_other(it, cx)).collect();
        let part = |words: &str, lines: Vec<AnyElement>, cx: &App| {
            (!lines.is_empty()).then(|| {
                column()
                    .gap(u(4.))
                    .child(heading(words, cx))
                    .children(lines)
            })
        };
        let lists = column()
            .id("synced")
            .max_h(u(280.))
            .overflow_y_scroll()
            .gap(u(14.))
            .children(part(t("Synced on this computer"), here, cx))
            .children(part(t("On your other computers"), others, cx));
        column()
            .gap(u(16.))
            .child(paragraph(
                t!("What you choose is kept in the private repository {REPOSITORY} of your own GitHub account. Clover Notebook in the browser uses the same one, so you can go on there too.", REPOSITORY),
                13.,
                look.soft,
            ))
            .children(project)
            .child(settings)
            .child(lists)
            .child(div().h(px(1.)).bg(c(look.line)))
            .child(head)
    }
}
