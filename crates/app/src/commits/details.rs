//! The selected commit: its whole message and the files that it changed.

use std::sync::Arc;

use clover_git::log::{Commit, Details, Touched};
use clover_words::{plural, t};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{prelude::*, *};

use super::{Commits, CommitsEvent, WIDE, names, time};
use crate::git_panel::color_of;
use crate::history_panel::{clock, day};
use crate::look::{c, look, u};
use crate::sides::Sides;
use crate::widgets::{Reachable, column, file_icon, hint, icon, paragraph, row, text};

/// A commit can touch every file. Nobody reads more than this here.
const MOST_FILES: usize = 1000;

impl Commits {
    pub(super) fn render_details(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let commit = self.shown.get(self.position()?)?.commit.clone();
        // The one before stays until the next is read, so that nothing flickers.
        let (id, details) = self.details.as_ref()?;
        let details = details.as_ref().ok().filter(|_| *id == commit.id);
        let failed = match &self.details {
            Some((id, Err(problem))) if *id == commit.id => {
                Some(paragraph(problem.clone(), 12.5, look.bad))
            }
            _ => None,
        };
        let (title, rest) = match details {
            Some(details) => details
                .message
                .split_once('\n')
                .unwrap_or((&details.message, "")),
            None => (commit.subject.as_str(), ""),
        };
        let when = time(commit.when);
        let short = commit.short().to_owned();
        let copied = commit.id.clone();
        let (this, menu_of) = (cx.entity(), commit.clone());
        let about = column()
            .p(u(16.))
            .gap(u(8.))
            .child(paragraph(title.to_owned(), 15., look.fg).font_weight(FontWeight::SEMIBOLD))
            .children(
                (!rest.trim().is_empty())
                    .then(|| paragraph(rest.trim().to_owned(), 13., look.soft)),
            )
            .child(paragraph(
                format!("{}, {}, {}", commit.author, day(when), clock(when)),
                12.5,
                look.muted,
            ))
            .child(
                row()
                    .flex_wrap()
                    .gap(u(6.))
                    .child(
                        row()
                            .id("copy-id")
                            .role(Role::Button)
                            .reachable(cx)
                            .aria_label(t("Copy the id"))
                            .h(u(20.))
                            .px(u(6.))
                            .gap(u(5.))
                            .rounded(u(5.))
                            .bg(c(look.hover))
                            .tooltip(hint(t("Copy the id")))
                            .child(text(short, 11.5, look.soft).font(look.code_font.clone()))
                            .child(icon("copy", 11., look.hint))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            }),
                    )
                    .children(names(&commit.names, cx)),
            )
            .children(failed);
        Some(
            column()
                .id("commit-details")
                .flex_none()
                .map(|place| {
                    if self.width >= WIDE {
                        let place = place.w(relative(0.34)).max_w(u(460.));
                        place.h_full().border_start()
                    } else {
                        place.w_full().h(relative(0.42)).border_t_1()
                    }
                })
                .overflow_y_scroll()
                .border_color(c(look.edge))
                .bg(c(look.side))
                .child(about)
                .children(details.map(|details| self.render_files(&commit, details, cx)))
                .context_menu(move |menu, _, cx| Self::menu(&this, &menu_of, menu, cx))
                .into_any_element(),
        )
    }

    fn render_files(&self, commit: &Arc<Commit>, details: &Details, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let count = details.files.len();
        let words = match count {
            0 => t("No file changed").to_owned(),
            count => plural(count, "{count} file", "{count} files", &[]),
        };
        let more = count.saturating_sub(MOST_FILES);
        let files = details.files.iter().take(MOST_FILES).enumerate();
        column()
            .pb(u(14.))
            .child(
                row()
                    .px(u(16.))
                    .py(u(6.))
                    .border_t_1()
                    .border_color(c(look.edge))
                    .child(text(words, 12., look.muted)),
            )
            .children(files.map(|(at, file)| self.render_file(at, commit, file, cx)))
            .children((more > 0).then(|| {
                div()
                    .px(u(16.))
                    .child(text(t!("And {more} more", more), 12., look.muted))
            }))
    }

    fn render_file(
        &self,
        at: usize,
        commit: &Arc<Commit>,
        file: &Touched,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let (folder, name) = file.name.rsplit_once('/').unwrap_or(("", &file.name));
        let color = color_of(file.kind, &look);
        let is_subject = self.subject.as_ref().is_some_and(|it| it.name == file.name);
        let tip = match &file.before {
            Some(before) => t!("{before} is now {name}", before, name = file.name),
            None => file.name.clone(),
        };
        let (commit, clicked) = (commit.clone(), file.clone());
        row()
            .id(("touched", at))
            .role(Role::Button)
            .reachable(cx)
            .aria_label(file.name.clone())
            .h(u(27.))
            .w_full()
            .flex_none()
            .px(u(16.))
            .gap(u(8.))
            .overflow_hidden()
            .when(is_subject, |line| line.bg(c(look.pick)))
            .hover(move |style| style.bg(hover))
            .tooltip(hint(tip))
            .child(file_icon(name, 14., cx))
            .child(text(name.to_owned(), 13., look.fg).flex_none())
            .child(
                text(folder.to_owned(), 12., look.hint)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(text(file.kind.letter(), 11., color).font(look.code_font.clone()))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(CommitsEvent::Compare(commit.clone(), clicked.clone()));
            }))
            .into_any_element()
    }
}
