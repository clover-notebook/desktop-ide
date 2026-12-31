//! Other folders of the repository, and repositories inside of it.

use clover_git::submodules::{State, Submodule};
use clover_git::worktrees::Worktree;
use clover_words::t;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{prelude::*, *};

use super::{GitPanel, GitPanelEvent, LINE, note};
use crate::look::{c, look, u};
use crate::sides::Sides;
use crate::widgets::menu_item;
use crate::widgets::{
    Reachable, column, heading, hint, icon, icon_button, quiet_button, row, text,
};

fn name_of(folder: &Worktree) -> String {
    let name = folder.folder.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// What to say about a repository inside of this one, if anything.
fn news_of(submodule: &Submodule) -> Option<&'static str> {
    match (submodule.state, submodule.has_changes) {
        (State::Missing, _) => Some(t("not here yet")),
        (State::Elsewhere, true) => Some(t("moved, changed")),
        (State::Elsewhere, false) => Some(t("moved")),
        (State::AsNoted, true) => Some(t("changed")),
        (State::AsNoted, false) => None,
    }
}

impl GitPanel {
    /// The folders of this repository, below the list of branches. Nothing if this is
    /// the only one.
    pub(super) fn render_folders(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let folders = self.git.read(cx).picture().folders.clone();
        if folders.is_empty() {
            return None;
        }
        let head = div()
            .px(u(14.))
            .pt(u(10.))
            .pb(u(4.))
            .child(heading(t("Folders of this repository"), cx));
        let lines = folders.into_iter().enumerate();
        let lines: Vec<_> = lines
            .map(|(index, folder)| self.render_folder(index, folder, cx))
            .collect();
        let place = column().flex_none().child(head).children(lines);
        Some(place.into_any_element())
    }

