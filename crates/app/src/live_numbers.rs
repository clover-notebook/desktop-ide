//! The numbers in the code while a program runs with them: a hand can drag one, and the
//! program follows at once. What starts the program is in `workbench/live.rs`.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clover_live::{Board, Build, Kind, Literal};
use clover_words::t;
use gpui_kit::component::input::{EditorState, Rope, RopeExt};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::preferences::settings;
use crate::sides::Sides;
use crate::widgets::{row, text};

/// How long a number shines after it changed.
const SHINE: Duration = Duration::from_millis(700);
/// A hand that moves less than this only clicked.
const CLICK: f32 = 3.;

struct Number {
    /// Its place on the board.
    slot: usize,
    /// What the program was built with.
    kind: Kind,
    range: Range<usize>,
    changed: Option<Instant>,
    /// It needs another type now, or isn't finished.
    waits: bool,
}

struct Source {
    path: PathBuf,
    text: String,
    numbers: Vec<Number>,
}

struct Running {
    /// The terminal of the program.
    place: EntityId,
    board: Board,
    sources: Vec<Source>,
    /// Something changed that only a new run can show.
    is_behind: bool,
}

struct Drag {
    editor: WeakEntity<EditorState>,
    path: PathBuf,
    number: usize,
    from: Point<Pixels>,
    /// What it was before.
    literal: Literal,
    before: String,
    has_moved: bool,
}

#[derive(Default)]
pub struct LiveNumbers {
    running: Option<Running>,
    drag: Option<Drag>,
}

struct Shared(Entity<LiveNumbers>);

impl Global for Shared {}

impl LiveNumbers {
    /// The program in this terminal reads the numbers of the build from now on.
    pub fn start(&mut self, place: EntityId, build: Build, board: Board, cx: &mut Context<Self>) {
        let sources = build.sources.into_iter().map(|source| Source {
            path: source.path,
            text: source.text,
            numbers: source
                .numbers
                .into_iter()
                .map(|(slot, number)| Number {
                    slot,
                    kind: number.literal.kind,
                    range: number.range,
                    changed: None,
                    waits: false,
                })
                .collect(),
        });
        self.running = Some(Running {
            place,
            board,
            sources: sources.collect(),
            is_behind: false,
        });
        self.drag = None;
        cx.notify();
    }

    pub fn end(&mut self, place: EntityId, cx: &mut Context<Self>) {
        if self.running.take_if(|it| it.place == place).is_some() {
            self.drag = None;
            cx.notify();
        }
    }

    fn source(&self, path: &Path) -> Option<&Source> {
        let sources = &self.running.as_ref()?.sources;
        sources.iter().find(|source| source.path == path)
    }

    /// A text changed, by a hand on a number or in any other way.
    pub fn follow(&mut self, path: &Path, now: &Rope, cx: &mut Context<Self>) {
        let Some(running) = &mut self.running else {
            return;
        };
        let mut sources = running.sources.iter_mut();
        let Some(source) = sources.find(|source| source.path == path) else {
            return;
        };
        if *now == *source.text.as_str() {
            return;
        }
        let now = now.to_string();
        let edit = Edit::between(&source.text, &now);
        let mut is_ours = false;
        let mut failed = false;
        source.numbers.retain_mut(|number| {
            let was_touched = edit.touches(&number.range);
            number.range = match edit.moved(&number.range, &now) {
                Some(range) => range,
                None => return false,
            };
            if was_touched {
                is_ours |= edit.is_inside(&number.range);
                let value = Literal::read(&now[number.range.clone()]);
                let value = value.and_then(|it| it.for_kind(number.kind));
                number.waits = value.is_none();
                if let Some(value) = value {
                    failed |= running.board.set(number.slot, value).is_err();
                    number.changed = Some(Instant::now());
                }
            }
            true
        });
        source.text = now;
        running.is_behind |= failed || !is_ours;
        cx.notify();
    }

    fn at(&self, path: &Path, editor: &EditorState, position: Point<Pixels>) -> Option<usize> {
        let source = self.source(path)?;
        let hit = editor.hit_test(position)?;
        let row = hit.row?;
        let text = editor.text();
        let start = text.line_start_offset(row);
        let line = start..start + text.line_len(row);
        let mut numbers = source.numbers.iter().enumerate();
        numbers.find_map(|(index, number)| {
            let is_here = line.contains(&number.range.start)
                && editor
                    .range_to_bounds(&number.range)
                    .is_some_and(|bounds| bounds.contains(&position));
            is_here.then_some(index)
        })
    }

