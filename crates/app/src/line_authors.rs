//! Who wrote the lines of a file: in grey words after the line of the cursor, or for
//! every line in a column beside the code. A click opens the commit.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use clover_git::authors::{Origin, Origins};
use clover_words::t;
use clover_workspace::compare;
use gpui_kit::component::input::{EditorState, InputEvent, Rope, RopeExt};
use gpui_kit::{prelude::*, *};

use crate::beside;
use crate::change_marks::Source;
use crate::commits::time;
use crate::history_panel::day;
use crate::look::{Look, c, look, u};
use crate::preferences::settings;
use crate::widgets::{hint, row, text as words};

/// Comparing waits for a pause in typing.
const WAIT: Duration = Duration::from_millis(150);
/// How much of the first line of a message shows.
const MOST_LETTERS: usize = 60;

pub enum LineAuthorsEvent {
    /// Someone wants to see this commit.
    Open(String),
}

type Seen = Option<(Range<usize>, Bounds<Pixels>)>;

fn seen(editor: &EditorState) -> Seen {
    let rows = editor.visible_row_range()?;
    let first = editor.row_bounds(rows.start)?;
    Some((rows, first))
}

/// The committed text and where its lines come from.
struct Known {
    committed: Arc<str>,
    origins: Arc<Origins>,
}

