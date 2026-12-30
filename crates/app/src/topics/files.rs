//! What a pull request changes, with remarks between the lines, and its checks.

use std::fmt::Write;
use std::path::Path;

use clover_github::topics::{Changed, Check, Outcome, Page, Remark, Side, Thread};
use clover_words::{plural, t};
use gpui_kit::component::diff::{
    Diff, DiffAnnotation, DiffFile, DiffHunkSeparator, DiffLinePosition, DiffLineRange,
    DiffParseOptions, DiffSide,
};
use gpui_kit::component::input::Textarea;
use gpui_kit::{prelude::*, *};

use super::is_signed_in;
use super::page::{Draft, TopicPage};
use crate::look::{c, look, u};
use crate::preferences::settings;
use crate::widgets::{Reachable, column, icon, main_button, paragraph, quiet_button, row, text};

/// A file as the view of changes wants it. GitHub leaves out the head of its patch.
pub(super) fn readable(changed: &Changed) -> DiffFile {
    let before = changed.before.as_ref().unwrap_or(&changed.name);
    let (old, new) = (
        quoted(&format!("a/{before}")),
        quoted(&format!("b/{}", changed.name)),
    );
    let mut head = format!("diff --git {old} {new}\n");
    if changed.before.is_some() {
        let (from, to) = (quoted(before), quoted(&changed.name));
        let _ = write!(head, "rename from {from}\nrename to {to}\n");
    }
    if changed.is_new {
        head.push_str("new file mode 100644\n");
    }
    if changed.is_gone {
        head.push_str("deleted file mode 100644\n");
    }
    let patch = changed.patch.as_ref().map(|patch| {
        let old = if changed.is_new { "/dev/null" } else { &old };
        let new = if changed.is_gone { "/dev/null" } else { &new };
        format!("{head}--- {old}\n+++ {new}\n{patch}\n")
    });
    let language = crate::document::language_name(
        Path::new(&changed.name),
        changed.patch.as_deref().unwrap_or_default(),
    );
    let parse = |patch: &str| {
        let options = DiffParseOptions::new().truncated_hunks(true);
        let files = DiffFile::parse_with(patch, options).ok()?;
        files.into_iter().next()
    };
    let file = patch
        .and_then(|patch| parse(&patch))
        .or_else(|| parse(&head));
    // The head alone is always right, except for names that nobody has.
    file.unwrap_or_else(|| DiffFile::unchanged(changed.name.clone(), ""))
        .with_language(language)
}

/// A name as Git writes it when it has special letters.
fn quoted(name: &str) -> String {
    let name = name.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", name.replace('\n', "\\n"))
}

fn side(side: DiffSide) -> Side {
    match side {
        DiffSide::Original => Side::Before,
        DiffSide::Modified => Side::After,
    }
}

fn position(path: &str, line: u64, side: Side) -> DiffLinePosition {
    let side = match side {
        Side::Before => DiffSide::Original,
        Side::After => DiffSide::Modified,
    };
    let line = usize::try_from(line).unwrap_or(usize::MAX);
    DiffLinePosition::new(path.to_owned(), side, line)
}

/// A new remark about the chosen lines.
fn remark(range: &DiffLineRange) -> Remark {
    let line = |line: usize| line as u64;
    let first = (line(range.start()), side(range.side()));
    let last = (line(range.end()), side(range.end_side()));
    Remark {
        path: range.path().to_string(),
        line: last.0,
        side: last.1,
        from: (first != last).then_some(first),
        text: String::new(),
    }
}

/// What stands below a line.
#[derive(Clone, Copy)]
enum Note {
    Thread(usize),
    Draft(usize),
}

impl TopicPage {
    pub(super) fn scroll_to(
        &mut self,
        path: &str,
        line: Option<(Side, u64)>,
        cx: &mut Context<Self>,
    ) {
        let Some(files) = &self.files else {
            self.sought = Some((path.to_owned(), line));
            return;
        };
        files.shown.update(cx, |shown, cx| {
            shown.set_file_collapsed(path, false, cx);
            match line.map(|(side, line)| position(path, line, side)) {
                Some(place) if shown.has_line(&place) => shown.scroll_to_line(place, cx),
                _ => shown.scroll_to_file(path, cx),
            }
        });
    }

