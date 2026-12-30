//! The window with the numbers of a project: how many lines it has and of what.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_project::numbers::{Kind, Lines, Numbers};
use clover_settings::themes::Color;
use clover_words::{plural, t};
use gpui_kit::component::WindowExt;
use gpui_kit::{prelude::*, *};

use crate::bytes_page::grouped;
use crate::look::{Look, c, look, u, zoom};
use crate::sides::Sides;
use crate::widgets::{Reachable, Titled, column, heading, hint, row, text};

/// The largest files that are shown.
const FILES: usize = 8;

type Open = dyn Fn(&Path, &mut Window, &mut App);

struct NumbersForm {
    numbers: Numbers,
    root: Option<PathBuf>,
    open: Rc<Open>,
}

pub fn open(
    numbers: Numbers,
    root: Option<PathBuf>,
    open: impl Fn(&Path, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let form = cx.new(|_| NumbersForm {
        numbers,
        root,
        open: Rc::new(open),
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .w(px(700. * zoom(cx)))
            .titled(t("Numbers of the project"))
            .child(form.clone())
    });
}

fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::C => "C",
        Kind::Cpp => "C++",
        Kind::Headers => t("Headers"),
        Kind::Notebooks => t("Notebooks"),
        Kind::Builds => t("Build files"),
    }
}

fn color(kind: Kind, look: &Look) -> Color {
    match kind {
        Kind::C => look.func,
        Kind::Cpp => look.keyword,
        Kind::Headers => look.string,
        Kind::Notebooks => look.accent,
        Kind::Builds => look.number,
    }
}

fn number(count: usize) -> String {
    grouped(count as u64)
}

/// A bar whose parts are as wide as their share of the whole.
fn bar(parts: impl IntoIterator<Item = (usize, Hsla)>, whole: usize, height: f32) -> Div {
    let whole = whole.max(1) as f32;
    let parts = parts.into_iter().filter(|(count, _)| *count > 0);
    row()
        .w_full()
        .h(u(height))
        .gap(u(2.))
        .children(parts.map(|(count, color)| {
            div()
                .h_full()
                .min_w(u(2.))
                .rounded(u(2.))
                .w(relative(count as f32 / whole))
                .bg(color)
        }))
}

impl NumbersForm {
    fn render_table(&self, look: &Look) -> Div {
        let cell = |words: String, color| text(words, 12.5, color).w(u(88.)).flex_none().text_end();
        let line = || row().h(u(26.)).gap(u(10.));
        let heads = [t("Files"), t("Code"), t("Comments"), t("Empty lines")];
        let head = line().child(div().flex_1()).children(
            heads
                .into_iter()
                .map(|words| cell(words.to_owned(), look.hint)),
        );
        let numbers = |files: usize, lines: Lines, color| {
            [files, lines.code, lines.comments, lines.empty].map(|count| cell(number(count), color))
        };
        let groups = self.numbers.groups.iter().map(|group| {
            let sign = div()
                .size(u(9.))
                .flex_none()
                .rounded(u(2.5))
                .bg(c(color(group.kind, look)));
            line()
                .child(sign)
                .child(text(name(group.kind), 13., look.fg).flex_1().min_w_0())
                .children(numbers(group.files, group.lines, look.soft))
        });
        let whole = line()
            .border_t_1()
            .border_color(c(look.line))
            .child(text(t("Together"), 13., look.fg).flex_1().min_w_0())
            .children(numbers(
                self.numbers.files.len(),
                self.numbers.whole(),
                look.fg,
            ));
        column()
            .child(head)
            .children(groups)
            .when(self.numbers.groups.len() > 1, |table| table.child(whole))
    }

    fn render_files(&self, look: &Look, cx: &App) -> Div {
        let most = self.numbers.files.first().map_or(1, |file| file.2.all());
        let hover = c(look.hover);
        let files = self.numbers.files.iter().take(FILES).enumerate();
        let files = files.map(|(at, (path, kind, lines))| {
            let short = self
                .root
                .as_ref()
                .and_then(|root| path.strip_prefix(root).ok())
                .unwrap_or(path);
            let words = short.display().to_string();
            let count = plural(lines.all(), "{count} line", "{count} lines", &[]);
            let (open, path) = (self.open.clone(), path.clone());
            let tone = c(color(*kind, look));
            let share = [
                (lines.code, tone),
                (lines.comments, tone.opacity(0.5)),
                (lines.empty, tone.opacity(0.22)),
            ];
            row()
                .id(("large-file", at))
                .role(Role::Button)
                .reachable(cx)
                .aria_label(format!("{words}, {count}"))
                .h(u(26.))
                .px(u(8.))
                .mx(u(-8.))
                .gap(u(12.))
                .rounded(u(5.))
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .tooltip(hint(count))
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    open(&path, window, cx);
                })
                .child(text(words, 12.5, look.fg).flex_1().min_w_0().truncate())
                .child(div().w(u(220.)).flex_none().child(bar(share, most, 8.)))
                .child(
                    text(number(lines.all()), 12.5, look.soft)
                        .w(u(56.))
                        .flex_none()
                        .text_end(),
                )
        });
        column()
            .gap(u(4.))
            .child(heading(t("Largest files"), cx))
            .children(files)
    }
}

impl Render for NumbersForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let whole = self.numbers.whole();
        let groups = self.numbers.groups.iter();
        let shares = groups.map(|group| (group.lines.all(), c(color(group.kind, &look))));
        let title = row()
            .items_baseline()
            .gap(u(10.))
            .child(text(number(whole.code), 30., look.fg))
            .child(text(t("lines of code"), 14., look.muted));
        column()
            .gap(u(16.))
            .child(title)
            .child(bar(shares, whole.all(), 10.))
            .child(self.render_table(&look))
            .child(self.render_files(&look, cx))
    }
}