pub struct LineAuthors {
    editor: Entity<EditorState>,
    source: Option<Source>,
    known: Option<Known>,
    /// The source was asked, also when it has no answer.
    was_asked: bool,
    /// The text that `lines` belongs to.
    text: Rope,
    /// The line of the committed text that each line is, unless it is new.
    lines: Vec<Option<usize>>,
    /// Shows the column.
    pub every_line: bool,
    /// Where the words after the code were drawn.
    drawn: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The rows that the column was made for, and where the first one was.
    column_at: Seen,
    /// Where the code is, with the space around it.
    frame: Rc<Cell<Bounds<Pixels>>>,
    asking: Option<Task<()>>,
    comparing: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<LineAuthorsEvent> for LineAuthors {}

impl LineAuthors {
    pub fn new(editor: Entity<EditorState>, cx: &mut Context<Self>) -> Self {
        let subscriptions = [
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.compare(WAIT, cx);
                }
            }),
            // The cursor may be in another line, or the code may have scrolled.
            cx.observe(&editor, |_, _, cx| cx.notify()),
        ];
        Self {
            text: editor.read(cx).text().clone(),
            editor,
            source: None,
            known: None,
            was_asked: false,
            lines: Vec::new(),
            every_line: false,
            drawn: Rc::default(),
            column_at: None,
            frame: Rc::default(),
            asking: None,
            comparing: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// The repository may have changed.
    pub fn follow(&mut self, source: Source, cx: &mut Context<Self>) {
        let is_same = self.source.as_ref().is_some_and(|before| {
            before.commit == source.commit && before.committed_name == source.committed_name
        });
        self.source = Some(source);
        if !is_same {
            // The old answers stay until the new ones are there.
            self.was_asked = false;
            cx.notify();
        }
    }

    /// Git needs a while for a long file, so only one that someone looks at is read.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone().filter(|_| !self.was_asked) else {
            return;
        };
        self.was_asked = true;
        let work = cx.background_executor().spawn(async move {
            let (commit, name) = (&source.commit, &source.committed_name);
            let committed = source.read(commit, name)?;
            match source.repository.origins(commit, name) {
                Ok(origins) => Some(Known {
                    committed,
                    origins: Arc::new(origins),
                }),
                Err(problem) => {
                    eprintln!("Git can't tell who wrote {name}: {problem}");
                    None
                }
            }
        });
        self.asking = Some(cx.spawn(async move |this, cx| {
            let known = work.await;
            let _ = this.update(cx, |this, cx| {
                this.known = known;
                this.lines.clear();
                this.compare(Duration::ZERO, cx);
                cx.notify();
            });
        }));
    }

    fn compare(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let Some(known) = &self.known else { return };
        let committed = known.committed.clone();
        self.comparing = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(now) = this.read_with(cx, |this, cx| this.editor.read(cx).text().clone()) else {
                return;
            };
            let text = now.clone();
            let work = cx
                .background_executor()
                .spawn(async move { same_lines(&committed, &text.to_string()) });
            let lines = work.await;
            let _ = this.update(cx, |this, cx| {
                this.text = now;
                this.lines = lines;
                cx.notify();
            });
        }));
    }

    fn has_column(&self) -> bool {
        self.every_line && self.known.is_some()
    }

    fn origin(&self, row: usize) -> Option<&Origin> {
        let line = (*self.lines.get(row)?)?;
        self.known.as_ref()?.origins.of(line)
    }

    /// What stands after the line of the cursor.
    fn beside_cursor(&self, cx: &App) -> Option<(usize, String)> {
        let editor = self.editor.read(cx);
        let is_wanted = settings(cx).editor.line_author && !self.every_line;
        if !is_wanted || *editor.text() != self.text {
            return None;
        }
        let row = editor.cursor_position().line as usize;
        let origin = self.origin(row)?;
        Some((row, sentence(origin)))
    }

    /// A click in the editor. Returns whether it was on the words after the code.
    fn click(&self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if !self.drawn.get().is_some_and(|it| it.contains(&position)) {
            return false;
        }
        let row = self.editor.read(cx).cursor_position().line as usize;
        let Some(origin) = self.origin(row) else {
            return false;
        };
        cx.emit(LineAuthorsEvent::Open(origin.commit.clone()));
        true
    }

    /// The lines on the screen that come from the same commit, one after the other.
    fn groups(&self, shown: Range<usize>) -> Vec<Range<usize>> {
        let mut groups: Vec<Range<usize>> = Vec::new();
        for row in shown.start..shown.end.min(self.lines.len()) {
            match groups.last_mut() {
                Some(last)
                    if self.origin(last.start).map(|it| &it.commit)
                        == self.origin(row).map(|it| &it.commit) =>
                {
                    last.end = row + 1;
                }
                _ => groups.push(row..row + 1),
            }
        }
        groups
    }

    fn column(&self, look: &Look, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let editor = self.editor.read(cx);
        let frame = self.frame.get();
        let shown = editor.visible_row_range().unwrap_or(0..0);
        // An empty line after the last break belongs to nobody.
        let count = editor.text().lines_len();
        let is_open = count > 0 && editor.text().line_len(count - 1) == 0;
        let shown = shown.start..shown.end.min(count - usize::from(is_open));
        let places: Vec<_> = self
            .groups(shown)
            .into_iter()
            .filter_map(|group| {
                let first = editor.row_bounds(group.start)?;
                let last = editor.row_bounds(group.end - 1)?;
                Some((group, first, last))
            })
            .collect();
        let line = editor.line_height().unwrap_or(px(20.));
        let hover = c(look.pick);
        let parts = places.into_iter().map(|(group, first, last)| {
            let origin = self.origin(group.start).cloned();
            let place = row()
                .id(("origin", group.start))
                .absolute()
                .top(first.top() - frame.top())
                .left_0()
                .w_full()
                .h(last.bottom() - first.top())
                .items_start()
                .px(u(10.))
                .border_t_1()
                .border_color(c(look.edge));
            let Some(origin) = origin else {
                return place.child(
                    row()
                        .h(line)
                        .child(words(t("Not committed"), 11.5, look.muted).italic()),
                );
            };
            let name = if origin.is_mine {
                t("You").to_owned()
            } else {
                origin.author.clone()
            };
            let commit = origin.commit.clone();
            place
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .tooltip(hint(format!(
                    "{}\n{}, {}",
                    origin.subject,
                    origin.author,
                    day(time(origin.when))
                )))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(LineAuthorsEvent::Open(commit.clone()));
                }))
                .child(
                    row()
                        .w_full()
                        .h(line)
                        .gap(u(8.))
                        .child(words(name, 11.5, look.soft).flex_1().min_w_0().truncate())
                        .child(words(day(time(origin.when)), 11., look.muted).flex_none()),
                )
        });
        div()
            .relative()
            .flex_none()
            .w(u(210.))
            .h_full()
            .overflow_hidden()
            .border_r_1()
            .border_color(c(look.edge))
            .children(parts)
    }
}

