//! What the comments of the project say is left to do, and the colors of these words in
//! the editor. What looks for them is in `workbench/todos.rs`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use clover_project::todos::{Comments, Tag, Todo, find};
use clover_words::t;
use gpui_kit::base::input::TextDecoration;
use gpui_kit::component::input::{EditorState, Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u};
use crate::notebook::{cell_of, file_of};
use crate::sides::Sides;
use crate::walk::Walk;
use crate::widgets::{Reachable, column, file_icon, heading, hint, icon, paragraph, row, text};

pub enum TodoEvent {
    Open(PathBuf, Range<usize>),
}

pub struct TodoPanel {
    walk: Walk,
    root: Option<PathBuf>,
    /// Nothing until someone looked for them.
    found: Option<Vec<(PathBuf, Vec<Todo>)>>,
    /// Only these are shown, if there are any.
    tag: Option<Tag>,
    folded: HashSet<PathBuf>,
    filter: Entity<InputState>,
    lines: Vec<Line>,
    _events: Subscription,
}

impl EventEmitter<TodoEvent> for TodoPanel {}

/// A line of the list: a file with how many it has, or one of them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    File(usize, usize),
    Todo(usize, usize),
}

fn color(tag: Tag, look: &Look) -> Hsla {
    c(match tag {
        Tag::Todo => look.func,
        Tag::Fixme => look.warn,
        Tag::Bug => look.bad,
    })
}

/// How long nobody types before the tags are looked for.
const PAUSE: Duration = Duration::from_millis(150);

/// Keeps the tags in the comments of an editor in their colors.
pub fn color_tags(editor: &Entity<EditorState>, comments: Comments, cx: &mut App) {
    let marks = editor.update(cx, |editor, cx| {
        editor.create_decorations_collection(Vec::new(), cx)
    });
    // Reading a long file for every letter would make typing slow.
    let reading = Rc::new(RefCell::new(None::<Task<()>>));
    let paint = move |editor: &Entity<EditorState>, pause: Duration, cx: &mut App| {
        let weak = editor.downgrade();
        let marks = marks.clone();
        let read = cx.spawn(async move |cx| {
            cx.background_executor().timer(pause).await;
            let text = weak.read_with(cx, |editor, _| editor.text().clone());
            let Ok(text) = text else { return };
            let read = text.clone();
            let todos = cx
                .background_executor()
                .spawn(async move { find(&read.to_string(), comments) })
                .await;
            cx.update(|cx| {
                // With another text, the next look at it is already waiting.
                let is_same = weak.read_with(cx, |editor, _| *editor.text() == text);
                if !is_same.unwrap_or(false) {
                    return;
                }
                let look = look(cx);
                let all = todos.into_iter().map(|todo| {
                    let style = HighlightStyle {
                        color: Some(color(todo.tag, look)),
                        font_weight: Some(FontWeight::BOLD),
                        font_style: Some(FontStyle::Normal),
                        ..Default::default()
                    };
                    TextDecoration::new(todo.range, style)
                });
                marks.set(all.collect(), cx);
            });
        });
        *reading.borrow_mut() = Some(read);
    };
    paint(editor, Duration::ZERO, cx);
    let again = paint.clone();
    cx.subscribe(editor, move |editor, event, cx| {
        if matches!(event, InputEvent::Change) {
            paint(&editor, PAUSE, cx);
        }
    })
    .detach();
    // Another theme has other colors.
    let weak = editor.downgrade();
    editor.update(cx, |_, cx| {
        cx.observe_global::<Look>(move |_, cx| {
            let (weak, again) = (weak.clone(), again.clone());
            cx.defer(move |cx| {
                if let Some(editor) = weak.upgrade() {
                    again(&editor, Duration::ZERO, cx);
                }
            });
        })
        .detach();
    });
}

