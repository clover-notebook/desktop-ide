//! What people said about a topic, in the order of time, and the field to answer.

use clover_github::topics::{Comment, Kind, Page, Said, Side, State, Thread, Verdict};
use clover_words::{plural, t};
use gpui_kit::component::input::Textarea;
use gpui_kit::{prelude::*, *};

use super::page::{PageEvent, Section, TopicPage};
use super::{is_signed_in, moment};
use crate::look::{c, look, u};
use crate::markdown;
use crate::widgets::{Reachable, column, icon, main_button, paragraph, quiet_button, row, text};

/// Longer lines are hard to read.
const WIDEST: f32 = 860.;
/// So many lines of the code are shown above a remark.
const EXCERPT: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// What the topic itself says.
    Text,
    Comment(usize),
    Thread(usize),
    /// GitHub has more than was read.
    More,
    Write,
}

fn parts(page: &Page) -> Vec<Part> {
    let comments = page.comments.iter().enumerate();
    let comments = comments.map(|(at, comment)| (comment.when, Part::Comment(at)));
    let threads = page.threads.iter().enumerate();
    let threads = threads.map(|(at, thread)| {
        let when = thread.comments.first().map_or(0, |first| first.when);
        (when, Part::Thread(at))
    });
    let mut said: Vec<_> = comments.chain(threads).collect();
    said.sort_by_key(|(when, _)| *when);
    let said = said.into_iter().map(|(_, part)| part);
    let more = page.has_more.then_some(Part::More);
    [Part::Text]
        .into_iter()
        .chain(said)
        .chain(more)
        .chain([Part::Write])
        .collect()
}

/// Takes out what isn't meant to be seen. Pictures become links: they can be
/// anywhere, and loading one tells its owner who reads this.
fn readable(source: &str) -> String {
    let mut readable = String::new();
    let mut is_code = false;
    let mut is_hidden = false;
    for line in source.lines() {
        let start = line.trim_start();
        if !is_hidden && (start.starts_with("```") || start.starts_with("~~~")) {
            is_code = !is_code;
        }
        if is_code {
            readable.push_str(line);
            readable.push('\n');
            continue;
        }
        let mut rest = line;
        let mut in_words = false;
        while !rest.is_empty() {
            if is_hidden {
                let Some(end) = rest.find("-->") else {
                    break;
                };
                rest = &rest[end + 3..];
                is_hidden = false;
            } else if !in_words && let Some(after) = rest.strip_prefix("<!--") {
                is_hidden = true;
                rest = after;
            } else if !in_words && let Some((alt, address, after)) = picture(rest) {
                let alt = if alt.is_empty() { t("Picture") } else { alt };
                readable.push_str(&format!("[{alt}]({address})"));
                rest = after;
            } else {
                let mut letters = rest.chars();
                if let Some(letter) = letters.next() {
                    in_words ^= letter == '`';
                    readable.push(letter);
                }
                rest = letters.as_str();
            }
        }
        readable.push('\n');
    }
    readable
}

/// A picture at the start of the text: what it shows, where it is, and the rest.
fn picture(source: &str) -> Option<(&str, &str, &str)> {
    if let Some(rest) = source.strip_prefix("![") {
        let (alt, rest) = rest.split_once("](")?;
        let (address, rest) = rest.split_once(')')?;
        let address = address.split_whitespace().next()?;
        return Some((alt, address, rest));
    }
    let (tag, rest) = source.strip_prefix("<img")?.split_once('>')?;
    let value = |name: &str| {
        let (_, value) = tag.split_once(&format!("{name}=\""))?;
        value.split_once('"').map(|(value, _)| value)
    };
    Some((value("alt").unwrap_or_default(), value("src")?, rest))
}

impl TopicPage {
    pub(super) fn count_parts(&self) -> usize {
        self.page.as_ref().map_or(0, |page| parts(page).len())
    }

    pub(super) fn render_talk(&self, cx: &mut Context<Self>) -> AnyElement {
        list(
            self.list.clone(),
            cx.processor(|this, at, window, cx| this.render_part(at, window, cx)),
        )
        .size_full()
        .into_any_element()
    }

