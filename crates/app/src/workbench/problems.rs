//! The list of what the compiler said.

use clover_language::advice::page;
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::look::{c, look, u};
use crate::widgets::{Reachable, column, icon, paragraph, row, text, with_arrows};

/// So many are shown at once. Each can have several lines, and more would make the window
/// slow.
pub(super) const SHOWN: usize = 300;

impl Workbench {
    pub(super) fn render_problems(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let problems = self.problems(cx);
        let details = match self.runner.details.is_empty() {
            true => self.builder.read(cx).details.clone(),
            false => self.runner.details.clone(),
        };
        if problems.is_empty() && details.is_empty() {
            return row()
                .size_full()
                .justify_center()
                .gap(u(9.))
                .child(icon("circle-check", 16., look.accent))
                .child(text(t("No problems found"), 13., look.muted))
                .into_any_element();
        }
        let mut list = column()
            .id("problems")
            .size_full()
            .overflow_y_scroll()
            .py(u(6.));
        if self.runner.outdated {
            let words = t("The code changed since this build. Build again to check it.");
            list = list.child(text(words, 12., look.muted).px(u(16.)).py(u(4.)));
        }
        for (index, problem) in problems.iter().take(self.most_problems).enumerate() {
            list = list.child(self.render_problem(index, problem, cx));
        }
        if problems.len() > self.most_problems {
            let more = t!("The first {most}. Show more", most = self.most_problems);
            list = list.child(
                row()
                    .id("more-problems")
                    .role(Role::Button)
                    .reachable(cx)
                    .px(u(40.))
                    .py(u(8.))
                    .child(text(more, 12.5, look.accent))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.most_problems += SHOWN;
                        cx.notify();
                    })),
            );
        }
        if !details.is_empty() {
            list = list.child(
                paragraph(details, 12., look.muted)
                    .text_left()
                    .font(look.code_font.clone())
                    .px(u(40.))
                    .py(u(8.)),
            );
        }
        with_arrows(list, cx).into_any_element()
    }

    fn render_problem(
        &self,
        index: usize,
        problem: &Diagnostic,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let (sign, color) = match problem.severity {
            Severity::Error => ("circle-x", look.bad),
            Severity::Warning => ("triangle-alert", look.warn),
            Severity::Note => ("info", look.muted),
        };
        let place = if problem.line > 0 {
            self.problem_place(&problem.file, problem.line)
        } else {
            String::new()
        };
        let mut lines =
            column()
                .flex_1()
                .min_w_0()
                .child(paragraph(problem.message.clone(), 13., look.fg));
        // A rule of Clang-Tidy, and not an option of the compiler.
        let rule = problem.option.clone();
        if let Some((rule, page)) = rule.and_then(|rule| Some((rule.clone(), page(&rule)?))) {
            let words = text(rule.clone(), 12., look.accent)
                .id(("rule", index))
                .role(Role::Link)
                .aria_label(rule.clone())
                .reachable(cx)
                .cursor_pointer();
            let words = words
                .hover(|style| style.underline())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&page);
                });
            lines = lines.child(row().child(words));
        }
        for (step, note) in problem.notes.iter().enumerate() {
            let place = self.problem_place(&note.file, note.line) + "  ";
            let place = if note.line > 0 { place } else { String::new() };
            let words = format!("{place}{}", note.message);
            let label = words.clone();
            let words = paragraph(words, 12., look.muted);
            let note = note.clone();
            lines = lines.child(
                words
                    .id(format!("note-{index}-{step}"))
                    .role(Role::Button)
                    .aria_label(label)
                    .reachable(cx)
                    .hover(|style| style.underline())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_problem(&note, window, cx);
                    })),
            );
        }
        let shown = problem.clone();
        row()
            .id(("problem", index))
            .role(Role::Button)
            .aria_label(format!("{}, {place}", problem.message))
            .reachable(cx)
            .items_start()
            .w_full()
            .px(u(16.))
            .py(u(5.))
            .gap(u(10.))
            .hover(move |style| style.bg(hover))
            .child(div().pt(u(2.)).child(icon(sign, 14., color)))
            .child(lines)
            .child(
                text(place, 12., look.hint)
                    .font(look.code_font.clone())
                    .pt(u(2.)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open_problem(&shown, window, cx)))
            .into_any_element()
    }
}
