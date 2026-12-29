//! The person's own snippets in the settings.

use clover_words::{plural, t};
use gpui_kit::{prelude::*, *};

use clover_snippets::Snippet;

use crate::ask::{Answer, ask, failed, no_file_window, tell};
use crate::look::{c, look, u};
use crate::snippet_form;
use crate::snippets::{self, Snippets};
use crate::widgets::{column, icon_button, paragraph, quiet_button, row, text};
use crate::workbench::OpenPath;

pub struct SnippetSettings {
    snippets: Entity<Snippets>,
}

fn names(languages: &[String]) -> String {
    let name = |language: &String| match language.as_str() {
        "c" => "C".to_owned(),
        "cpp" => "C++".to_owned(),
        other => other.to_owned(),
    };
    match languages {
        [] => t("Every file").into(),
        languages => languages.iter().map(name).collect::<Vec<_>>().join(", "),
    }
}

/// Puts new ones after those that are there. A name that is taken gets a number,
/// because the file has one entry for each. Says how many were new.
fn join(own: &mut Vec<Snippet>, new: Vec<Snippet>) -> usize {
    let before = own.len();
    for mut snippet in new {
        if own.contains(&snippet) {
            continue;
        }
        let name = snippet.name.clone();
        let mut number = 2;
        while own.iter().any(|other| other.name == snippet.name) {
            snippet.name = format!("{name} {number}");
            number += 1;
        }
        own.push(snippet);
    }
    own.len() - before
}

fn bring(window: &mut Window, cx: &mut App) {
    let answer = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: None,
    });
    let work = async move |cx: &mut AsyncWindowContext| {
        let answer = answer.await;
        let _ = cx.update(|window, cx| match answer {
            Ok(Ok(Some(paths))) => {
                let mut count = 0;
                for path in &paths {
                    let done = snippets::read_file(path).and_then(|new| {
                        let all = snippets::all(cx);
                        all.update(cx, |all, cx| all.change(|own| count += join(own, new), cx))
                    });
                    if let Err(problem) = done {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        failed(format!("{name}: {problem}"), window, cx);
                    }
                }
                match count {
                    0 => tell(t("There were no new snippets."), window, cx),
                    _ => tell(
                        plural(
                            count,
                            "Added {count} snippet.",
                            "Added {count} snippets.",
                            &[],
                        ),
                        window,
                        cx,
                    ),
                }
            }
            Ok(Err(error)) => no_file_window(&error, window, cx),
            _ => {}
        });
    };
    window.spawn(cx, work).detach();
}

impl SnippetSettings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let snippets = snippets::all(cx);
        cx.observe(&snippets, |_, _, cx| cx.notify()).detach();
        Self { snippets }
    }

    fn remove(snippet: Snippet, window: &mut Window, cx: &mut App) {
        ask(
            t!("Remove the snippet {name}?", name = snippet.name),
            "",
            vec![
                Answer::close(t("Cancel")),
                Answer::new(t("Remove"), move |window, cx| {
                    let done = snippets::all(cx).update(cx, |all, cx| {
                        all.change(|own| own.retain(|own| *own != snippet), cx)
                    });
                    if let Err(problem) = done {
                        failed(problem, window, cx);
                    }
                })
                .main(),
            ],
            window,
            cx,
        );
    }

    fn line(&self, index: usize, snippet: &Snippet, cx: &App) -> Stateful<Div> {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let words = match snippet.words.is_empty() {
            true => t("Only in the list").to_owned(),
            false => snippet.words.join(", "),
        };
        let (edited, removed) = (snippet.clone(), snippet.clone());
        row()
            .id(("snippet", index))
            .role(Role::Button)
            .aria_label(snippet.name.clone())
            .tab_index(0)
            .w_full()
            .min_h(u(38.))
            .px(u(12.))
            .gap(u(12.))
            .rounded(u(8.))
            .border_1()
            .border_color(c(look.line))
            .hover(move |style| style.bg(hover))
            .child(
                text(snippet.name.clone(), 13., look.fg)
                    .min_w_0()
                    .truncate(),
            )
            .child(
                text(words, 12., look.accent)
                    .font_family(look.code_font.family.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(text(names(&snippet.languages), 12., look.muted).flex_none())
            .child(
                icon_button(("remove-snippet", index), "x", t("Remove"), cx)
                    .size(u(24.))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        Self::remove(removed.clone(), window, cx);
                    }),
            )
            .on_click(move |_, window, cx| {
                snippet_form::open(edited.clone(), Some(index), window, cx);
            })
    }
}

impl Render for SnippetSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let all = self.snippets.read(cx);
        let (own, problem) = (all.own.clone(), all.problem.clone());
        let has_file = snippets::path().exists();
        let lines: Vec<_> = own
            .iter()
            .enumerate()
            .map(|(index, snippet)| self.line(index, snippet, cx))
            .collect();
        let new =
            quiet_button("new-snippet", "plus", t("New snippet"), cx).on_click(|_, window, cx| {
                let new = Snippet {
                    languages: vec!["c".into(), "cpp".into()],
                    ..Snippet::default()
                };
                snippet_form::open(new, None, window, cx);
            });
        let bring = quiet_button("bring-snippets", "folder", t("From VS Code…"), cx)
            .on_click(|_, window, cx| bring(window, cx));
        let file = quiet_button("snippets-file", "file-braces", t("Open the file"), cx).on_click(
            |_, window, cx| window.dispatch_action(Box::new(OpenPath(snippets::path())), cx),
        );
        column()
            .w_full()
            .gap(u(6.))
            .child(paragraph(
                t("Write the word of a snippet and press Tab to get its code. Clover Notebook has some for C and C++, such as for, main and struct. If one of yours has the same word, yours is used."),
                12.5,
                look.muted,
            ))
            .children(lines)
            .children(problem.map(|problem| {
                paragraph(
                    t!("Your file with snippets has a mistake, so they can't be used now. {problem}", problem),
                    12.5,
                    look.bad,
                )
            }))
            .child(
                row()
                    .pt(u(8.))
                    .gap(u(8.))
                    .child(new)
                    .child(bring)
                    .when(has_file, |line| line.child(file)),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn joins_without_losing_one() {
        let snippet = |name: &str, body: &str| Snippet {
            name: name.into(),
            body: body.into(),
            ..Snippet::default()
        };
        let mut own = vec![snippet("a", "1")];
        let new = vec![snippet("a", "1"), snippet("a", "2"), snippet("b", "3")];
        assert_eq!(join(&mut own, new), 2);
        let names: Vec<_> = own.iter().map(|snippet| snippet.name.as_str()).collect();
        assert_eq!(names, ["a", "a 2", "b"]);
    }
}