    fn render_part(&mut self, at: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = self.page.clone() else {
            return div().into_any_element();
        };
        let parts = parts(&page);
        let muted = look(cx).muted;
        let content = match parts.get(at) {
            Some(Part::Text) => {
                let first = Comment {
                    id: 0,
                    author: page.topic.author.clone(),
                    when: page.topic.opened,
                    text: page.text.clone(),
                    said: Said::Comment,
                };
                self.render_card(&first, cx)
            }
            Some(Part::Comment(at)) => self.render_card(&page.comments[*at], cx),
            Some(Part::Thread(at)) => self.render_thread(&page.threads[*at], false, cx),
            Some(Part::More) => {
                let words = t("This conversation is very long. The rest is on GitHub.");
                paragraph(words, 13., muted).into_any_element()
            }
            Some(Part::Write) => self.render_write(&page, cx),
            None => div().into_any_element(),
        };
        row()
            .w_full()
            .justify_center()
            .px(u(20.))
            .pt(u(16.))
            .when(at + 1 == parts.len(), |part| part.pb(u(28.)))
            .child(div().w_full().max_w(u(WIDEST)).min_w_0().child(content))
            .into_any_element()
    }

    fn render_card(&self, comment: &Comment, cx: &Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let (sign, color, words) = match comment.said {
            Said::Comment => (None, look.muted, ""),
            Said::Approved => (Some("circle-check"), look.accent, t("approved this")),
            Said::WantsChanges => (Some("circle-x"), look.bad, t("wants changes")),
            Said::Reviewed => (Some("eye"), look.muted, t("reviewed this")),
            Said::Dismissed => (Some("eye"), look.muted, t("reviewed an earlier version")),
        };
        let head = row()
            .px(u(14.))
            .py(u(8.))
            .gap(u(8.))
            .children(sign.map(|sign| icon(sign, 15., color)))
            .child(
                text(comment.author.clone(), 13., look.fg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate(),
            )
            .when(!words.is_empty(), |head| {
                head.child(text(words, 13., color))
            })
            .child(text(moment(comment.when), 12.5, look.muted));
        let is_topic = comment.id == 0;
        let is_empty = comment.text.trim().is_empty();
        let shown = if is_empty && is_topic {
            Some(text(t("Nothing is written here."), 13.5, look.hint).into_any_element())
        } else if is_empty {
            None
        } else {
            Some(self.render_words(comment, cx))
        };
        column()
            .w_full()
            .rounded(u(10.))
            .border_1()
            .border_color(c(look.line))
            .overflow_hidden()
            .child(head.bg(c(look.panel)))
            .children(shown.map(|shown| {
                div()
                    .px(u(16.))
                    .py(u(12.))
                    .border_t_1()
                    .border_color(c(look.line))
                    .child(shown)
            }))
            .into_any_element()
    }

    fn render_words(&self, comment: &Comment, cx: &Context<Self>) -> AnyElement {
        let id = ("words", comment.id);
        markdown::page(id, readable(&comment.text), None, cx).into_any_element()
    }

    /// Remarks on a line with their answers. Beside the code itself, `in_files`, it
    /// needs no excerpt.
    pub(super) fn render_thread(
        &mut self,
        thread: &Thread,
        in_files: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let Some(first) = thread.comments.first().map(|comment| comment.id) else {
            return div().into_any_element();
        };
        let is_folded = thread.is_solved && !self.unfolded.contains(&first);
        let place = match thread.line {
            Some(line) => format!("{}:{line}", thread.path),
            None => thread.path.clone(),
        };
        let path = thread.path.clone();
        let line = thread.line.map(|line| (thread.side, line));
        let head = row()
            .px(u(14.))
            .py(u(7.))
            .gap(u(8.))
            .bg(c(look.panel))
            .when(!in_files, |head| {
                head.child(
                    text(place.clone(), 12.5, look.soft)
                        .id(("place", first))
                        .role(Role::Link)
                        .aria_label(place)
                        .reachable(cx)
                        .font(look.code_font.clone())
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .hover(|style| style.underline())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show_line(&path, line, cx);
                        })),
                )
            })
            .when(thread.is_old, |head| {
                head.child(text(t("The code is another one now"), 12., look.warn))
            })
            .when(thread.is_solved, |head| {
                let words = t!("Solved · {author}", author = thread.comments[0].author);
                head.child(icon("circle-check", 13., look.accent))
                    .child(text(words, 12.5, look.muted))
            })
            .child(div().flex_1())
            .when(thread.is_solved, |head| {
                let words = if is_folded { t("Show") } else { t("Hide") };
                head.child(
                    quiet_button(("fold", first), "", words, cx)
                        .h(u(24.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.unfolded.remove(&first) {
                                this.unfolded.insert(first);
                            }
                            cx.notify();
                        })),
                )
            });
        let has_head = !in_files || thread.is_solved || thread.is_old;
        let card = column()
            .w_full()
            .rounded(u(10.))
            .border_1()
            .border_color(c(look.line))
            .bg(c(look.bg))
            .overflow_hidden()
            .when(has_head, |card| card.child(head));
        if is_folded {
            return card.into_any_element();
        }
        let comments = thread.comments.iter().map(|comment| {
            column()
                .px(u(16.))
                .py(u(10.))
                .gap(u(4.))
                .border_t_1()
                .border_color(c(look.line))
                .child(
                    row()
                        .gap(u(8.))
                        .child(
                            text(comment.author.clone(), 13., look.fg)
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(text(moment(comment.when), 12., look.muted)),
                )
                .child(self.render_words(comment, cx))
        });
        let comments: Vec<_> = comments.collect();
        let excerpt = (!in_files).then(|| self.render_excerpt(&thread.excerpt, cx));
        card.children(excerpt)
            .children(comments)
            .children(self.render_answer(thread, first, cx))
            .into_any_element()
    }

    fn render_excerpt(&self, excerpt: &str, cx: &Context<Self>) -> Div {
        let look = look(cx);
        let lines: Vec<_> = excerpt.lines().filter(|it| !it.starts_with("@@")).collect();
        let last = lines[lines.len().saturating_sub(EXCERPT)..].iter();
        let last = last.map(|line| {
            let back = match line.chars().next() {
                Some('+') => Some(look.accent),
                Some('-') => Some(look.bad),
                _ => None,
            };
            text((*line).to_owned(), 12.5, look.code)
                .font(look.code_font.clone())
                .w_full()
                .px(u(14.))
                .py(u(1.))
                .truncate()
                .when_some(back, |line, color| line.bg(c(color).opacity(0.12)))
        });
        column()
            .py(u(6.))
            .border_t_1()
            .border_color(c(look.line))
            .children(last)
    }

    fn render_answer(
        &mut self,
        thread: &Thread,
        first: u64,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !is_signed_in(&self.github, cx) {
            return None;
        }
        let look = look(cx).clone();
        let is_solved = thread.is_solved;
        let solve = thread.node.clone().map(|node| {
            let words = if is_solved {
                t("Open it again")
            } else {
                t("Mark as solved")
            };
            quiet_button(("solve", first), "", words, cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.set_solved(first, node.clone(), !is_solved, window, cx);
                },
            ))
        });
        let place = column()
            .px(u(14.))
            .py(u(10.))
            .gap(u(8.))
            .border_t_1()
            .border_color(c(look.line));
        let Some(field) = self.answers.get(&first).cloned() else {
            let answer = quiet_button(("answer", first), "reply", t("Answer"), cx).on_click(
                cx.listener(move |this, _, window, cx| this.begin_answer(first, window, cx)),
            );
            return Some(place.child(row().gap(u(8.)).child(answer).children(solve)));
        };
        let send = main_button(("send", first), "", t("Send"), cx)
            .on_click(cx.listener(move |this, _, window, cx| this.send_answer(first, window, cx)));
        let cancel = quiet_button(("cancel", first), "", t("Cancel"), cx).on_click(cx.listener(
            move |this, _, _, cx| {
                this.answers.remove(&first);
                cx.notify();
            },
        ));
        let buttons = row().gap(u(8.)).child(send).child(cancel);
        Some(place.child(Textarea::new(&field)).child(buttons))
    }

    /// Goes to a line in the changed files.
    fn show_line(&mut self, path: &str, line: Option<(Side, u64)>, cx: &mut Context<Self>) {
        self.open_section(Section::Files, cx);
        self.scroll_to(path, line, cx);
    }

    fn render_write(&self, page: &Page, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        if !is_signed_in(&self.github, cx) {
            let button = quiet_button("sign-in", "folder-git-2", t("Sign in to GitHub"), cx)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(PageEvent::SignIn)));
            return column()
                .gap(u(10.))
                .child(paragraph(
                    t("Sign in to take part in this."),
                    13.,
                    look.muted,
                ))
                .child(row().child(button))
                .into_any_element();
        }
        let state = page.topic.state;
        let is_mine = self.is_mine(cx);
        let kept = self.kept().count();
        let is_free = self.busy.is_none();
        let may_review = page.pull.is_some() && state.is_open();
        let mut buttons = row().flex_wrap().gap(u(8.));
        if kept > 0 {
            let words = plural(
                kept,
                "Send with {count} remark",
                "Send with {count} remarks",
                &[],
            );
            buttons = buttons.child(main_button("review", "", &words, cx).on_click(cx.listener(
                |this, _, window, cx| {
                    this.send_review(Verdict::Comment, window, cx);
                },
            )));
        } else {
            buttons = buttons.child(
                main_button("comment", "", t("Comment||on GitHub"), cx)
                    .on_click(cx.listener(|this, _, window, cx| this.send_comment(window, cx))),
            );
        }
        // Nobody can judge their own changes.
        if may_review && !is_mine {
            let verdict = |id, sign, words, verdict: Verdict| {
                quiet_button(id, sign, words, cx).on_click(
                    cx.listener(move |this, _, window, cx| this.send_review(verdict, window, cx)),
                )
            };
            buttons = buttons
                .child(verdict("approve", "check", t("Approve"), Verdict::Approve))
                .child(verdict(
                    "ask",
                    "pencil",
                    t("Ask for changes"),
                    Verdict::AskForChanges,
                ));
        }
        buttons = buttons.child(div().flex_1());
        if self.rights.may_write || is_mine {
            buttons = buttons.children(self.render_close(page, cx));
        }
        let waiting = (kept > 0).then(|| {
            let words = t("Your remarks on the files are sent together with this, once you press one of the buttons.");
            paragraph(words, 12.5, look.muted)
        });
        column()
            .w_full()
            .gap(u(10.))
            .pt(u(6.))
            .child(Textarea::new(&self.comment))
            .children(waiting)
            .child(buttons.when(!is_free, |buttons| buttons.opacity(0.5)))
            .into_any_element()
    }

    fn render_close(&self, page: &Page, cx: &mut Context<Self>) -> Option<AnyElement> {
        let act = |is_open: bool, is_done: bool| {
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.set_open(is_open, is_done, window, cx);
            })
        };
        let button = match (page.topic.kind, page.topic.state) {
            (_, State::Merged) => return None,
            (_, State::Done | State::Closed) => {
                let button = quiet_button("open-again", "", t("Open again"), cx);
                button.on_click(act(true, false)).into_any_element()
            }
            (Kind::Pull, _) => {
                let button = quiet_button("close-pull", "", t("Close without merging"), cx);
                button.on_click(act(false, false)).into_any_element()
            }
            (Kind::Issue, _) => row()
                .gap(u(8.))
                .child(
                    quiet_button("close-issue", "", t("Close without doing it"), cx)
                        .on_click(act(false, false)),
                )
                .child(
                    quiet_button("done-issue", "circle-check", t("It is done"), cx)
                        .on_click(act(false, true)),
                )
                .into_any_element(),
        };
        Some(button)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn hides_notes_and_pictures() {
        let source = "<!-- one\ntwo --> Fixes `![a](b)` and ![a cat](https://x.net/c.png \"C\").\n<img width=\"9\" src=\"https://x.net/d.png\">\n```c\n<!-- ![stays](here) -->\n```\n";
        let expected = "\n Fixes `![a](b)` and [a cat](https://x.net/c.png).\n[Picture](https://x.net/d.png)\n```c\n<!-- ![stays](here) -->\n```\n";
        assert_eq!(readable(source), expected);
    }

    #[test]
    fn puts_everything_in_order() {
        let comment = |when| Comment {
            id: 1,
            author: "ada".into(),
            when,
            text: String::new(),
            said: Said::Comment,
        };
        let page = Page {
            topic: clover_github::topics::Topic {
                kind: Kind::Pull,
                number: 1,
                title: String::new(),
                state: State::Open,
                author: "ada".into(),
                labels: Vec::new(),
                comments: 2,
                opened: 1,
                changed: 1,
            },
            text: String::new(),
            pull: None,
            comments: vec![comment(5), comment(20)],
            threads: vec![Thread {
                path: "a.c".into(),
                line: Some(3),
                side: Side::After,
                is_old: false,
                excerpt: String::new(),
                comments: vec![comment(10), comment(30)],
                node: None,
                is_solved: false,
            }],
            checks: Vec::new(),
            has_more: false,
        };
        let expected = [
            Part::Text,
            Part::Comment(0),
            Part::Thread(0),
            Part::Comment(1),
            Part::Write,
        ];
        assert_eq!(parts(&page), expected);
    }
}
