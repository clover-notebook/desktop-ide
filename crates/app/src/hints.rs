//! What a function wants, shown above the call that someone is writing.

use std::collections::HashSet;
use std::ops::Range;

use clover_language::convert::{self, Signature};
use clover_language::lsp_types::{SignatureHelpParams, request};
use clover_words::t;
use gpui_kit::component::input::{EditorState, InputEvent, RopeExt};
use gpui_kit::{prelude::*, *};

use crate::code::Code;
use crate::document::Document;
use crate::look::{c, look, u, zoom};
use crate::preferences::settings;
use crate::spoken::spoken;
use crate::widgets::{column, text};

/// More ways to call one function than this would hide the code above.
const MOST_SHOWN: usize = 5;

struct Shown {
    document: WeakEntity<Document>,
    /// A notebook has one for each cell.
    editor: WeakEntity<EditorState>,
    ways: Vec<Signature>,
    /// Where the hint appeared. It stays there while the arguments are written.
    start: usize,
}

pub struct Hints {
    code: Entity<Code>,
    shown: Option<Shown>,
    asking: Option<Task<()>>,
    followed: HashSet<EntityId>,
    /// The cursor when it was asked last.
    asked: usize,
}

impl Hints {
    pub fn new(code: Entity<Code>) -> Self {
        Self {
            code,
            shown: None,
            asking: None,
            followed: HashSet::new(),
            asked: 0,
        }
    }

    /// Watches what is written in this editor of a document from now on.
    pub fn follow(
        &mut self,
        editor: &Entity<EditorState>,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = editor.entity_id();
        if !self.followed.insert(id) {
            return;
        }
        cx.observe_release(editor, move |this, _, _| {
            this.followed.remove(&id);
        })
        .detach();
        let weak = document.downgrade();
        cx.subscribe(
            editor,
            move |this, editor, event: &InputEvent, cx| match event {
                InputEvent::Change => this.on_change(&weak, &editor, cx),
                InputEvent::Blur => this.hide(cx),
                _ => {}
            },
        )
        .detach();
        let weak = document.downgrade();
        cx.observe_in(editor, window, move |this, editor, _, cx| {
            if !this.is_for(&editor) {
                return;
            }
            // The cursor may be at another argument, or have left the call.
            if editor.read(cx).cursor() != this.asked {
                this.ask(&weak, cx);
            }
            // The code may have scrolled.
            cx.notify();
        })
        .detach();
    }

    fn is_for(&self, editor: &Entity<EditorState>) -> bool {
        let shown = self.shown.as_ref();
        shown.is_some_and(|shown| shown.editor.entity_id() == editor.entity_id())
    }

    fn on_change(
        &mut self,
        document: &WeakEntity<Document>,
        editor: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) {
        if self.is_for(editor) {
            return self.ask(document, cx);
        }
        if !settings(cx).editor.parameter_hints {
            return;
        }
        let editor = editor.read(cx);
        let (text, cursor) = (editor.text(), editor.cursor());
        let row = text.offset_to_position(cursor).line as usize;
        let line = text.slice(text.line_start_offset(row)..cursor).to_string();
        let before = line.chars().next_back();
        if before.is_some_and(starts_an_argument) {
            self.ask(document, cx);
        }
    }

    /// Shows the hint for the call around the cursor, or hides it when there is none.
    pub fn ask(&mut self, document: &WeakEntity<Document>, cx: &mut Context<Self>) {
        let Some(entity) = document.upgrade() else {
            return self.hide(cx);
        };
        let (path, editor) = {
            let document = entity.read(cx);
            let Some(editor) = document.editor_in_use(cx) else {
                return self.hide(cx);
            };
            (document.path.clone(), editor)
        };
        let cursor = editor.read(cx).cursor();
        self.asked = cursor;
        let place = self
            .code
            .update(cx, |code, cx| code.in_document(&path, cursor, cx));
        let Some(asked) = place else {
            return self.hide(cx);
        };
        let answer = asked
            .server
            .request::<request::SignatureHelpRequest>(SignatureHelpParams {
                context: None,
                text_document_position_params: asked.place(),
                work_done_progress_params: Default::default(),
            });
        let (document, editor) = (document.clone(), editor.downgrade());
        // This also takes back a question that wasn't answered yet.
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answer = answer.get().await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                let ways = answer.ok().flatten().map(convert::signatures);
                let ways = ways.unwrap_or_default();
                if ways.is_empty() {
                    return this.hide(cx);
                }
                let before = this.shown.take();
                // A call inside of the arguments gets its hint at its own place.
                let before = before
                    .filter(|shown| shown.editor == editor && shown.ways[0].text == ways[0].text);
                this.shown = Some(Shown {
                    start: before.map_or(cursor, |shown| shown.start.min(cursor)),
                    document,
                    editor,
                    ways,
                });
                cx.notify();
            });
        }));
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.asking = None;
        if self.shown.take().is_some() {
            cx.notify();
        }
    }
}

