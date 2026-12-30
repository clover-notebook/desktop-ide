//! The window for a snippet of the person.

use clover_snippets::Snippet;
use clover_snippets::body::{Context as Around, expand};
use clover_words::{msg, t};
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::repository_form::{buttons, part};
use crate::snippets;
use crate::widgets::Titled;
use crate::widgets::{Reachable, column, paragraph, row, text};

/// The files a snippet can be for. A snippet from elsewhere can have other ones.
const CHOICES: &[(&str, &[&str])] = &[
    (msg("C and C++"), &["c", "cpp"]),
    ("C", &["c"]),
    ("C++", &["cpp"]),
    (msg("Every file"), &[]),
];

struct SnippetForm {
    /// Which one of the person's it was, with what it was then.
    before: Option<(usize, Snippet)>,
    name: Entity<InputState>,
    words: Entity<InputState>,
    body: Entity<TextareaState>,
    languages: Vec<String>,
    /// The languages that it came with, if they aren't one of the choices.
    others: Option<Vec<String>>,
    problem: Option<String>,
}

fn is_same(languages: &[String], choice: &[&str]) -> bool {
    languages.len() == choice.len()
        && choice
            .iter()
            .all(|own| languages.iter().any(|it| it == own))
}

/// The words in one line, as someone writes them.
fn words(line: &str) -> Vec<String> {
    let parts = line.split([',', ' ', '\t']);
    let parts = parts.filter(|part| !part.is_empty());
    parts.map(str::to_owned).collect()
}

fn problem_of(new: &Snippet, own: &[Snippet], place: Option<usize>) -> Option<String> {
    if new.name.is_empty() {
        return Some(t("Write a name first.").into());
    }
    if new.body.trim().is_empty() {
        return Some(t("Write the code first.").into());
    }
    let others = own.iter().enumerate();
    let mut others = others.filter(|(index, _)| Some(*index) != place);
    // The file has one entry for each name.
    others.any(|(_, other)| other.name == new.name).then(|| {
        t!(
            "You already have a snippet with the name {name}.",
            name = new.name
        )
    })
}

impl SnippetForm {
    fn read(&self, cx: &App) -> Snippet {
        Snippet {
            name: self.name.read(cx).value().trim().to_owned(),
            words: words(&self.words.read(cx).value()),
            body: self.body.read(cx).value().trim_end().to_owned(),
            languages: self.languages.clone(),
            is_statement: false,
        }
    }

    /// Whether it was saved.
    fn finish(&mut self, cx: &mut Context<Self>) -> bool {
        let new = self.read(cx);
        let all = snippets::all(cx);
        // The file can have changed while this window was open.
        let place = self.before.as_ref().and_then(|(index, before)| {
            let own = &all.read(cx).own;
            match own.get(*index) == Some(before) {
                true => Some(*index),
                false => own.iter().position(|snippet| snippet == before),
            }
        });
        self.problem = problem_of(&new, &all.read(cx).own, place);
        if self.problem.is_none() {
            let done = all.update(cx, |all, cx| {
                all.change(
                    |own| match place {
                        Some(index) => own[index] = new,
                        None => own.push(new),
                    },
                    cx,
                )
            });
            self.problem = done.err();
        }
        cx.notify();
        self.problem.is_none()
    }

    fn option(&self, words: &'static str, is_on: bool, cx: &App) -> Stateful<Div> {
        let look = look(cx);
        row()
            .id(words)
            .role(Role::RadioButton)
            .aria_label(words)
            .aria_selected(is_on)
            .reachable(cx)
            .justify_center()
            .h(u(32.))
            .px(u(13.))
            .rounded(u(7.))
            .border_1()
            .border_color(c(if is_on { look.accent } else { look.line }))
            .when(is_on, |option| option.bg(c(look.accent).opacity(0.1)))
            .child(text(words, 13., if is_on { look.fg } else { look.soft }))
    }

    fn choices(&self, cx: &mut Context<Self>) -> Div {
        let mut options = Vec::new();
        for (name, choice) in CHOICES {
            let is_on = is_same(&self.languages, choice);
            let option = self.option(t(name), is_on, cx);
            options.push(option.on_click(cx.listener(move |this, _, _, cx| {
                this.languages = choice.iter().map(|&own| own.to_owned()).collect();
                cx.notify();
            })));
        }
        if let Some(others) = self.others.clone() {
            let option = self.option(t("As before"), self.languages == others, cx);
            options.push(option.on_click(cx.listener(move |this, _, _, cx| {
                this.languages = others.clone();
                cx.notify();
            })));
        }
        row().flex_wrap().gap(u(6.)).children(options)
    }
}