/// The line of the committed text that each line now is.
fn same_lines(committed: &str, now: &str) -> Vec<Option<usize>> {
    let count = now.split('\n').count();
    let mut lines = Vec::with_capacity(count);
    let mut before = 0;
    for part in compare::parts(committed, now) {
        let same = part.after.start - lines.len();
        lines.extend((before..before + same).map(Some));
        lines.extend(part.after.map(|_| None));
        before = part.before.end;
    }
    let left = count.saturating_sub(lines.len());
    lines.extend((before..before + left).map(Some));
    lines
}

fn sentence(origin: &Origin) -> String {
    let who = if origin.is_mine {
        t("You")
    } else {
        &origin.author
    };
    let mut subject: String = origin.subject.chars().take(MOST_LETTERS).collect();
    if subject.len() < origin.subject.len() {
        subject.push('…');
    }
    let day = day(time(origin.when));
    // Within a sentence, "Today" isn't a name.
    let day = match day.as_str() {
        "Today" | "Yesterday" => day.to_lowercase(),
        _ => day,
    };
    format!("{who}, {day}: {subject}")
}

/// Puts the editor of a file into this. It keeps quiet while the debugger writes its
/// values after the code.
pub fn around(view: AnyElement, authors: &Entity<LineAuthors>, is_quiet: bool) -> AnyElement {
    let clicked = authors.clone();
    let code = div()
        .id("authors")
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .capture_any_mouse_down(move |event, _, cx| {
            if event.button == MouseButton::Left
                && clicked.update(cx, |authors, cx| authors.click(event.position, cx))
            {
                cx.stop_propagation();
            }
        })
        .child(view)
        .child(after_code(authors, is_quiet));
    // The code comes first, because the column needs to know where its lines are.
    div()
        .flex()
        .flex_row_reverse()
        .size_full()
        .child(code)
        .child(authors.clone())
        .into_any_element()
}

/// Draws once the editor has, so that the words never lag behind while it scrolls.
fn after_code(authors: &Entity<LineAuthors>, is_quiet: bool) -> impl IntoElement {
    let (before, authors) = (authors.clone(), authors.clone());
    canvas(
        move |_, window, cx| {
            let drawn = before.read(cx).drawn.get()?;
            Some(window.insert_hitbox(drawn, HitboxBehavior::Normal))
        },
        move |frame, hitbox: Option<Hitbox>, window, cx| {
            if let Some(hitbox) = hitbox {
                window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            }
            let read = authors.read(cx);
            read.frame.set(frame);
            if read.has_column() && read.column_at != seen(read.editor.read(cx)) {
                // Only now it is known where the lines are after scrolling.
                let authors = authors.clone();
                window.on_next_frame(move |_, cx| authors.update(cx, |_, cx| cx.notify()));
            }
            let drawn = read.drawn.clone();
            let words = read.beside_cursor(cx).filter(|_| !is_quiet);
            let found = words
                .and_then(|(row, words)| Some((beside::end_of(read.editor.read(cx), row)?, words)));
            let color = c(look(cx).hint);
            drawn
                .set(found.map(|(end, words)| beside::write(words, end, color, frame, window, cx)));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl Render for LineAuthors {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.every_line || settings(cx).editor.line_author {
            self.ask(cx);
        }
        let look = look(cx).clone();
        if self.has_column() {
            self.column_at = seen(self.editor.read(cx));
            self.column(&look, cx).into_any_element()
        } else {
            div().into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn follows_lines_through_changes() {
        let lines = |now| same_lines("a\nb\nc\nd\n", now);
        assert_eq!(
            lines("a\nb\nc\nd\n"),
            [Some(0), Some(1), Some(2), Some(3), Some(4)]
        );
        assert_eq!(
            lines("new\na\nB\nc\n"),
            [None, Some(0), None, Some(2), Some(4)]
        );
        assert_eq!(lines(""), [Some(4)]);
    }

    #[test]
    fn says_who_wrote_a_line() {
        let origin = Origin {
            author: "Ada".into(),
            when: 1_000_000_000,
            subject: "ü".repeat(70),
            ..Origin::default()
        };
        let words = sentence(&origin);
        assert!(words.starts_with("Ada, 9 September 2001: ü"), "{words}");
        assert!(words.ends_with("ü…"));
        let mine = Origin {
            is_mine: true,
            subject: "Start".into(),
            ..origin
        };
        assert_eq!(sentence(&mine), "You, 9 September 2001: Start");
    }
}