    /// Takes a number in the hand. Says whether there is one.
    fn take(
        &mut self,
        path: &Path,
        editor: &Entity<EditorState>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let read = editor.read(cx);
        let Some(number) = self.at(path, read, position) else {
            return false;
        };
        let Some(source) = self.source(path) else {
            return false;
        };
        let before = source.text[source.numbers[number].range.clone()].to_owned();
        let Some(literal) = Literal::read(&before) else {
            return false;
        };
        self.drag = Some(Drag {
            editor: editor.downgrade(),
            path: path.to_owned(),
            number,
            from: position,
            literal,
            before,
            has_moved: false,
        });
        cx.notify();
        true
    }
}

/// Moves the number in the hand. The text of the editor is the only copy, and everything
/// else follows it.
fn drag(live: &Entity<LiveNumbers>, event: &MouseMoveEvent, window: &mut Window, cx: &mut App) {
    let written = live.update(cx, |live, cx| {
        let distance = {
            let drag = live.drag.as_ref()?;
            event.position.x - drag.from.x
        };
        let drag = live.drag.as_mut()?;
        let editor = drag.editor.upgrade()?;
        let is_first = !drag.has_moved;
        if is_first && distance.abs() < px(CLICK) {
            return None;
        }
        drag.has_moved = true;
        let distance = f64::from(f32::from(distance) / zoom(cx));
        let value = drag.literal.moved(distance, event.modifiers.shift);
        let new = drag.literal.write(value);
        let (path, number) = (drag.path.clone(), drag.number);
        let source = live.source(&path)?;
        let range = source.numbers.get(number)?.range.clone();
        let old = source.text.get(range.clone())?;
        // `a-5` would become `a--5`.
        let after_minus = source.text[..range.start].ends_with('-');
        let new = match new.starts_with('-') && (after_minus || old.starts_with('(')) {
            true => format!("({new})"),
            false => new,
        };
        (old != new).then_some((editor, range, new, is_first))
    });
    let Some((editor, range, new, is_first)) = written else {
        return;
    };
    editor.update(cx, |editor, cx| {
        if is_first {
            // One Undo brings back what it was before the hand came.
            editor.begin_undo_group();
        }
        let start = range.start;
        editor.set_selected_range(range, cx);
        editor.replace(new, window, cx);
        editor.set_selected_range(start..start, cx);
    });
}

/// The hand lets go. A click without a movement puts the cursor there, as always.
fn let_go(live: &Entity<LiveNumbers>, position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let Some((drag, clicked)) = live.update(cx, |live, cx| {
        cx.notify();
        let drag = live.drag.take()?;
        let number = live.source(&drag.path)?.numbers.get(drag.number);
        let clicked = number.map(|number| number.range.clone());
        Some((drag, clicked))
    }) else {
        return;
    };
    let Some(editor) = drag.editor.upgrade() else {
        return;
    };
    editor.update(cx, |editor, cx| {
        if drag.has_moved {
            editor.end_undo_group();
        } else if let Some((range, bounds)) = clicked.and_then(|range| {
            let bounds = editor.range_to_bounds(&range)?;
            Some((range, bounds))
        }) {
            let share = (position.x - bounds.left()) / bounds.size.width;
            let letters = (share.clamp(0., 1.) * range.len() as f32).round();
            let offset = range.start + letters as usize;
            editor.set_selected_range(offset..offset, cx);
        }
        window.focus(&editor.focus_handle(cx), cx);
    });
}

/// The one place where two texts differ.
struct Edit {
    before: Range<usize>,
    /// Where the new part ends.
    end: usize,
}

impl Edit {
    fn between(before: &str, now: &str) -> Self {
        let (old, new) = (before.as_bytes(), now.as_bytes());
        let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let most = old.len().min(new.len()) - start;
        let same = old.iter().rev().zip(new.iter().rev()).take(most);
        let tail = same.take_while(|(a, b)| a == b).count();
        Self {
            before: start..old.len() - tail,
            end: new.len() - tail,
        }
    }

    fn touches(&self, range: &Range<usize>) -> bool {
        self.before.start <= range.end && range.start <= self.before.end
    }

    /// Whether it wrote nothing outside of this number. `range` is the one afterwards.
    fn is_inside(&self, range: &Range<usize>) -> bool {
        range.start <= self.before.start && self.end <= range.end
    }

    /// Where a number is afterwards. Nothing if it is gone.
    fn moved(&self, range: &Range<usize>, now: &str) -> Option<Range<usize>> {
        let shift = self.end as i64 - self.before.end as i64;
        let shifted = |at: usize| (at as i64 + shift) as usize;
        if range.end < self.before.start {
            return Some(range.clone());
        }
        if self.before.end < range.start {
            return Some(shifted(range.start)..shifted(range.end));
        }
        let start = range.start.min(self.before.start);
        let end = shifted(range.end.max(self.before.end));
        let written = now.get(start..end)?;
        // What someone writes beside a number isn't a part of it.
        let is_part = |it: char| it.is_ascii_alphanumeric() || matches!(it, '.' | '-' | '(' | ')');
        let inside = written.trim_start_matches(|it| !is_part(it));
        let inside = &inside[..inside.find(|it| !is_part(it)).unwrap_or(inside.len())];
        let inside = match Literal::read(inside) {
            Some(_) => inside,
            None => inside.trim_matches(|it| matches!(it, '(' | ')')),
        };
        let start = start + (inside.as_ptr() as usize - written.as_ptr() as usize);
        let is_one =
            inside.starts_with(|it: char| it.is_ascii_digit() || matches!(it, '.' | '-' | '('));
        // An empty place can still get a new number.
        (is_one || range.start == start && inside.is_empty()).then(|| start..start + inside.len())
    }
}