    fn render_folder(&self, index: usize, folder: Worktree, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let name = name_of(&folder);
        let branch = match &folder.branch {
            _ if folder.is_gone => t("deleted").to_owned(),
            Some(branch) => branch.clone(),
            None => t("a commit").to_owned(),
        };
        let (sign, color) = match (folder.is_here, folder.is_gone) {
            (true, _) => (icon("check", 14., look.accent), look.fg),
            (_, true) => (icon("folder", 14., look.hint), look.hint),
            _ => (icon("folder", 14., look.muted), look.soft),
        };
        let this = cx.entity();
        let clicked = folder.clone();
        row()
            .id(("folder", index))
            .role(Role::Button)
            .reachable(cx)
            .aria_label(format!("{name}, {branch}"))
            .h(u(LINE))
            .w_full()
            .flex_none()
            .px(u(14.))
            .gap(u(8.))
            .overflow_hidden()
            .hover(move |style| style.bg(hover))
            .child(sign)
            .child(text(name, 13., color).flex_1().min_w_0().truncate())
            .child(
                text(branch, 12., look.muted)
                    .max_w(relative(0.5))
                    .truncate(),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if clicked.is_gone {
                    cx.emit(GitPanelEvent::ForgetFolders);
                } else if !clicked.is_here {
                    this.branches = false;
                    cx.emit(GitPanelEvent::OpenFolder(clicked.folder.clone()));
                }
                cx.notify();
            }))
            .context_menu(move |menu, _, _| {
                let send = |words: &'static str, event: fn(Worktree) -> GitPanelEvent| {
                    let (this, folder) = (this.clone(), folder.clone());
                    menu_item(words).on_click(move |_, _, cx| {
                        this.update(cx, |_, cx| cx.emit(event(folder.clone())));
                    })
                };
                let mut menu = menu;
                if folder.is_gone {
                    return menu.item(send(t("Forget it"), |_| GitPanelEvent::ForgetFolders));
                }
                if !folder.is_here {
                    menu = menu.item(send(t("Open"), |folder| {
                        GitPanelEvent::OpenFolder(folder.folder)
                    }));
                }
                if !folder.is_here && !folder.is_main {
                    menu = menu.item(send(t("Remove…"), GitPanelEvent::RemoveFolder));
                }
                let path = folder.folder.to_string_lossy().into_owned();
                menu.item(menu_item(t("Copy path")).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                }))
            })
            .into_any_element()
    }

    /// Repositories inside of this one. Opens by itself while one needs something.
    pub(super) fn render_submodules(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let all = self.git.read(cx).picture().submodules.clone();
        if all.is_empty() {
            return None;
        }
        let needs = |submodule: &&Submodule| submodule.state != State::AsNoted;
        let is_open = self
            .submodules
            .unwrap_or_else(|| all.iter().any(|it| needs(&it)));
        let sign = if is_open {
            "chevron-down"
        } else {
            "chevron-right"
        };
        let head = row()
            .id("submodules")
            .role(Role::Button)
            .reachable(cx)
            .aria_label(t("Repositories inside this one"))
            .h(u(32.))
            .flex_none()
            .px(u(12.))
            .gap(u(8.))
            .hover(move |style| style.bg(hover))
            .child(icon(sign, 13., look.muted))
            .child(icon("boxes", 14., look.muted))
            .child(text(t("Repositories inside"), 13., look.soft).flex_1())
            .child(text(all.len().to_string(), 12., look.muted))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.submodules = Some(!is_open);
                cx.notify();
            }));
        let missing: Vec<_> = all
            .iter()
            .filter(|submodule| submodule.state == State::Missing)
            .map(|submodule| submodule.name.clone())
            .collect();
        let offer = (!missing.is_empty()).then(|| {
            let words = match &missing[..] {
                [name] => t!("The files of {name} aren't on this computer yet.", name),
                all => t!(
                    "{count} of them aren't on this computer yet.",
                    count = all.len()
                ),
            };
            let button = quiet_button("bring-all", "cloud-download", t("Download"), cx).on_click(
                cx.listener(move |_, _, _, cx| {
                    cx.emit(GitPanelEvent::BringSubmodules(missing.clone()));
                }),
            );
            column()
                .gap(u(4.))
                .pb(u(8.))
                .child(note(&words, cx))
                .child(row().px(u(14.)).child(button))
        });
        let lines: Vec<_> = if is_open {
            let lines = all.into_iter().enumerate();
            lines
                .map(|(index, submodule)| self.render_submodule(index, submodule, cx))
                .collect()
        } else {
            Vec::new()
        };
        Some(
            column()
                .id("submodules-place")
                .flex_none()
                .max_h(relative(0.35))
                .overflow_y_scroll()
                .border_t_1()
                .border_color(c(look.edge))
                .child(head)
                .when(is_open, |place| {
                    place.children(offer).children(lines).pb(u(6.))
                })
                .into_any_element(),
        )
    }

    fn render_submodule(
        &self,
        index: usize,
        submodule: Submodule,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let is_missing = submodule.state == State::Missing;
        let bring = (submodule.state == State::Elsewhere).then(|| {
            let name = submodule.name.clone();
            icon_button(
                ("bring-one", index),
                "archive-restore",
                t("Bring it to the commit that is noted here"),
                cx,
            )
            .size(u(24.))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(GitPanelEvent::BringSubmodules(vec![name.clone()]));
            }))
        });
        let about = if is_missing {
            submodule.name.clone()
        } else {
            t!(
                "{name}: click to open it as a project of its own",
                name = submodule.name
            )
        };
        let folder = submodule.folder.clone();
        row()
            .id(("submodule", index))
            .role(Role::Button)
            .reachable(cx)
            .aria_label(submodule.name.clone())
            .tooltip(hint(about))
            .h(u(LINE))
            .w_full()
            .flex_none()
            .ps(u(33.))
            .pe(u(8.))
            .gap(u(8.))
            .overflow_hidden()
            .hover(move |style| style.bg(hover))
            .child(
                text(submodule.name.clone(), 13., look.fg)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .children(news_of(&submodule).map(|words| text(words, 12., look.warn).flex_none()))
            .children(bring)
            .when(!is_missing, |line| {
                line.on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(GitPanelEvent::OpenFolder(folder.clone()));
                }))
            })
            .into_any_element()
    }
}
