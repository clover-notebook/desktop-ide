//! Shows characters that nobody would see otherwise, or that only look like the usual ones,
//! and puts the usual ones there.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use clover_language::lsp_types::{
    CodeAction, Hover, HoverContents, InlayHint, InlayHintKind, InlayHintLabel, MarkupContent,
    MarkupKind,
};
use clover_values::hidden::{self, Hidden, Kind, Text};
use clover_words::{plural, t};
use gpui_kit::component::input::{
    CodeActionProvider, EditorState, InlayHintProvider, InputEvent, Rope, RopeExt, TextDecoration,
    TextDecorationCollection,
};
use gpui_kit::{prelude::*, *};
use serde_json::json;

use crate::look::{Look, c, look, u};
use crate::preferences::{Preferences, settings};
use crate::widgets::{icon, quiet_button, row, text};

const WAIT: Duration = Duration::from_millis(200);
/// Reading a longer text again after each key would be felt.
const LARGEST: usize = 1_000_000;
/// A text in another alphabet can have thousands, which would only slow the editor down.
const MOST: usize = 2000;

/// What this kind of file makes of a character that isn't the usual one.
pub fn about(language: &str) -> Text {
    match language {
        "c" | "cpp" => Text::C,
        "markdown" | "text" => Text::Prose,
        _ => Text::Strict,
    }
}

fn is_plain(text: &Rope) -> bool {
    text.chunks().all(str::is_ascii)
}

fn find(text: &str, about: Text) -> Vec<Hidden> {
    let mut all = hidden::find(text, about);
    all.truncate(MOST);
    all
}

/// The marks of one editor.
struct Marks {
    editor: WeakEntity<EditorState>,
    about: Text,
    drawn: TextDecorationCollection,
    /// Those in the text as it was read last.
    found: Vec<Hidden>,
    read: Rope,
    was_shown: bool,
    looking: Option<Task<()>>,
}

#[derive(Default)]
struct All(HashMap<EntityId, Entity<Marks>>);

impl Global for All {}

impl Marks {
    fn look_again(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        let about = self.about;
        // Another change drops this one.
        self.looking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let asked = editor.read_with(cx, |editor, cx| {
                let is_wanted = settings(cx).editor.hidden_letters;
                (editor.text().clone(), is_wanted)
            });
            let Ok((text, is_wanted)) = asked else {
                return;
            };
            let read = text.clone();
            let found = cx.background_executor().spawn(async move {
                let is_empty = !is_wanted || text.len() > LARGEST || is_plain(&text);
                match is_empty {
                    true => Vec::new(),
                    false => find(&text.to_string(), about),
                }
            });
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                this.found = found;
                this.read = read;
                this.draw(cx);
                cx.notify();
            });
        }));
    }

    fn draw(&self, cx: &mut App) {
        let warn = look(cx).warn;
        let tint = HighlightStyle {
            background_color: Some(c(warn).opacity(0.25)),
            ..Default::default()
        };
        let wave = HighlightStyle {
            underline: Some(UnderlineStyle {
                color: Some(c(warn)),
                thickness: px(1.),
                wavy: true,
            }),
            ..Default::default()
        };
        let all = self.found.iter().map(|it| {
            let (range, style) = match it.kind {
                Kind::Turn => (to_line_end(&self.read, &it.range), tint),
                Kind::Nothing => (word_around(&self.read, &it.range), wave),
                Kind::Space | Kind::LooksLike(_) => (it.range.clone(), tint),
            };
            TextDecoration::new(range, style)
        });
        self.drawn.set(all.collect(), cx);
    }
}

/// A turned direction ends with its line at the latest.
fn to_line_end(text: &Rope, range: &Range<usize>) -> Range<usize> {
    let rest = text.slice(range.end..text.len());
    let line = rest.chars().take_while(|letter| *letter != '\n');
    range.start..range.end + line.map(char::len_utf8).sum::<usize>()
}

/// What can't be seen itself is shown by what is beside it.
fn word_around(text: &Rope, range: &Range<usize>) -> Range<usize> {
    around(text, range, |letter| !letter.is_whitespace())
}