pub fn share(live: &Entity<LiveNumbers>, cx: &mut App) {
    cx.set_global(Shared(live.clone()));
}

struct Shown {
    bounds: Bounds<Pixels>,
    hitbox: Hitbox,
    /// From 1 to 0 after a change.
    shine: f32,
    is_held: bool,
    waits: bool,
}

/// Puts an editor into this, so that the numbers in it can be moved while their program
/// runs.
pub fn around(
    view: AnyElement,
    editor: &Entity<EditorState>,
    path: Option<PathBuf>,
    cx: &App,
) -> AnyElement {
    let live = cx.try_global::<Shared>().map(|shared| shared.0.clone());
    let Some((live, path)) = live.zip(path) else {
        return view;
    };
    let read = live.read(cx);
    if read.source(&path).is_none_or(|it| it.numbers.is_empty()) {
        return view;
    }
    let is_behind = read.running.as_ref().is_some_and(|it| it.is_behind);
    let bubble = read.render_bubble(editor, cx);
    let (taken, taken_in, taken_path) = (live.clone(), editor.clone(), path.clone());
    let layer = {
        let (editor, find) = (editor.clone(), live.clone());
        canvas(
            move |frame, window, cx| {
                let numbers = shown(find.read(cx), &path, editor.read(cx), frame);
                let numbers = numbers
                    .into_iter()
                    .map(|(bounds, shine, is_held, waits)| Shown {
                        hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
                        bounds,
                        shine,
                        is_held,
                        waits,
                    });
                numbers.collect::<Vec<_>>()
            },
            move |frame, numbers, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds: frame }), |window| {
                    paint(&numbers, window, cx);
                });
                if live.read(cx).drag.is_none() {
                    return;
                }
                let moved = live.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        drag(&moved, event, window, cx);
                        cx.stop_propagation();
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let_go(&live, event.position, window, cx);
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    };
    div()
        .relative()
        .size_full()
        .child(view)
        .capture_any_mouse_down(move |event, _, cx| {
            let is_plain = event.button == MouseButton::Left
                && event.click_count == 1
                && !event.modifiers.modified();
            let held = is_plain
                && taken.update(cx, |live, cx| {
                    live.take(&taken_path, &taken_in, event.position, cx)
                });
            if held {
                cx.stop_propagation();
            }
        })
        .child(layer)
        .child(render_sign(is_behind, cx))
        .children(bubble)
        .into_any_element()
}

type Place = (Bounds<Pixels>, f32, bool, bool);

fn shown(
    live: &LiveNumbers,
    path: &Path,
    editor: &EditorState,
    frame: Bounds<Pixels>,
) -> Vec<Place> {
    let (Some(source), Some(rows)) = (live.source(path), editor.visible_row_range()) else {
        return Vec::new();
    };
    let text = editor.text();
    let last = rows.end.min(text.lines_len());
    let start = text.line_start_offset(rows.start.min(last));
    let end = match last < text.lines_len() {
        true => text.line_start_offset(last),
        false => text.len(),
    };
    let held = live.drag.as_ref().filter(|drag| drag.path == path);
    let held = held.map(|drag| drag.number);
    let numbers = source.numbers.iter().enumerate();
    numbers
        .filter(|(_, it)| start <= it.range.start && it.range.end <= end)
        .filter_map(|(index, number)| {
            let bounds = editor.range_to_bounds(&number.range)?;
            let age = number.changed.map_or(SHINE, |it| it.elapsed());
            let shine = 1. - age.as_secs_f32() / SHINE.as_secs_f32();
            let is_seen = bounds.intersects(&frame) && bounds.size.width > px(0.);
            is_seen.then_some((bounds, shine.max(0.), held == Some(index), number.waits))
        })
        .collect()
}