impl Render for SnippetForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let around = Around {
            step: "    ".into(),
            selection: "…".into(),
            ..Around::default()
        };
        let shown = expand(&self.read(cx).body, &around).text;
        let code = |field: Textarea| field.font_family(look.code_font.family.clone());
        column()
            .gap(u(16.))
            .child(
                row()
                    .gap(u(12.))
                    .child(part(t("Name"), Input::new(&self.name).aria_label(t("Name")), cx).flex_1().min_w_0())
                    .child(
                        part(t("Words to type"), Input::new(&self.words).aria_label(t("Words to type")), cx)
                            .flex_1()
                            .min_w_0(),
                    ),
            )
            .child(part(t("For"), self.choices(cx), cx))
            .child(part(t("Code"), code(Textarea::new(&self.body).aria_label(t("Code"))), cx))
            .child(paragraph(
                t("$1, $2 and so on are the places to fill in, one after the other, and $0 is the last one. ${1:text} already has a text, and the same number twice changes together. $TM_SELECTED_TEXT stands for the lines to surround. Write \\$ for a dollar sign."),
                12.5,
                look.muted,
            ))
            .when(!shown.trim().is_empty(), |form| {
                form.child(part(
                    t("What it writes"),
                    div()
                        .id("shown")
                        .max_h(u(170.))
                        .overflow_y_scroll()
                        .p(u(10.))
                        .rounded(u(8.))
                        .bg(c(look.hover))
                        .font_family(look.code_font.family.clone())
                        .child(text(shown, 12.5, look.soft)),
                    cx,
                ))
            })
            .children(
                self.problem
                    .clone()
                    .map(|problem| paragraph(problem, 12.5, look.bad)),
            )
    }
}

/// `place` is where it is among those of the person. A new one has none.
pub fn open(snippet: Snippet, place: Option<usize>, window: &mut Window, cx: &mut App) {
    let mut field = |value: String, example: &'static str| {
        cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(example)
        })
    };
    let name = field(snippet.name.clone(), t("Read a number"));
    let words = field(snippet.words.join(", "), "readnum");
    let example = "int ${1:number} = 0;\nscanf(\"%d\", &$1);\n$0";
    let body = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(5, 12)
            .default_value(snippet.body.clone())
            .placeholder(example)
    });
    let is_choice = |languages: &[String]| CHOICES.iter().any(|(_, own)| is_same(languages, own));
    let (first, second) = (name.clone(), name.clone());
    let form = cx.new(|cx| {
        cx.observe(&body, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&second, |this: &mut SnippetForm, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.problem = None;
                cx.notify();
            }
        })
        .detach();
        SnippetForm {
            others: (!is_choice(&snippet.languages)).then(|| snippet.languages.clone()),
            languages: snippet.languages.clone(),
            before: place.map(|place| (place, snippet)),
            name,
            words,
            body,
            problem: None,
        }
    });
    let is_new = place.is_none();
    window.open_dialog(cx, move |dialog, _, cx| {
        let form = form.clone();
        let act = {
            let form = form.clone();
            move |_: &mut Window, cx: &mut App| form.update(cx, |form, cx| form.finish(cx))
        };
        let (title, words) = match is_new {
            true => (t("New snippet"), t("Add")),
            false => (t("Change the snippet"), t("Save")),
        };
        dialog
            .w(px(620. * zoom(cx)))
            .titled(title)
            .child(form)
            .footer(buttons(words, act.clone(), cx))
            .close_button(false)
            .on_ok(move |_, window, cx| act(window, cx))
    });
    window.defer(cx, move |window, cx| {
        first.update(cx, |field, cx| field.focus(window, cx));
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn checks_before_saving() {
        let snippet = |name: &str| Snippet {
            name: name.into(),
            body: "x".into(),
            ..Snippet::default()
        };
        let own = [snippet("a"), snippet("b")];
        assert!(problem_of(&snippet(""), &own, None).is_some());
        assert!(problem_of(&Snippet::default(), &own, None).is_some());
        assert!(problem_of(&snippet("a"), &own, None).is_some());
        assert_eq!(problem_of(&snippet("a"), &own, Some(0)), None);
        assert!(problem_of(&snippet("b"), &own, Some(0)).is_some());
        assert_eq!(words(" read,  rd ,"), ["read", "rd"]);
    }
}