    fn notes(&self) -> Vec<(DiffAnnotation, Note)> {
        let mut notes = Vec::new();
        let threads = self.page.iter().flat_map(|page| page.threads.iter());
        for (at, thread) in threads.enumerate() {
            if thread.is_old {
                continue;
            }
            let id = ("thread", at);
            let place = match thread.line {
                Some(line) => DiffAnnotation::line(id, position(&thread.path, line, thread.side)),
                None => DiffAnnotation::file(id, thread.path.clone()),
            };
            notes.push((place, Note::Thread(at)));
        }
        for (at, draft) in self.drafts.iter().enumerate() {
            let remark = &draft.remark;
            let place = position(&remark.path, remark.line, remark.side);
            let place = DiffAnnotation::line(("draft", draft.number), place);
            notes.push((place, Note::Draft(at)));
        }
        notes
    }

    pub(super) fn render_files(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let Some(files) = &self.files else {
            return div()
                .p(u(28.))
                .child(text(t("Reading the files…"), 13.5, look.muted))
                .into_any_element();
        };
        let notes = self.notes();
        let places: Vec<_> = notes.iter().map(|(place, _)| place.clone()).collect();
        let this = cx.entity();
        let (noted, asked) = (this.clone(), this);
        let may = is_signed_in(&self.github, cx);
        let muted = look.muted;
        let shown = Diff::new(&files.shown)
            .hunk_separator(DiffHunkSeparator::Metadata)
            .soft_wrap(settings(cx).editor.wrap)
            .annotations(places)
            .render_annotation(move |place, window, cx| {
                let note = notes.iter().find(|(it, _)| it.id() == place.id());
                let note = note.map(|(_, note)| *note);
                noted.update(cx, |this, cx| this.render_note_at(note, window, cx))
            })
            .notice(move |_, _, _| {
                let words = t("GitHub shows nothing here: only the name changed, it isn't text, or it is too large.");
                Some(div().p(u(14.)).child(paragraph(words, 12.5, muted)))
            })
            .when(may, |diff| {
                diff.on_add_annotation(move |range, window, cx| {
                    let remark = remark(range);
                    asked.update(cx, |this, cx| this.begin_remark(remark, window, cx));
                })
            })
            .size_full();
        let more = files.has_more.then(|| {
            let words = t!(
                "These are the first {all} files. The rest is on GitHub.",
                all = files.all.len()
            );
            div()
                .flex_none()
                .px(u(20.))
                .py(u(8.))
                .child(paragraph(words, 12.5, look.muted))
        });
        column()
            .size_full()
            .children(more)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .font(look.code_font.clone())
                    .child(shown),
            )
            .children(self.render_kept(cx))
            .into_any_element()
    }

    /// Remarks that wait for the end of the review.
    fn render_kept(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = look(cx).clone();
        let words = match self.kept().count() {
            0 => return None,
            count => plural(
                count,
                "{count} remark waits to be sent with your review.",
                "{count} remarks wait to be sent with your review.",
                &[],
            ),
        };
        let button = main_button("finish", "", t("Finish the review"), cx).on_click(cx.listener(
            |this, _, window, cx| {
                this.open_section(super::page::Section::Talk, cx);
                this.list.scroll_to_end();
                let field = this.comment.clone();
                window.defer(cx, move |window, cx| {
                    field.update(cx, |field, cx| field.focus(window, cx));
                });
            },
        ));
        Some(
            row()
                .flex_none()
                .px(u(20.))
                .py(u(10.))
                .gap(u(12.))
                .border_t_1()
                .border_color(c(look.edge))
                .bg(c(look.panel))
                .child(icon("message-square", 15., look.accent))
                .child(text(words, 13., look.soft).flex_1().min_w_0().truncate())
                .child(button),
        )
    }

    fn render_note_at(
        &mut self,
        note: Option<Note>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = match note {
            Some(Note::Thread(at)) => {
                let page = self.page.clone();
                let thread: Option<&Thread> = page.as_ref().and_then(|page| page.threads.get(at));
                thread.map(|thread| self.render_thread(thread, true, cx))
            }
            Some(Note::Draft(at)) => self
                .drafts
                .get(at)
                .map(|draft| self.render_draft(draft, cx)),
            None => None,
        };
        // The letters of the interface, and not those of the code around it.
        div()
            .w_full()
            .max_w(u(780.))
            .px(u(14.))
            .py(u(8.))
            .font_family(crate::fonts::INTERFACE_FONT)
            .whitespace_normal()
            .children(content)
            .into_any_element()
    }

    fn render_draft(&self, draft: &Draft, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let number = draft.number;
        let card = column()
            .w_full()
            .p(u(12.))
            .gap(u(10.))
            .rounded(u(10.))
            .border_1()
            .border_color(c(look.accent))
            .bg(c(look.bg));
        let drop = quiet_button(("drop", number), "", t("Remove"), cx)
            .on_click(cx.listener(move |this, _, _, cx| this.drop_remark(number, cx)));
        if draft.is_kept {
            let change = quiet_button(("change", number), "pencil", t("Change"), cx).on_click(
                cx.listener(move |this, _, window, cx| this.change_remark(number, window, cx)),
            );
            return card
                .child(text(t("Waits for your review"), 12., look.accent))
                .child(paragraph(draft.remark.text.clone(), 13.5, look.fg))
                .child(row().gap(u(8.)).child(change).child(drop))
                .into_any_element();
        }
        let about = draft.remark.from.map(|(first, _)| {
            let words = t!(
                "About the lines {first} to {line}",
                first,
                line = draft.remark.line
            );
            text(words, 12., look.muted)
        });
        let keep = main_button(("keep", number), "", t("Add to the review"), cx)
            .on_click(cx.listener(move |this, _, _, cx| this.keep_remark(number, cx)));
        card.children(about)
            .child(Textarea::new(&draft.field))
            .child(row().gap(u(8.)).child(keep).child(drop))
            .into_any_element()
    }

    pub(super) fn render_checks(&self, page: &Page, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        if page.checks.is_empty() {
            let words = t(
                "Nothing checks this pull request. With GitHub Actions, a repository can build and test every change by itself.",
            );
            return div()
                .p(u(28.))
                .child(paragraph(words, 13.5, look.muted).max_w(u(560.)))
                .into_any_element();
        }
        let line = |(at, check): (usize, &Check)| {
            let (sign, color, words) = match check.outcome {
                Outcome::Bad => ("circle-x", look.bad, "failed"),
                Outcome::Running => ("clock", look.warn, t("still runs")),
                Outcome::Good => ("circle-check", look.accent, ""),
                Outcome::Neutral => ("circle-slash", look.muted, "skipped"),
            };
            let detail = if check.detail.is_empty() {
                words.to_owned()
            } else {
                check.detail.clone()
            };
            let hover = c(look.hover);
            // Another program wrote the address.
            let page = check.page.clone().filter(|it| it.starts_with("https://"));
            row()
                .id(("check", at))
                .h(u(40.))
                .px(u(12.))
                .gap(u(10.))
                .rounded(u(8.))
                .child(icon(sign, 16., color))
                .child(text(check.name.clone(), 13.5, look.fg).truncate())
                .child(text(detail, 12.5, look.muted).flex_1().min_w_0().truncate())
                .when_some(page, |line, page| {
                    line.role(Role::Link)
                        .reachable(cx)
                        .aria_label(check.name.clone())
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .child(icon("external-link", 14., look.muted))
                        .on_click(move |_, _, cx| cx.open_url(&page))
                })
        };
        column()
            .id("checks")
            .size_full()
            .overflow_y_scroll()
            .px(u(12.))
            .py(u(12.))
            .children(page.checks.iter().enumerate().map(line))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn changed(name: &str, patch: Option<&str>) -> Changed {
        Changed {
            name: name.into(),
            before: None,
            is_new: false,
            is_gone: false,
            added: 1,
            removed: 1,
            patch: patch.map(Into::into),
        }
    }

    #[test]
    fn reads_what_github_sends() {
        let patch = "@@ -1,2 +1,2 @@ int main(void)\n one\n-two\n+three";
        let file = readable(&changed("src/été \"x\" y.c", Some(patch)));
        assert_eq!(file.path().as_ref(), "src/été \"x\" y.c");
        assert_eq!((file.additions(), file.deletions()), (1, 1));

        let new = Changed {
            is_new: true,
            ..changed(
                "a.c",
                Some("@@ -0,0 +1 @@\n+one\n\\ No newline at end of file"),
            )
        };
        assert_eq!(readable(&new).additions(), 1);
        let gone = Changed {
            is_gone: true,
            ..changed("a.c", Some("@@ -1 +0,0 @@\n-one"))
        };
        assert_eq!(readable(&gone).deletions(), 1);
        let moved = Changed {
            before: Some("old name.c".into()),
            ..changed("new name.c", None)
        };
        let moved = readable(&moved);
        assert_eq!(moved.path().as_ref(), "new name.c");
        assert_eq!(moved.original_path().unwrap().as_ref(), "old name.c");
        assert_eq!(readable(&changed("a.png", None)).path().as_ref(), "a.png");
    }
}