fn around(text: &Rope, range: &Range<usize>, is_near: fn(&char) -> bool) -> Range<usize> {
    let size = |letters: &mut dyn Iterator<Item = char>| -> usize {
        letters
            .take_while(is_near)
            .take(40)
            .map(char::len_utf8)
            .sum()
    };
    let before = text.slice(..range.start).to_string();
    let before = size(&mut before.chars().rev());
    let after = size(&mut text.slice(range.end..text.len()).chars());
    range.start - before..range.end + after
}

/// Marks them in an editor while it is there.
pub fn follow(editor: &Entity<EditorState>, about: Text, cx: &mut App) {
    let drawn = editor.update(cx, |editor, cx| {
        let lsp = editor.lsp_mut();
        lsp.inlay_hint_provider = Some(Rc::new(Labels(about)));
        lsp.code_action_providers.push(Rc::new(Corrections(about)));
        editor.create_decorations_collection(Vec::new(), cx)
    });
    let marks = cx.new(|cx| {
        cx.observe_global::<Look>(|this: &mut Marks, cx| this.draw(cx))
            .detach();
        cx.observe_global::<Preferences>(|this, cx| {
            let is_shown = settings(cx).editor.hidden_letters;
            if std::mem::replace(&mut this.was_shown, is_shown) == is_shown {
                return;
            }
            this.look_again(Duration::ZERO, cx);
            let editor = this.editor.clone();
            cx.defer(move |cx| {
                let _ = editor.update(cx, |editor, cx| editor.refresh(cx));
            });
        })
        .detach();
        Marks {
            editor: editor.downgrade(),
            about,
            drawn,
            found: Vec::new(),
            read: Rope::new(),
            was_shown: settings(cx).editor.hidden_letters,
            looking: None,
        }
    });
    marks.update(cx, |marks, cx| marks.look_again(Duration::ZERO, cx));
    let id = editor.entity_id();
    cx.default_global::<All>().0.insert(id, marks.clone());
    cx.observe_release(editor, move |_, cx| {
        cx.default_global::<All>().0.remove(&id);
    })
    .detach();
    cx.subscribe(editor, move |_, event, cx| {
        if matches!(event, InputEvent::Change) {
            marks.update(cx, |marks, cx| marks.look_again(WAIT, cx));
        }
    })
    .detach();
}

fn marks_of<'a>(editor: &Entity<EditorState>, cx: &'a App) -> Option<&'a Marks> {
    let all = cx.try_global::<All>()?;
    let marks = all.0.get(&editor.entity_id())?.read(cx);
    (marks.read == *editor.read(cx).text()).then_some(marks)
}

/// Whether the cursor is at one, so that something can be done with it.
pub fn is_at_cursor(editor: &Entity<EditorState>, cx: &App) -> bool {
    let cursor = editor.read(cx).cursor();
    let touches = |it: &Hidden| it.range.start <= cursor && cursor <= it.range.end;
    marks_of(editor, cx).is_some_and(|marks| marks.found.iter().any(touches))
}

/// The numbers of those that can't be seen, between the letters beside them.
fn labels(text: &Rope, about: Text) -> Vec<InlayHint> {
    let found = find(&text.to_string(), about).into_iter();
    let unseen = found.filter(|it| matches!(it.kind, Kind::Turn | Kind::Nothing));
    unseen
        .map(|it| InlayHint {
            position: text.offset_to_position(it.range.start),
            label: InlayHintLabel::String(format!("[{}]", it.name())),
            // The cursor stays after it, where the character itself is.
            kind: Some(InlayHintKind::PARAMETER),
            text_edits: None,
            tooltip: None,
            padding_left: None,
            padding_right: None,
            data: None,
        })
        .collect()
}

/// None for a text without any, which is nearly every one.
pub fn labels_of(text: &Rope, about: Text, cx: &App) -> Option<Task<Vec<InlayHint>>> {
    if !settings(cx).editor.hidden_letters || text.len() > LARGEST || is_plain(text) {
        return None;
    }
    let text = text.clone();
    let work = async move { labels(&text, about) };
    Some(cx.background_executor().spawn(work))
}

pub struct Labels(pub Text);