impl TodoPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("Filter by words or file")));
        let events = cx.subscribe(&filter, |this, _, event, cx| match event {
            InputEvent::Change => this.arrange(cx),
            InputEvent::PressEnter { .. } => {
                let first = this.lines.iter().find_map(|line| match *line {
                    Line::Todo(file, at) => Some((file, at)),
                    Line::File(..) => None,
                });
                if let Some((file, at)) = first {
                    this.open(file, at, cx);
                }
            }
            _ => {}
        });
        Self {
            walk: Walk::default(),
            root: None,
            found: None,
            tag: None,
            folded: HashSet::new(),
            filter,
            lines: Vec::new(),
            _events: events,
        }
    }

    pub fn show(
        &mut self,
        root: Option<PathBuf>,
        found: Vec<(PathBuf, Vec<Todo>)>,
        cx: &mut Context<Self>,
    ) {
        if self.root != root {
            self.folded.clear();
        }
        (self.root, self.found) = (root, Some(found));
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let words = self.filter.read(cx).value().trim().to_lowercase();
        let found = self.found.as_deref().unwrap_or_default();
        self.lines = arrange(found, self.root.as_deref(), &words, self.tag, &self.folded);
        cx.notify();
    }

    fn open(&self, file: usize, at: usize, cx: &mut Context<Self>) {
        let found = self.found.as_deref().unwrap_or_default();
        if let Some((path, todos)) = found.get(file)
            && let Some(todo) = todos.get(at)
        {
            cx.emit(TodoEvent::Open(path.clone(), todo.range.clone()));
        }
    }

    fn render_line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let found = self.found.as_deref().unwrap_or_default();
        let base = row()
            .id(("todo", index))
            .h(u(24.))
            .w_full()
            .px(u(12.))
            .gap(u(6.))
            .overflow_hidden()
            .hover(move |style| style.bg(hover));
        let line = match self.lines[index] {
            Line::File(file, count) => {
                let path = found[file].0.clone();
                let on_disk = file_of(&path);
                let name = on_disk.file_name().unwrap_or_default().to_string_lossy();
                let shown = match cell_of(&path) {
                    Some((_, cell)) => t!("{name}, cell {cell}", name, cell = cell + 1),
                    None => name.to_string(),
                };
                let folder = shorten(on_disk.parent().unwrap_or(on_disk), self.root.as_deref());
                let arrow = if self.folded.contains(&path) {
                    "chevron-right"
                } else {
                    "chevron-down"
                };
                base.child(icon(arrow, 13., look.hint))
                    .child(file_icon(&name, 14., cx))
                    .child(text(shown, 13., look.fg))
                    .child(text(folder, 12., look.hint).flex_1().min_w_0().truncate())
                    .child(text(count.to_string(), 11.5, look.muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.folded.remove(&path) {
                            this.folded.insert(path.clone());
                        }
                        this.arrange(cx);
                    }))
            }
            Line::Todo(file, at) => {
                let todo = &found[file].1[at];
                let line = t!("line {line}", line = todo.line + 1);
                let (words, tone) = match todo.words.as_str() {
                    "" => (line.clone(), look.hint),
                    words => (words.to_owned(), look.soft),
                };
                base.ps(u(31.))
                    .gap(u(8.))
                    .tooltip(hint(format!("{words}, {line}")))
                    .child(
                        text(todo.tag.label(), 10.5, look.fg)
                            .text_color(color(todo.tag, &look))
                            .font_weight(FontWeight::BOLD)
                            .flex_none()
                            .w(u(40.)),
                    )
                    .child(text(words, 12.5, tone).flex_1().min_w_0().truncate())
                    .child(text((todo.line + 1).to_string(), 11.5, look.hint).flex_none())
                    .on_click(cx.listener(move |this, _, _, cx| this.open(file, at, cx)))
            }
        };
        self.walk.line(index, line, cx).into_any_element()
    }

    fn render_tag(&self, tag: Tag, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = look(cx).clone();
        let found = self.found.iter().flatten();
        let count = found
            .flat_map(|(_, todos)| todos)
            .filter(|todo| todo.tag == tag)
            .count();
        let is_on = self.tag == Some(tag);
        let tone = color(tag, &look);
        row()
            .id(tag.label())
            .role(Role::CheckBox)
            .reachable(cx)
            .aria_label(t!("Only {label}", label = tag.label()))
            .aria_selected(is_on)
            .tooltip(hint(t!("Show only {label}", label = tag.label())))
            .h(u(24.))
            .px(u(9.))
            .gap(u(6.))
            .rounded(u(7.))
            .border_1()
            .border_color(if is_on { tone } else { c(look.line) })
            .when(is_on, |button| button.bg(tone.opacity(0.14)))
            .hover(move |style| style.border_color(tone))
            .child(
                text(tag.label(), 11., look.fg)
                    .text_color(tone)
                    .font_weight(FontWeight::BOLD),
            )
            .child(text(count.to_string(), 11.5, look.muted))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tag = (this.tag != Some(tag)).then_some(tag);
                this.arrange(cx);
            }))
    }

    /// How to write one, for a project without any.
    fn render_help(&self, cx: &App) -> Div {
        let look = look(cx).clone();
        let examples = [
            (Tag::Todo, t("check the input")),
            (Tag::Fixme, t("the total is wrong")),
            (Tag::Bug, t("crashes on an empty file")),
        ];
        let examples = examples.map(|(tag, words)| {
            let part = |words: String| text(words, 12., look.muted).font(look.code_font.clone());
            row()
                .child(part("// ".into()))
                .child(part(tag.label().into()).text_color(color(tag, &look)))
                .child(part(format!(": {words}")))
        });
        let words = t(
            "Nothing is left to do. Comments like these show up here, from all files of the project:",
        );
        column()
            .px(u(14.))
            .pt(u(6.))
            .gap(u(8.))
            .child(paragraph(words, 12.5, look.muted))
            .children(examples)
    }
}