/// What comes after these can be an argument.
fn starts_an_argument(char: char) -> bool {
    matches!(char, '(' | ',' | '{' | '<')
}

/// The first sentences of a comment, which is all that fits.
fn short(comment: &str) -> String {
    let first = comment.trim().split("\n\n").next().unwrap_or_default();
    // Notes of the C++ library to itself, such as _GLIBCXX_RESOLVE_LIB_DEFECTS.
    if first.starts_with('_') {
        return String::new();
    }
    let words: Vec<_> = first.split_whitespace().collect();
    let words = words.join(" ");
    match words.char_indices().nth(160) {
        Some((end, _)) => format!("{}…", words[..end].trim_end()),
        None => words,
    }
}

impl Render for Hints {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nothing = || div().into_any_element();
        let Some(shown) = &self.shown else {
            return nothing();
        };
        // It hides with its document, which keeps its editors.
        let editor = shown.document.upgrade().and(shown.editor.upgrade());
        let Some(editor) = editor else {
            return nothing();
        };
        let editor = editor.read(cx);
        let (cursor, content) = (editor.cursor(), editor.text());
        let row = |at: usize| content.offset_to_position(at.min(content.len())).line;
        // Further down in a long call, it follows the cursor.
        let at = if row(shown.start) == row(cursor) {
            shown.start
        } else {
            cursor
        };
        let visible = editor.input_bounds();
        let place: Option<Bounds<Pixels>> = editor
            .range_to_bounds(&Range { start: at, end: at })
            .filter(|place| place.top() >= visible.top() && place.bottom() <= visible.bottom());
        let Some(place) = place else {
            return nothing();
        };

        let look = look(cx).clone();
        let code = look.code_font.clone();
        let more = shown.ways.len().saturating_sub(MOST_SHOWN);
        let ways = shown.ways.iter().take(MOST_SHOWN).map(|way| {
            let style = HighlightStyle {
                color: Some(c(look.accent)),
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            };
            let marked = way.parameter.clone().map(|range| (range, style));
            div().font(code.clone()).text_size(u(12.5)).child(spoken(
                &way.text.clone().into(),
                StyledText::new(way.text.clone()).with_highlights(marked),
            ))
        });
        let comment = short(&shown.ways[0].comment);
        let hint = column()
            .id("parameters")
            .occlude()
            .max_w(u(620.))
            .px(u(10.))
            .py(u(6.))
            .gap(u(2.))
            .rounded(u(8.))
            .border_1()
            .border_color(c(look.line))
            .bg(look.floating())
            .shadow_md()
            .children(ways)
            .when(more > 0, |hint| {
                hint.child(text(t!("and {more} more", more), 11.5, look.soft))
            })
            .when(!comment.is_empty(), |hint| {
                hint.child(
                    div()
                        .text_size(u(12.))
                        .text_color(c(look.soft))
                        .child(comment),
                )
            });
        // Above the line, where it doesn't meet the names that completion offers.
        let lines = shown.ways.len().min(MOST_SHOWN) as f32 + 2.;
        let room = px(lines * 22. * zoom(cx));
        let gap = px(4.);
        let (corner, at) = if place.top() - room > px(0.) {
            (Anchor::BottomLeft, point(place.left(), place.top() - gap))
        } else {
            (Anchor::TopLeft, point(place.left(), place.bottom() + gap))
        };
        deferred(
            anchored()
                .anchor(corner)
                .position(at)
                .snap_to_window_with_margin(px(8.))
                .child(hint),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::short;

    #[test]
    fn shortens_comments() {
        assert_eq!(short(" How large\n it is. \n\nMore."), "How large it is.");
        assert_eq!(short(""), "");
        assert_eq!(short("_GLIBCXX_RESOLVE_LIB_DEFECTS\n3076. ambiguity"), "");
        let long = short(&"été ".repeat(99));
        assert!(long.ends_with("été…"), "{long}");
        assert!(long.chars().count() <= 161);
    }
}