impl InlayHintProvider for Labels {
    fn inlay_hints(
        &self,
        text: &Rope,
        _: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<InlayHint>>> {
        let Some(labels) = labels_of(text, self.0, cx) else {
            return Task::ready(Ok(Vec::new()));
        };
        cx.background_executor().spawn(async { Ok(labels.await) })
    }
}

fn explanation(found: &Hidden) -> String {
    let (name, letter) = (found.name(), found.letter);
    match found.kind {
        Kind::Turn => t!(
            "The hidden character {name} turns the text after it around. The compiler reads this line in another order than you see it.",
            name
        ),
        Kind::Nothing => t!(
            "The character {name} can't be seen here, but the compiler reads it.",
            name
        ),
        Kind::Space => t!(
            "This is the space {name} and not the usual one. Some compilers refuse it.",
            name
        ),
        Kind::LooksLike(usual) => t!(
            "This is “{letter}” ({name}), which only looks like “{usual}”.",
            letter,
            name,
            usual
        ),
    }
}

/// Where the mouse asks about it. The editor asks once for a word, wherever the mouse
/// reaches it first.
fn reach(text: &Rope, found: &Hidden) -> Range<usize> {
    match found.kind {
        Kind::Nothing => word_around(text, &found.range),
        Kind::LooksLike(usual) if usual.is_alphanumeric() => {
            around(text, &found.range, |it| it.is_alphanumeric() || *it == '_')
        }
        _ => found.range.clone(),
    }
}

/// What is known about the one under the mouse.
pub fn explained(text: &Rope, offset: usize, about: Text, cx: &App) -> Option<Hover> {
    if !settings(cx).editor.hidden_letters || text.len() > LARGEST || is_plain(text) {
        return None;
    }
    let all = find(&text.to_string(), about);
    let mut reached = all.iter().map(|it| (it, reach(text, it)));
    let (found, range) = reached.find(|(_, range)| range.contains(&offset))?;
    let start = text.offset_to_position(range.start);
    let end = text.offset_to_position(range.end);
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::PlainText,
            value: explanation(found),
        }),
        range: Some(clover_language::lsp_types::Range::new(start, end)),
    })
}

/// In the same menu as the corrections of clangd.
struct Corrections(Text);

pub const ID: &str = "hidden letters";

fn correction(found: &Hidden) -> String {
    let name = found.name();
    match found.kind {
        Kind::Turn | Kind::Nothing => t!("Remove the hidden character {name}", name),
        Kind::Space => t("Replace this with the usual space").to_owned(),
        Kind::LooksLike(usual) => {
            let letter = found.letter;
            t!("Replace “{letter}” with “{usual}”", letter, usual)
        }
    }
}

impl CodeActionProvider for Corrections {
    fn id(&self) -> SharedString {
        ID.into()
    }