fn paint(numbers: &[Shown], window: &mut Window, cx: &App) {
    let look = look(cx);
    let size = zoom(cx);
    let mut is_moving = false;
    for number in numbers {
        let color = c(if number.waits { look.warn } else { look.accent });
        let is_pointed = number.is_held || number.hitbox.is_hovered(window);
        let strength = match is_pointed {
            true => 0.28,
            false => 0.07 + 0.3 * number.shine,
        };
        let around = number.bounds.dilate(px(1.5 * size));
        window.paint_quad(quad(
            around,
            px(4. * size),
            color.opacity(strength),
            px(if is_pointed { 1. } else { 0. }),
            color.opacity(0.7),
            BorderStyle::Solid,
        ));
        // A row of dots, which says that a hand can move it.
        let (dot, gap) = (px(1.5 * size), px(4. * size));
        let mut x = number.bounds.left();
        while !is_pointed && x < number.bounds.right() {
            let at = point(x, number.bounds.bottom() - dot);
            let dot = Bounds::new(at, gpui_kit::size(dot, dot));
            window.paint_quad(fill(dot, color.opacity(0.75)));
            x += gap;
        }
        let cursor = CursorStyle::ResizeLeftRight;
        match number.is_held {
            // Also where the hand left the number behind.
            true => window.set_window_cursor_style(cursor),
            false => window.set_cursor_style(cursor, &number.hitbox),
        }
        is_moving |= number.shine > 0.;
    }
    if is_moving {
        window.request_animation_frame();
    }
}

impl LiveNumbers {
    /// What the number was and what it is, over the hand.
    fn render_bubble(&self, editor: &Entity<EditorState>, cx: &App) -> Option<AnyElement> {
        let drag = self.drag.as_ref().filter(|drag| drag.has_moved)?;
        if drag.editor.entity_id() != editor.entity_id() {
            return None;
        }
        let source = self.source(&drag.path)?;
        let range = source.numbers.get(drag.number)?.range.clone();
        let bounds = editor.read(cx).range_to_bounds(&range)?;
        let look = look(cx);
        let now = source.text.get(range)?.to_owned();
        let size = f32::from(settings(cx).editor.font_size);
        let card = row()
            .gap(u(8.))
            .px(u(11.))
            .py(u(6.))
            .rounded(u(9.))
            .border_1()
            .border_color(c(look.line))
            .bg(look.floating())
            .shadow_lg()
            .font(look.code_font.clone())
            .child(text(drag.before.clone(), size * 0.92, look.muted))
            .child(text("→", size * 0.92, look.muted))
            .child(text(now, size * 1.1, look.accent));
        let at = point(bounds.left(), bounds.top() - px(8. * zoom(cx)));
        let over = anchored()
            .anchor(Anchor::BottomLeft)
            .position(at)
            .snap_to_window_with_margin(px(8.))
            .child(card);
        Some(deferred(over).into_any_element())
    }
}

/// Says what can be done now, because nobody would guess it.
fn render_sign(is_behind: bool, cx: &App) -> Div {
    let look = look(cx);
    let (color, words) = match is_behind {
        true => (look.warn, t("Live. Other changes need a new run")),
        false => (look.accent, t("Live. Drag a number")),
    };
    row()
        .absolute()
        .top(u(10.))
        .right(u(96.))
        .gap(u(7.))
        .ps(u(10.))
        .pe(u(12.))
        .h(u(26.))
        .rounded(u(13.))
        .border_1()
        .border_color(c(color).opacity(0.45))
        .bg(look.floating())
        .child(div().size(u(7.)).rounded(u(4.)).bg(c(color)))
        .child(text(words, 12., look.soft))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    /// Where the number `5` of the first text is in the second one.
    fn follow(before: &str, now: &str) -> Option<String> {
        let at = before.find('5').unwrap();
        let moved = Edit::between(before, now).moved(&(at..at + 1), now)?;
        Some(now[moved].to_owned())
    }

    #[test]
    fn follows_a_number_through_changes() {
        let is = |before, now, number: &str| {
            assert_eq!(follow(before, now).as_deref(), Some(number), "{now}");
        };
        is("x = 5;", "speed = 5;", "5");
        is("x = 5;", "x = 5; // fast", "5");
        is("x = 5;", "x = 57;", "57");
        is("x = 5;", "x = 5.5;", "5.5");
        is("x = 5;", "x = -12;", "-12");
        is("x = a-5;", "x = a-(-3);", "(-3)");
        is("f(5);", "f(5, 6);", "5");
        is("f(5);", "f();", "");
        is("f(5);", "f(5 );", "5");
        is("x = 5;", "x = 5 + 2;", "5");
        assert_eq!(follow("x = 5;", "x = size;"), None);
        assert_eq!(follow("a\nx = 5;\nb", "a\nb"), None);
    }

    #[test]
    fn knows_what_needs_a_new_run() {
        let is_inside = |now: &str| {
            let edit = Edit::between("x = 5;", now);
            edit.is_inside(&edit.moved(&(4..5), now).unwrap())
        };
        assert!(is_inside("x = 57;"));
        assert!(is_inside("x = 12;"));
        assert!(!is_inside("x = 5 + 2;"));
    }
}
