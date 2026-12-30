//! The keys of Vim in the editors. `clover-vim` decides what a key does. This gives it
//! the text, applies its answer and draws the cursor.

use std::collections::HashMap;
use std::ops::Range;

use clover_vim::{Ask, Key, Local, Look, Mode, Outcome, Scroll, Shape, Vim};
use gpui_kit::component::input::{EditorState, Rope, RopeExt};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look};
use crate::preferences::settings;

/// Places of a search that are marked at most. The others are too small to see.
const MOST_PLACES: usize = 500;
/// Letters that keep their shortcut with Ctrl, because Vim has other keys for the same.
/// A Mac has its Command key for shortcuts.
const LEFT_TO_APP: &str = "ghjklnpqst";

#[derive(Default)]
pub struct VimKeys {
    vim: Vim,
    editors: HashMap<EntityId, Kept>,
    /// Shown until the next key.
    message: Option<String>,
    /// What the system is still putting together, such as ^ before the letter below it.
    unfinished: String,
}

/// Letters that the system put together from several keys.
pub struct Composed(pub String);

impl EventEmitter<Composed> for VimKeys {}

/// Editors share the registers, wherever they are.
struct Shared(Entity<VimKeys>);

impl Global for Shared {}

/// What belongs to one editor.
#[derive(Default)]
struct Kept {
    me: Local,
    /// The text after the last key. Another one was changed by Undo or the mouse.
    text: Rope,
    /// The selections that we made. Others come from the mouse.
    selections: Vec<(Range<usize>, bool)>,
    /// Everything until Escape is one step for Undo.
    is_grouped: bool,
}

/// What happened with a key.
#[derive(Default)]
pub struct Done {
    pub is_taken: bool,
    pub ask: Option<Ask>,
    pub has_more: bool,
}

/// For the status bar.
pub struct Status {
    pub mode: &'static str,
    /// A command so far, or the line after a colon.
    pub typed: String,
    pub is_asking: bool,
    pub recording: Option<char>,
    pub message: Option<String>,
}

/// The key as Vim knows it, or nothing if it belongs to the app or to the system.
pub fn read_key(keystroke: &Keystroke, takes_ctrl: bool) -> Option<Key> {
    let Modifiers {
        control,
        alt,
        shift,
        platform,
        ..
    } = keystroke.modifiers;
    if platform {
        return None;
    }
    let typed = keystroke.key_char.as_deref().unwrap_or_default();
    let mut letters = typed.chars();
    let typed = match (letters.next(), letters.next()) {
        (Some(letter), None) if !letter.is_control() => Some(Key::Char(letter)),
        _ => None,
    };
    if alt {
        // Such as [ and { on many keyboards, with Alt Gr or on a Mac with Option.
        return typed.filter(|_| control || cfg!(target_os = "macos"));
    }
    if control {
        let mut letters = keystroke.key.chars();
        let letter = letters.next().filter(|_| letters.next().is_none());
        let letter =
            letter.filter(|letter| !shift && "abcdefghijklmnopqrstuvwxyz[]^".contains(*letter));
        let is_free = |letter: &char| cfg!(target_os = "macos") || !LEFT_TO_APP.contains(*letter);
        let letter = letter.filter(|letter| takes_ctrl && is_free(letter));
        return letter.map(|letter| match letter {
            '[' => Key::Escape,
            letter => Key::Ctrl(letter),
        });
    }
    let named = match keystroke.key.as_str() {
        "escape" => Key::Escape,
        "tab" if shift => Key::BackTab,
        "backspace" => Key::Backspace,
        "space" => Key::Char(' '),
        // With Shift they select, or run a cell.
        _ if shift => return typed,
        "enter" => Key::Enter,
        "tab" => Key::Tab,
        "delete" => Key::Delete,
        "insert" => Key::Insert,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        _ => return typed,
    };
    Some(named)
}

impl VimKeys {
    pub fn new(cx: &mut App) -> Entity<Self> {
        let keys = cx.new(|_| Self::default());
        cx.set_global(Shared(keys.clone()));
        keys
    }