fn shorten(path: &Path, root: Option<&Path>) -> String {
    let inside = root.and_then(|root| path.strip_prefix(root).ok());
    inside.unwrap_or(path).to_string_lossy().into_owned()
}

fn arrange(
    found: &[(PathBuf, Vec<Todo>)],
    root: Option<&Path>,
    words: &str,
    tag: Option<Tag>,
    folded: &HashSet<PathBuf>,
) -> Vec<Line> {
    let mut lines = Vec::new();
    for (file, (path, todos)) in found.iter().enumerate() {
        let is_named = shorten(path, root).to_lowercase().contains(words);
        let shown = todos.iter().enumerate().filter(|(_, todo)| {
            tag.is_none_or(|tag| tag == todo.tag)
                && (is_named || todo.words.to_lowercase().contains(words))
        });
        let shown: Vec<_> = shown.map(|(at, _)| Line::Todo(file, at)).collect();
        if shown.is_empty() {
            continue;
        }
        lines.push(Line::File(file, shown.len()));
        if !folded.contains(path) {
            lines.extend(shown);
        }
    }
    lines
}

impl Render for TodoPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let head = row()
            .h(u(38.))
            .flex_none()
            .px(u(14.))
            .child(heading(t("To do"), cx));
        let Some(found) = &self.found else {
            return column().size_full().child(head);
        };
        if found.is_empty() {
            return column().size_full().child(head).child(self.render_help(cx));
        }
        let field = row()
            .h(u(30.))
            .rounded(u(7.))
            .bg(c(look.field))
            .border_1()
            .border_color(c(look.line))
            .child(
                Input::new(&self.filter)
                    .appearance(false)
                    .flex_1()
                    .text_size(u(13.)),
            );
        let tags = Tag::ALL.map(|tag| self.render_tag(tag, cx));
        let list = uniform_list(
            "todos",
            self.lines.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|index| this.render_line(index, cx)).collect()
            }),
        )
        .track_scroll(&self.walk.scroll)
        .size_full();
        let list = self
            .walk
            .around(list, self.lines.len(), |_| true, window, cx);
        let nothing = self.lines.is_empty().then(|| {
            text(t("Nothing found"), 12., look.muted)
                .px(u(14.))
                .flex_none()
        });
        column()
            .size_full()
            .child(head)
            .child(
                column()
                    .flex_none()
                    .px(u(12.))
                    .pb(u(8.))
                    .gap(u(8.))
                    .child(field)
                    .child(row().flex_wrap().gap(u(6.)).children(tags)),
            )
            .children(nothing)
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn filters_by_words_file_and_tag() {
        let of = |name: &str, text: &str| (PathBuf::from("/p").join(name), find(text, Comments::C));
        let found = [
            of("src/list.c", "// TODO: Grow it\n// BUG: leak"),
            of("tree.c", "// TODO: list its leaves"),
        ];
        let show =
            |words: &str, tag| arrange(&found, Some(Path::new("/p")), words, tag, &HashSet::new());
        assert_eq!(show("", None).len(), 5);
        assert_eq!(show("grow", None), [Line::File(0, 1), Line::Todo(0, 0)]);
        assert_eq!(show("list", None).len(), 5, "the name of a file counts too");
        assert_eq!(
            show("", Some(Tag::Bug)),
            [Line::File(0, 1), Line::Todo(0, 1)]
        );
        assert!(
            show("/p", None).is_empty(),
            "the folder is no part of a name"
        );
        let folded = HashSet::from([found[0].0.clone()]);
        let lines = arrange(&found, None, "", None, &folded);
        assert_eq!(
            lines,
            [Line::File(0, 2), Line::File(1, 1), Line::Todo(1, 0)]
        );
    }
}