    fn code_actions(
        &self,
        editor: Entity<EditorState>,
        chosen: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<CodeAction>>> {
        let text = editor.read(cx).text();
        let is_wanted = settings(cx).editor.hidden_letters && editor.read(cx).is_editable();
        if !is_wanted || text.len() > LARGEST || is_plain(text) {
            return Task::ready(Ok(Vec::new()));
        }
        let (text, about) = (text.to_string(), self.0);
        cx.background_executor().spawn(async move {
            let all = find(&text, about);
            let mut here = all
                .iter()
                .filter(|it| it.range.start <= chosen.end && chosen.start <= it.range.end);
            let Some(found) = here.next() else {
                return Ok(Vec::new());
            };
            let action = |title: String, data| CodeAction {
                title,
                data: Some(data),
                ..Default::default()
            };
            let mut offered = vec![action(correction(found), json!(found.range.start))];
            if all.len() > 1 {
                let title = plural(
                    all.len(),
                    "Correct {count} such character",
                    "Correct all {count} such characters",
                    &[],
                );
                offered.push(action(title, json!(null)));
            }
            crate::code::make_room(&mut offered);
            Ok(offered)
        })
    }

    fn perform_code_action(
        &self,
        editor: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<()>> {
        let place = action.data.and_then(|data| data.as_u64());
        let place = place.map(|place| place as usize);
        let about = self.0;
        // The editor is busy with this very call.
        window.defer(cx, move |window, cx| {
            correct(
                &editor,
                about,
                |it| place.is_none_or(|place| it.range.start == place),
                window,
                cx,
            );
        });
        Task::ready(Ok(()))
    }
}

/// Changes the wanted ones in one step, so that one Undo brings them all back.
fn correct(
    editor: &Entity<EditorState>,
    about: Text,
    is_wanted: impl Fn(&Hidden) -> bool,
    window: &mut Window,
    cx: &mut App,
) {
    let code = editor.read(cx).text().to_string();
    let wanted: Vec<_> = find(&code, about).into_iter().filter(is_wanted).collect();
    let Some((range, corrected)) = corrected(&code, &wanted) else {
        return;
    };
    editor.update(cx, |editor, cx| {
        let cursor = editor.cursor_position();
        editor.set_selected_range(range, cx);
        editor.replace(corrected, window, cx);
        let cursor = editor.text().position_to_offset(&cursor);
        editor.set_selected_range(cursor..cursor, cx);
    });
}

/// The part of the text that changes, and what it becomes.
fn corrected(code: &str, wanted: &[Hidden]) -> Option<(Range<usize>, String)> {
    let range = wanted.first()?.range.start..wanted.last()?.range.end;
    let mut text = String::new();
    let mut done = range.start;
    for found in wanted {
        text += &code[done..found.range.start];
        text += &found.usual();
        done = found.range.end;
    }
    Some((range, text))
}

/// Above a file whose text shows in another order than the compiler reads it.
pub fn bar(pane: usize, editor: &Entity<EditorState>, is_locked: bool, cx: &App) -> Option<Div> {
    let marks = marks_of(editor, cx)?;
    let first = marks.found.iter().find(|it| it.kind == Kind::Turn)?;
    let (look, about) = (look(cx), marks.about);
    let place = first.range.end;
    let words = t(
        "This file has hidden characters that change the order in which you see the text. The compiler reads something else.",
    );
    let shown = editor.clone();
    let show = quiet_button(("show-hidden", pane), "", t("Show"), cx)
        .h(u(26.))
        .on_click(move |_, window, cx| {
            shown.update(cx, |editor, cx| {
                editor.set_selected_range(place..place, cx);
                editor.focus(window, cx);
            });
        });
    let changed = editor.clone();
    let remove = (!is_locked).then(|| {
        quiet_button(("remove-hidden", pane), "", t("Remove them"), cx)
            .h(u(26.))
            .on_click(move |_, window, cx| {
                correct(&changed, about, |it| it.kind == Kind::Turn, window, cx);
            })
    });
    Some(
        row()
            .flex_none()
            .px(u(16.))
            .py(u(6.))
            .gap(u(10.))
            .bg(c(look.warn).opacity(0.12))
            .child(icon("triangle-alert", 14., look.warn))
            .child(text(words, 12.5, look.fg).flex_1().min_w_0().truncate())
            .child(show)
            .children(remove),
    )
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn shows_and_corrects() {
        let code = "int a;\nif (x\u{200b}y) {\u{202e} // é\u{2066}\nb\u{37e}\n";
        let text = Rope::from(code);
        let all = find(code, Text::C);
        assert_eq!(all.len(), 4);
        let part = |range: Range<usize>| text.slice(range).to_string();
        assert_eq!(part(word_around(&text, &all[0].range)), "(x\u{200b}y)");
        let line = part(to_line_end(&text, &all[1].range));
        assert_eq!(line, "\u{202e} // é\u{2066}");
        let labels = labels(&text, Text::C);
        let places: Vec<_> = labels.iter().map(|it| it.position.line).collect();
        assert_eq!(places, [1, 1, 1]);
        let (range, new) = corrected(code, &all).unwrap();
        let mut now = code.to_owned();
        now.replace_range(range, &new);
        assert_eq!(now, "int a;\nif (xy) { // é\nb;\n");
        assert_eq!(corrected(code, &[]), None);
    }

    #[test]
    fn explains_the_whole_word_with_a_letter_of_another_alphabet() {
        let code = "int w\u{456}dth; f(\u{201c}a);";
        let text = Rope::from(code);
        let all = find(code, Text::C);
        let part = |found| text.slice(reach(&text, found)).to_string();
        let parts: Vec<_> = all.iter().map(part).collect();
        assert_eq!(parts, ["w\u{456}dth", "\u{201c}"]);
    }
}