    /// Gives a key to Vim, or lets it go on with a macro if there is none.
    pub fn press(
        &mut self,
        key: Option<Key>,
        editor: &Entity<EditorState>,
        comment: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Done {
        let id = editor.entity_id();
        if !self.editors.contains_key(&id) {
            cx.observe_release(editor, move |this, _, _| {
                this.editors.remove(&id);
            })
            .detach();
        }
        let kept = self.editors.entry(id).or_default();
        let read = editor.read(cx);
        let text = read.text().to_string();
        if *read.text() != kept.text {
            kept.me.follow(&kept.text.to_string(), &text);
        }
        let tabs = read.indent_tab_size();
        let indent = match tabs.hard_tabs {
            true => "\t".to_owned(),
            false => " ".repeat(tabs.tab_size),
        };
        let map = read.display_map();
        let screen = read.visible_row_range().unwrap_or_default();
        self.vim.uses_clipboard = settings(cx).editor.vim_clipboard;
        let was_writing = is_writing(&kept.me);
        let look = Look {
            text: &text,
            selection: match read.selections() == kept.selections {
                true => extent(&kept.selections),
                false => read.selected_range(),
            },
            is_reversed: read.is_selection_reversed(),
            screen: map.display_row_to_buffer_line(screen.start)
                ..map.display_row_to_buffer_line(screen.end.saturating_sub(1)) + 1,
            tab: tabs.tab_size,
            indent: &indent,
            comment,
            clipboard: &|| cx.read_from_clipboard()?.text(),
        };
        let outcome = match key {
            Some(key) => self.vim.key(key, &mut kept.me, &look),
            None => self.vim.go_on(&mut kept.me, &look),
        };
        self.message.clone_from(&outcome.message);
        self.unfinished.clear();
        if let Some(copied) = &outcome.copied {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        }
        if outcome.is_taken || key.is_none() {
            editor.update(cx, |state, cx| {
                kept.apply(&outcome, tabs.tab_size, state, window, cx);
            });
        }
        kept.text = editor.read(cx).text().clone();
        // Letters without a meaning must not end up in the text.
        let is_letter = matches!(
            key,
            Some(
                Key::Char(_) | Key::Enter | Key::Tab | Key::BackTab | Key::Backspace | Key::Delete
            )
        );
        cx.notify();
        Done {
            is_taken: outcome.is_taken || is_letter && !was_writing,
            ask: outcome.ask,
            has_more: outcome.has_more,
        }
    }

    /// Whether the editor waits for the first key of a command.
    pub fn is_idle(&self, editor: &Entity<EditorState>) -> bool {
        let kept = self.editors.get(&editor.entity_id());
        kept.is_none_or(|kept| kept.me.mode == Mode::Normal && kept.me.typed().is_empty())
    }

    pub fn is_writing(&self, editor: &Entity<EditorState>) -> bool {
        let kept = self.editors.get(&editor.entity_id());
        kept.is_some_and(|kept| is_writing(&kept.me))
    }

    pub fn status(&self, editor: &Entity<EditorState>) -> Status {
        let none = Local::default();
        let kept = self.editors.get(&editor.entity_id());
        let me = kept.map_or(&none, |kept| &kept.me);
        Status {
            mode: match me.mode {
                Mode::Normal => "NORMAL",
                Mode::Insert => "INSERT",
                Mode::Replace => "REPLACE",
                Mode::Visual(Shape::Char) => "VISUAL",
                Mode::Visual(Shape::Line) => "V-LINE",
                Mode::Visual(Shape::Block) => "V-BLOCK",
            },
            typed: me.typed() + &self.unfinished,
            is_asking: me.is_asking(),
            recording: self.vim.recording(),
            message: self.message.clone(),
        }
    }

    pub fn say(&mut self, words: String, cx: &mut Context<Self>) {
        self.message = Some(words);
        cx.notify();
    }

    /// The cursor and the places of a search, in the part of the text on the screen.
    fn marks(&self, editor: &Entity<EditorState>, cx: &App) -> Marks {
        let state = editor.read(cx);
        let mut marks = Marks::default();
        let kept = self.editors.get(&editor.entity_id());
        let mode = kept.map_or(Mode::Normal, |kept| kept.me.mode);
        let is_ours = kept.is_some_and(|kept| kept.selections == state.selections());
        let cursor = match kept {
            Some(kept) if is_ours => Some(kept.me.cursor()),
            _ => state.selected_range().is_empty().then(|| state.cursor()),
        };
        if mode != Mode::Insert {
            let cursor = cursor.map(|at| at.min(state.text().len()));
            marks.cursor = cursor.map(|at| (letter_at(state.text(), at), mode == Mode::Replace));
        }
        let Some(rows) = state.visible_row_range() else {
            return marks;
        };
        if let Some(pattern) = self.vim.shown_pattern() {
            let (map, text) = (state.display_map(), state.text());
            let first = map.display_row_to_buffer_line(rows.start);
            let last = map.display_row_to_buffer_line(rows.end.saturating_sub(1));
            let shown = part_of_lines(text, first, last);
            let start = shown.start;
            let part = text.slice(shown).to_string();
            let found = pattern.find_iter(&part).filter(|found| !found.is_empty());
            let found = found.map(|found| start + found.start()..start + found.end());
            marks.places = found.take(MOST_PLACES).collect();
        }
        marks.asked = kept.and_then(|kept| kept.me.asked());
        marks
    }
}

/// Takes the place of the editor for composed letters while they are commands. On a French
/// keyboard, ^ is one of them, and it would end up in the text.
impl EntityInputHandler for VimKeys {
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unfinished.clear();
        cx.emit(Composed(text.to_owned()));
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unfinished = text.to_owned();
        cx.notify();
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let long = self.unfinished.encode_utf16().count();
        (long > 0).then_some(0..long)
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.unfinished.clear();
        cx.notify();
    }

    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.unfinished.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        cursor: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(cursor)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// From the start of the first selection to the end of the last. A block has one in each
/// line.
fn extent(selections: &[(Range<usize>, bool)]) -> Range<usize> {
    let start = selections.iter().map(|(range, _)| range.start).min();
    let end = selections.iter().map(|(range, _)| range.end).max();
    start.unwrap_or(0)..end.unwrap_or(0)
}

fn is_writing(me: &Local) -> bool {
    matches!(me.mode, Mode::Insert | Mode::Replace)
}

/// The text from one line to another. The editor knows its rows from the last picture, so
/// after a change they can lie behind the end of a shorter text.
fn part_of_lines(text: &Rope, first: usize, last: usize) -> Range<usize> {
    let end_of = |line: usize| text.line_start_offset(line) + text.line_len(line);
    let lines = text.lines_len().max(1);
    let last = last.min(lines - 1);
    text.line_start_offset(first.min(last))..end_of(last)
}

/// The letter at a place, or nothing at the end of a line.
fn letter_at(text: &Rope, at: usize) -> Range<usize> {
    let row = text.offset_to_position(at).line as usize;
    let end = text.line_start_offset(row) + text.line_len(row);
    let letter = text.slice(at..end.max(at)).chars().next();
    at..at + letter.map_or(0, char::len_utf8)
}

impl Kept {
    fn apply(
        &mut self,
        outcome: &Outcome,
        tab: usize,
        state: &mut EditorState,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        let is_open = is_writing(&self.me) || self.me.asked().is_some();
        if !self.is_grouped && (is_open || !outcome.edits.is_empty()) {
            // Undo brings this selection back, so it must not be one that asks for more.
            let first = outcome.edits.iter().map(|edit| edit.range.start).min();
            let first = first.unwrap_or(self.me.cursor());
            if !state.selected_range().is_empty() || state.selections().len() > 1 {
                state.set_selected_range(first..first, cx);
            }
            state.begin_undo_group();
            self.is_grouped = true;
        }
        let is_editable = state.is_editable();
        for edit in outcome.edits.iter().filter(|_| is_editable) {
            state.set_selected_range(edit.range.clone(), cx);
            state.replace(edit.text.clone(), window, cx);
        }
        let (ranges, is_reversed) = self.me.selections(&state.text().to_string(), tab);
        let mut selections: Vec<_> = ranges
            .into_iter()
            .map(|range| (range.clone(), is_reversed && !range.is_empty()))
            .collect();
        // The first one is the one with the cursor.
        let cursor = self.me.cursor();
        let active = selections
            .iter()
            .position(|(range, _)| range.start <= cursor && cursor <= range.end);
        selections.swap(0, active.unwrap_or(0));
        if state.selections() != selections {
            state.set_selections(selections, cx);
        }
        self.selections = state.selections();
        state.dismiss_completion_overlay(cx);
        if self.is_grouped && !is_open {
            state.end_undo_group();
            self.is_grouped = false;
        }
        if let Some(scroll) = outcome.scroll {
            scroll_to(scroll, cursor, state, cx);
        }
        cx.notify();
    }
}

fn scroll_to(
    scroll: Scroll,
    cursor: usize,
    state: &mut EditorState,
    cx: &mut Context<EditorState>,
) {
    let Some(high) = state.line_height() else {
        return;
    };
    let high = f64::from(f32::from(high));
    let room = f64::from(f32::from(state.input_bounds().size.height));
    let row = state.display_map().offset_to_display_row(cursor, false) as f64;
    let top = match scroll {
        Scroll::Top => row * high,
        Scroll::Middle => (row + 0.5) * high - room / 2.,
        Scroll::Bottom => (row + 1.) * high - room,
        Scroll::By(rows) => -state.scroll_y_f64() + rows as f64 * high,
    };
    let most = (state.content_height_f64() - room).max(0.);
    state.set_scroll_y_f64(-top.clamp(0., most), cx);
}

#[derive(Default)]
struct Marks {
    /// The letter of the cursor, and whether the next key replaces it.
    cursor: Option<(Range<usize>, bool)>,
    places: Vec<Range<usize>>,
    /// The one that `:s` asks about.
    asked: Option<Range<usize>>,
}

/// Draws the cursor of Vim over an editor, if someone uses its keys.
pub fn around(view: AnyElement, editor: &Entity<EditorState>, cx: &App) -> AnyElement {
    let Some(Shared(keys)) = cx.try_global().filter(|_| settings(cx).editor.vim) else {
        return view;
    };
    let (editor, keys) = (editor.clone(), keys.clone());
    // After the editor, because only then it is known where its letters are.
    let over = canvas(
        |_, _, _| (),
        move |frame, (), window, cx| {
            let marks = keys.read(cx).marks(&editor, cx);
            let look = look(cx).clone();
            let state = editor.read(cx);
            let is_focused = state.focus_handle(cx).is_focused(window);
            let edge = state.text_origin_offset().unwrap_or_default();
            let mut inner = frame;
            inner.origin.x += edge;
            inner.size.width -= edge;
            if !keys.read(cx).is_writing(&editor) {
                let cursor = state.selected_range();
                let place = state.range_to_bounds(&(cursor.end..cursor.end));
                let input = ElementInputHandler::new(place.unwrap_or(frame), keys.clone());
                // The last one gets the letters, and this is drawn after the editor.
                window.handle_input(&state.focus_handle(cx), input, cx);
            }
            let mut quads = Vec::new();
            let mut mark = |range: &Range<usize>, color: Hsla| {
                quads.extend(state.range_to_bounds(range).map(|place| fill(place, color)));
            };
            for place in &marks.places {
                mark(place, c(look.warn).opacity(0.28));
            }
            if let Some(place) = &marks.asked {
                mark(place, c(look.accent).opacity(0.5));
            }
            if let Some((letter, is_replacing)) = marks.cursor.filter(|_| is_focused)
                && let Some(mut place) = state.range_to_bounds(&letter)
            {
                let high = place.size.height;
                place.size.width = place.size.width.max(high * 0.4);
                if is_replacing {
                    place.origin.y += high * 0.85;
                    place.size.height = high * 0.15;
                }
                quads.push(fill(place, c(look.accent).opacity(0.55)));
            }
            window.with_content_mask(Some(ContentMask { bounds: inner }), |window| {
                for quad in quads {
                    window.paint_quad(quad);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    div()
        .relative()
        .size_full()
        .child(view)
        .child(over)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn key(words: &'static str, typed: Option<&str>, takes_ctrl: bool) -> Option<Key> {
        let mut keystroke = Keystroke::parse(words).unwrap();
        keystroke.key_char = typed.map(str::to_owned);
        read_key(&keystroke, takes_ctrl)
    }

    #[test]
    fn rows_of_a_longer_text_do_no_harm() {
        let text = Rope::from("one\ntwo\n");
        assert_eq!(part_of_lines(&text, 0, 1), 0..7);
        assert_eq!(part_of_lines(&text, 1, 40), 4..8);
        assert_eq!(part_of_lines(&text, 30, 40), 8..8);
        // As it was when the robot found it: the last row was known, the first wasn't.
        assert_eq!(part_of_lines(&text, 30, 0), 0..3);
        assert_eq!(part_of_lines(&Rope::from(""), 5, 5), 0..0);
    }

    #[test]
    fn leaves_the_keys_of_the_app() {
        assert_eq!(key("d", Some("d"), true), Some(Key::Char('d')));
        assert_eq!(key("shift-d", Some("D"), true), Some(Key::Char('D')));
        assert_eq!(key("ctrl-d", None, true), Some(Key::Ctrl('d')));
        assert_eq!(key("ctrl-d", None, false), None);
        assert_eq!(
            key("ctrl-p", None, true).is_some(),
            cfg!(target_os = "macos")
        );
        assert_eq!(key("ctrl-shift-f", None, true), None);
        assert_eq!(key("cmd-s", None, true), None);
        assert_eq!(key("shift-enter", None, true), None);
        assert_eq!(key("shift-left", None, true), None);
        assert_eq!(key("f8", None, true), None);
        assert_eq!(key("ctrl-enter", None, true), None);
        assert_eq!(key("space", Some(" "), true), Some(Key::Char(' ')));
        // A bracket on a French or German keyboard.
        assert_eq!(key("ctrl-alt-5", Some("["), true), Some(Key::Char('[')));
        assert_eq!(key("ctrl-[", None, true), Some(Key::Escape));
    }

    #[test]
    fn finds_the_letter_of_the_cursor() {
        let text = Rope::from("é\n\nab");
        assert_eq!(letter_at(&text, 0), 0..2);
        assert_eq!(letter_at(&text, 2), 2..2);
        assert_eq!(letter_at(&text, 3), 3..3);
        assert_eq!(letter_at(&text, 5), 5..6);
        assert_eq!(letter_at(&text, 6), 6..6);
    }
}
