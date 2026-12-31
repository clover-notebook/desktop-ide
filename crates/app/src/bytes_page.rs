//! Any file byte by byte, as it is on the disk. It only shows the file.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clover_formats::bytes::{Bytes, bytes_of, place_of, values};
use clover_words::{plural, t};
use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::component::scroll::{ScrollableElement, ScrollbarHandle};
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u, zoom};
use crate::pages::{self, PageEvent, is_zip};
use crate::preferences::settings;
use crate::widgets::menu_item;
use crate::widgets::{column, hint, icon_button, quiet_button, row, text};

/// The file is read in parts of this size, when they come on the screen.
const PART: u64 = 64 * 1024;
/// More are forgotten. Reading one again takes no time.
const MOST_PARTS: usize = 64;
/// Copying more would only fill the memory.
const MOST_COPIED: u64 = 1024 * 1024;
const EDGE: f32 = 14.;
/// The values get a panel of their own when there is room for it.
const VALUES: f32 = 272.;
const LINE: f32 = 1.65;
/// The scrollbar counts in numbers that are too rough for the rows of a very large
/// file, so for it such a file is never higher than this.
const HIGHEST: f64 = 2_000_000.;

/// Where everything is in a row, counted in letters: the place in the file, the
/// bytes with a gap in the middle, and what they are as text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    digits: usize,
    columns: usize,
}

impl Grid {
    /// 16 bytes, or 8 if there is no room for so many.
    fn new(length: u64, letters: usize) -> Self {
        let digits = format!("{length:X}").len().max(8);
        let wide = Self {
            digits,
            columns: 16,
        };
        let columns = if wide.letters() <= letters { 16 } else { 8 };
        Self { digits, columns }
    }

    fn byte(self, index: usize) -> usize {
        self.digits + 2 + index * 3 + usize::from(index >= 8)
    }

    fn text(self, index: usize) -> usize {
        self.byte(self.columns - 1) + 4 + index
    }

    fn letters(self) -> usize {
        self.text(self.columns)
    }

    /// The byte at a letter, or the one closest to it.
    fn index_at(self, letter: usize) -> usize {
        let index = if letter + 1 >= self.text(0) {
            letter.saturating_sub(self.text(0))
        } else {
            let inside = letter.saturating_sub(self.digits + 2);
            (inside - usize::from(inside >= 24)) / 3
        };
        index.min(self.columns - 1)
    }

    fn rows(self, length: u64) -> u64 {
        length.div_ceil(self.columns as u64)
    }
}

/// How far down the page is. Counted here, because the lists of the toolkit
/// become inexact after some megabytes.
#[derive(Default)]
struct Place {
    /// In pixels, from the first row.
    top: Cell<f64>,
    bounds: Cell<Bounds<Pixels>>,
    height: Cell<f64>,
}

#[derive(Clone, Default)]
struct Scroll(Rc<Place>);

impl Scroll {
    fn seen(&self) -> f64 {
        f64::from(f32::from(self.0.bounds.get().size.height))
    }

    fn hidden(&self) -> f64 {
        (self.0.height.get() - self.seen()).max(0.)
    }

    fn go(&self, top: f64) {
        self.0.top.set(top.clamp(0., self.hidden()));
    }

    /// Goes as far as it must to show a row, or puts it in the middle if it was out
    /// of sight and a search or a place led there.
    fn show(&self, row: u64, line: f64, to_middle: bool) {
        let (top, start) = (self.0.top.get(), row as f64 * line);
        let is_seen = start >= top && start + line <= top + self.seen();
        if is_seen {
            return;
        }
        if to_middle {
            self.go(start - (self.seen() - line) / 2.);
        } else if start < top {
            self.go(start);
        } else {
            self.go(start + line - self.seen());
        }
    }

    fn hidden_in_bar(&self) -> f64 {
        self.hidden().min(HIGHEST)
    }
}

impl ScrollbarHandle for Scroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.bounds.get()
    }

    fn content_size(&self) -> Size<Pixels> {
        let seen = self.0.bounds.get().size;
        size(seen.width, seen.height + px(self.hidden_in_bar() as f32))
    }

    fn offset(&self) -> Point<Pixels> {
        let part = match self.hidden() {
            0. => 0.,
            hidden => self.0.top.get() / hidden,
        };
        point(px(0.), px(-(part * self.hidden_in_bar()) as f32))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let all = self.hidden_in_bar();
        if all > 0. {
            self.go(f64::from(-f32::from(offset.y)) / all * self.hidden());
        }
    }
}

/// What someone sees after the bytes are gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    Nothing,
    Text,
    Notebook,
    Picture,
    Pdf,
}

pub struct BytesPage {
    path: PathBuf,
    file: Result<Bytes, String>,
    pub behind: Behind,
    parts: HashMap<u64, Vec<u8>>,
    asked: HashSet<u64>,
    /// A part that was read before the file changed is not put in.
    reading: u64,
    grid: Grid,
    cell: Size<Pixels>,
    scroll: Scroll,
    /// Whether the values are beside the bytes, not below them.
    is_beside: bool,
    /// The selection goes from the anchor, where it began, to the cursor.
    anchor: u64,
    cursor: u64,
    is_dragging: bool,
    finder: Entity<InputState>,
    as_bytes: bool,
    goer: Entity<InputState>,
    is_little: bool,
    message: Option<String>,
    search: Option<(Arc<AtomicBool>, Task<()>)>,
    focus: FocusHandle,
    _changes: [Subscription; 2],
}

impl EventEmitter<PageEvent> for BytesPage {}

impl Focusable for BytesPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for BytesPage {
    fn drop(&mut self) {
        self.stop_search();
    }
}

fn open(path: &Path) -> Result<Bytes, String> {
    Bytes::open(path).map_err(|error| error.to_string())
}

impl BytesPage {
    pub fn new(path: &Path, behind: Behind, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let finder = cx.new(|cx| InputState::new(window, cx).placeholder(t("Find text")));
        let goer = cx.new(|cx| InputState::new(window, cx).placeholder(t("Go to 1F40")));
        let changes = [
            cx.subscribe(&finder, |this, _, event, cx| match event {
                InputEvent::Change => {
                    this.stop_search();
                    this.message = None;
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } => this.find(*shift, cx),
                _ => {}
            }),
            cx.subscribe_in(&goer, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.go(window, cx);
                }
            }),
        ];
        Self {
            path: path.to_owned(),
            file: open(path),
            behind,
            parts: HashMap::new(),
            asked: HashSet::new(),
            reading: 0,
            grid: Grid {
                digits: 8,
                columns: 16,
            },
            cell: size(px(8.), px(20.)),
            scroll: Scroll::default(),
            is_beside: true,
            anchor: 0,
            cursor: 0,
            is_dragging: false,
            finder,
            as_bytes: false,
            goer,
            is_little: true,
            message: None,
            search: None,
            focus: cx.focus_handle(),
            _changes: changes,
        }
    }

    pub fn finder(&self) -> Entity<InputState> {
        self.finder.clone()
    }

    pub fn goer(&self) -> Entity<InputState> {
        self.goer.clone()
    }

    pub fn moved(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.path = path.to_owned();
        self.refresh(cx);
    }

    /// Reads the file again if another program, or a save, changed it.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let file = open(&self.path);
        if file == self.file {
            return;
        }
        self.stop_search();
        self.file = file;
        self.parts.clear();
        self.asked.clear();
        self.reading += 1;
        let last = self.len().saturating_sub(1);
        self.anchor = self.anchor.min(last);
        self.cursor = self.cursor.min(last);
        cx.notify();
    }

    fn len(&self) -> u64 {
        self.file.as_ref().map_or(0, Bytes::len)
    }

    fn selected(&self) -> RangeInclusive<u64> {
        self.anchor.min(self.cursor)..=self.anchor.max(self.cursor)
    }

    fn selected_count(&self) -> u64 {
        match self.len() {
            0 => 0,
            _ => self.anchor.abs_diff(self.cursor) + 1,
        }
    }

    /// Bytes that are here already.
    fn byte(&self, at: u64) -> Option<u8> {
        let part = self.parts.get(&(at / PART))?;
        part.get((at % PART) as usize).copied()
    }

    /// Reads the parts from one place to another that aren't here yet.
    fn need(&mut self, from: u64, to: u64, cx: &mut Context<Self>) {
        let Ok(file) = &self.file else { return };
        let wanted = from / PART..=to / PART;
        if self.parts.len() > MOST_PARTS {
            self.parts.retain(|part, _| wanted.contains(part));
        }
        for part in wanted {
            if self.parts.contains_key(&part) || !self.asked.insert(part) {
                continue;
            }
            let (file, reading) = (file.clone(), self.reading);
            let work = cx.background_spawn(async move { file.read(part * PART, PART as usize) });
            cx.spawn(async move |this, cx| {
                let read = work.await;
                let _ = this.update(cx, |this, cx| {
                    if this.reading == reading {
                        this.take(part, read, cx);
                    }
                });
            })
            .detach();
        }
    }

    fn take(&mut self, part: u64, read: io::Result<Vec<u8>>, cx: &mut Context<Self>) {
        self.asked.remove(&part);
        match read {
            Ok(bytes) => {
                self.parts.insert(part, bytes);
            }
            Err(error) => self.file = Err(error.to_string()),
        }
        cx.notify();
    }

    fn line(&self) -> f64 {
        f64::from(f32::from(self.cell.height))
    }

    fn select(&mut self, to: u64, extends: bool, cx: &mut Context<Self>) {
        self.cursor = to.min(self.len().saturating_sub(1));
        if !extends {
            self.anchor = self.cursor;
        }
        self.message = None;
        let row = self.cursor / self.grid.columns as u64;
        self.scroll.show(row, self.line(), false);
        cx.notify();
    }

    /// Selects what a search or a place led to.
    fn lead_to(&mut self, at: u64, count: u64, cx: &mut Context<Self>) {
        self.anchor = at;
        self.cursor = at + count.max(1) - 1;
        self.message = None;
        let row = at / self.grid.columns as u64;
        self.scroll.show(row, self.line(), true);
        cx.notify();
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.goer.read(cx).value();
        match place_of(&words) {
            _ if words.trim().is_empty() => return,
            None => self.message = Some(t("Write a place like 1F40").into()),
            Some(place) if place >= self.len() => {
                let last = self.len().saturating_sub(1);
                self.message = Some(t!("The file ends at {last}", last = format!("{:X}", last)));
            }
            Some(place) => {
                self.lead_to(place, 1, cx);
                window.focus(&self.focus, cx);
            }
        }
        cx.notify();
    }

    fn stop_search(&mut self) {
        if let Some((stop, _)) = self.search.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn find(&mut self, is_back: bool, cx: &mut Context<Self>) {
        self.stop_search();
        let words = self.finder.read(cx).value();
        let Ok(file) = self.file.clone() else { return };
        if words.is_empty() {
            return;
        }
        let wanted = if self.as_bytes {
            bytes_of(&words)
        } else {
            Some(words.as_bytes().to_vec())
        };
        let Some(wanted) = wanted else {
            self.message = Some(t("Write bytes like 7F 45").into());
            return cx.notify();
        };
        let start = *self.selected().start();
        let is_there = self.selected_count() == wanted.len() as u64;
        // The next one, and at first one that begins at the cursor.
        let from = if is_back || !is_there {
            start
        } else {
            start + 1
        };
        let count = wanted.len() as u64;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let work = cx.background_spawn(async move { file.find(&wanted, from, is_back, &stopped) });
        let task = cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.search = None;
                match found {
                    Ok(Some(at)) => this.lead_to(at, count, cx),
                    Ok(None) => this.message = Some(t("Nothing found").into()),
                    Err(error) => this.message = Some(error.to_string()),
                }
                cx.notify();
            });
        });
        self.search = Some((stop, task));
        self.message = None;
        cx.notify();
    }

    fn copy(&mut self, form: Form, cx: &mut Context<Self>) {
        let (Ok(file), count) = (&self.file, self.selected_count()) else {
            return;
        };
        if count == 0 {
            return;
        }
        if count > MOST_COPIED {
            self.message = Some(t("Select at most 1 MB to copy").into());
            return cx.notify();
        }
        match file.read(*self.selected().start(), count as usize) {
            Ok(bytes) => {
                cx.write_to_clipboard(ClipboardItem::new_string(form.write(&bytes)));
                self.message = Some(plural(
                    count as usize,
                    "{count} byte copied",
                    "{count} bytes copied",
                    &[("count", &grouped(count))],
                ));
            }
            Err(error) => self.message = Some(error.to_string()),
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if !self.focus.is_focused(window) {
            if keys.key == "escape" {
                window.focus(&self.focus, cx);
                cx.stop_propagation();
            }
            return;
        }
        let held = keys.modifiers;
        let is_main = held.secondary(cx);
        if held.alt || self.len() == 0 {
            return;
        }
        let columns = self.grid.columns as u64;
        let page = (self.scroll.seen() / self.line()) as u64;
        let page = page.saturating_sub(1).max(1) * columns;
        let (at, last) = (self.cursor, self.len() - 1);
        let to = match keys.key.as_str() {
            "home" if is_main => 0,
            "end" if is_main => last,
            "a" if is_main && !held.shift => {
                (self.anchor, self.cursor) = (last, 0);
                self.message = None;
                cx.notify();
                return cx.stop_propagation();
            }
            "c" if is_main && !held.shift => {
                self.copy(Form::Hex, cx);
                return cx.stop_propagation();
            }
            _ if held.control || held.platform => return,
            "left" => at.saturating_sub(1),
            "right" => at + 1,
            "up" if at < columns => at,
            "up" => at - columns,
            // The last row can be shorter.
            "down" if at / columns == last / columns => at,
            "down" => at + columns,
            "pageup" if at < page => at % columns,
            "pageup" => at - page,
            "pagedown" => at + page,
            "home" => at - at % columns,
            "end" => at - at % columns + columns - 1,
            _ => return,
        };
        self.select(to, held.shift, cx);
        cx.stop_propagation();
    }

    /// The byte under the mouse, or the closest one.
    fn at(&self, mouse: Point<Pixels>, cx: &App) -> u64 {
        let bounds = self.scroll.0.bounds.get();
        let inside = mouse - bounds.origin;
        let down = f64::from(f32::from(inside.y)) + self.scroll.0.top.get();
        let row = (down.max(0.) / self.line()) as u64;
        let across = (inside.x - px(EDGE * zoom(cx))) / self.cell.width;
        let index = self.grid.index_at(across.max(0.) as usize) as u64;
        let last = self.len().saturating_sub(1);
        (row * self.grid.columns as u64 + index).min(last)
    }

    fn on_press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let at = self.at(event.position, cx);
        // A right click on the selection is about all of it.
        if event.button == MouseButton::Right && self.selected().contains(&at) {
            return;
        }
        self.is_dragging = event.button == MouseButton::Left;
        self.select(at, event.modifiers.shift, cx);
    }

    fn on_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.is_dragging &= event.pressed_button == Some(MouseButton::Left);
        if self.is_dragging {
            let at = self.at(event.position, cx);
            if at != self.cursor {
                self.select(at, true, cx);
            }
        }
    }

    fn on_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let step = event.delta.pixel_delta(self.cell.height).y;
        let top = self.scroll.0.top.get() - f64::from(f32::from(step));
        self.scroll.go(top);
        cx.notify();
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let look = look(cx).clone();
        let font_size = px(f32::from(settings(cx).editor.font_size) * zoom(cx));
        let system = window.text_system();
        let font = system.resolve_font(&look.code_font);
        let width = system.ch_advance(font, font_size);
        let width = width.unwrap_or(font_size * 0.6);
        let edge = px(EDGE * zoom(cx));
        self.cell = size(width, (font_size * LINE).round());
        let letters = ((bounds.size.width - edge * 2.) / width).max(0.) as usize;
        let grid = Grid::new(self.len(), letters);
        let values = px(VALUES * zoom(cx));
        let whole = bounds.size.width + if self.is_beside { values } else { px(0.) };
        let wide = Grid {
            columns: 16,
            ..grid
        };
        let is_beside = whole >= width * wide.letters() as f32 + edge * 2. + values;
        if is_beside != self.is_beside {
            self.is_beside = is_beside;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let is_other = grid.columns != self.grid.columns;
        let place = &self.scroll.0;
        place.bounds.set(bounds);
        let height = grid.rows(self.len()) as f64 * self.line();
        place.height.set(height + f64::from(f32::from(edge)));
        if is_other {
            // The same bytes are in other rows now.
            let old = place.top.get() / self.line();
            let kept = old * self.grid.columns as f64 / grid.columns as f64;
            self.scroll.go(kept * self.line());
        }
        self.grid = grid;
        self.scroll.go(self.scroll.0.top.get());
        if self.len() == 0 {
            return;
        }
        let columns = grid.columns as u64;
        let top = self.scroll.0.top.get();
        let first = (top / self.line()) as u64;
        let after = ((top + self.scroll.seen()) / self.line()).ceil() as u64;
        let after = after.min(grid.rows(self.len()));
        let end = (after * columns).min(self.len());
        self.need(first * columns, end - 1, cx);
        let is_focused = self.focus.is_focused(window);
        for row in first..after {
            let y = (row as f64 * self.line() - top) as f32;
            let corner = bounds.origin + point(edge, px(y));
            self.paint_row(
                row * columns,
                corner,
                font_size,
                is_focused,
                &look,
                window,
                cx,
            );
        }
    }

    #[allow(clippy::too_many_arguments)] // They all come from one place.
    fn paint_row(
        &self,
        start: u64,
        corner: Point<Pixels>,
        font_size: Pixels,
        is_focused: bool,
        look: &Look,
        window: &mut Window,
        cx: &mut App,
    ) {
        let grid = self.grid;
        let end = (start + grid.columns as u64).min(self.len());
        let selected = self.selected();
        let (from, to) = (start.max(*selected.start()), end.min(*selected.end() + 1));
        let mut block = |letter: usize, count: usize, color: Hsla| {
            let origin = corner + point(self.cell.width * letter as f32, px(0.));
            let extent = size(self.cell.width * count as f32, self.cell.height);
            window.paint_quad(fill(Bounds::new(origin, extent), color));
        };
        if from < to {
            let color = c(look.pick);
            let (from, to) = ((from - start) as usize, (to - start) as usize);
            block(
                grid.byte(from),
                grid.byte(to - 1) + 2 - grid.byte(from),
                color,
            );
            block(grid.text(from), to - from, color);
        }
        if (start..end).contains(&self.cursor) {
            let index = (self.cursor - start) as usize;
            let color = c(look.accent).opacity(if is_focused { 0.45 } else { 0.25 });
            block(grid.byte(index), 2, color);
            block(grid.text(index), 1, color);
        }
        let row = write_row(grid, start, |at| self.byte(at), end);
        let runs: Vec<_> = row
            .colors
            .iter()
            .map(|(count, kind)| TextRun {
                len: *count,
                font: look.code_font.clone(),
                color: c(match kind {
                    Kind::Place | Kind::Zero => look.hint,
                    Kind::Letter => look.code,
                    Kind::Other => look.func,
                }),
                background_color: None,
                underline: None,
                strikethrough: None,
            })
            .collect();
        let shaped = window.text_system().shape_line(
            row.text.into(),
            font_size,
            &runs,
            Some(self.cell.width),
        );
        let _ = shaped.paint(corner, self.cell.height, TextAlign::Left, None, window, cx);
    }

    fn menu(this: &WeakEntity<Self>, menu: PopupMenu, cx: &App) -> PopupMenu {
        let Some(page) = this.upgrade() else {
            return menu;
        };
        let place = format!("{:X}", page.read(cx).selected().start());
        let copy = |label: &'static str, form: Form| {
            let this = this.clone();
            menu_item(label).on_click(move |_, _, cx| {
                let _ = this.update(cx, |this, cx| this.copy(form, cx));
            })
        };
        menu.item(copy(t("Copy the bytes"), Form::Hex))
            .item(copy(t("Copy as text"), Form::Text))
            .item(copy(t("Copy as an array in C"), Form::Array))
            .separator()
            .item(menu_item(t("Copy the place")).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(place.clone()));
            }))
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let (behind, name) = match self.behind {
            Behind::Nothing => (None, ""),
            Behind::Text => (Some(t("Show the text")), "pencil"),
            Behind::Notebook => (Some(t("Show the notebook")), "notebook-text"),
            Behind::Picture => (Some(t("Show the picture")), "image"),
            Behind::Pdf => (Some(t("Show the pages")), "file-text"),
        };
        let words = match (&self.message, &self.search) {
            (Some(message), _) => message.clone(),
            (None, Some(_)) => t("Searching…").into(),
            (None, None) => String::new(),
        };
        let mut forms = row().flex_none().gap(u(2.));
        for (label, as_bytes) in [(t("Text"), false), (t("Bytes"), true)] {
            let is_on = self.as_bytes == as_bytes;
            forms = forms.child(
                choice(label, is_on, &look)
                    .tooltip(hint(t("What to find")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.as_bytes = as_bytes;
                        this.message = None;
                        let words = if as_bytes {
                            t("Find 7F 45")
                        } else {
                            t("Find text")
                        };
                        this.finder.update(cx, |finder, cx| {
                            finder.set_placeholder(words, window, cx);
                            finder.focus(window, cx);
                        });
                        cx.notify();
                    })),
            );
        }
        pages::bar(cx)
            .children(behind.map(|words| {
                let button = if self.is_beside {
                    quiet_button("leave-bytes", name, words, cx)
                } else {
                    icon_button("leave-bytes", name, words, cx)
                };
                button
                    .flex_none()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PageEvent::Leave)))
            }))
            .children(is_zip(&self.path).then(|| {
                quiet_button("unpack", "archive", t("Unpack…"), cx)
                    .flex_none()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PageEvent::Unpack)))
            }))
            .child(
                div()
                    .w(u(110.))
                    .flex_none()
                    .child(Input::new(&self.goer).small()),
            )
            .child(
                text(words, 12., look.muted)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right(),
            )
            .child(forms)
            .child(pages::finder(&self.finder))
            .child(
                icon_button("find-before", "arrow-up", t("The one before"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.find(true, cx))),
            )
            .child(
                icon_button("find-next", "arrow-down", t("The next one"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.find(false, cx))),
            )
    }

    /// The numbers of the columns.
    fn render_head(&self, cx: &App) -> impl IntoElement + use<> {
        let look = look(cx);
        let grid = self.grid;
        let mut words = " ".repeat(grid.digits + 2);
        for index in 0..grid.columns {
            words.push_str(&" ".repeat(grid.byte(index) - words.len()));
            words.push_str(&format!("{index:02X}"));
        }
        let size = f32::from(settings(cx).editor.font_size);
        row()
            .h(u(26.))
            .flex_none()
            .pl(u(EDGE))
            .overflow_hidden()
            .border_b_1()
            .border_color(c(look.line))
            .child(
                text(words, size, look.hint)
                    .font(look.code_font.clone())
                    .whitespace_nowrap(),
            )
    }

    /// What a program would read from the selection on.
    fn render_values(&self, is_beside: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let start = *self.selected().start();
        let bytes: Vec<u8> = (start..start + 8).map_while(|at| self.byte(at)).collect();
        let mut orders = row().flex_none().gap(u(2.));
        for (label, is_little, words) in [
            (
                t("Little"),
                true,
                t("The smallest byte first, as on nearly every computer"),
            ),
            (
                t("Big"),
                false,
                t("The largest byte first, as in many file formats"),
            ),
        ] {
            orders = orders.child(
                choice(label, self.is_little == is_little, &look)
                    .tooltip(hint(words))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.is_little = is_little;
                        cx.notify();
                    })),
            );
        }
        let list = values(&bytes, self.is_little);
        let list = list.into_iter().map(|(name, value)| {
            let copied = value.clone();
            let color = if value.is_some() {
                look.code
            } else {
                look.hint
            };
            let hover = c(look.hover);
            row()
                .id(name)
                .h(u(22.))
                .px(u(8.))
                .gap(u(10.))
                .rounded(u(5.))
                .overflow_hidden()
                .hover(move |style| style.bg(hover))
                .child(text(name, 12., look.muted).flex_none())
                .child(
                    text(value.unwrap_or("–".into()), 12.5, color)
                        .font(look.code_font.clone())
                        .when(is_beside, |value| value.flex_1().text_right())
                        .min_w_0()
                        .truncate(),
                )
                .when_some(copied, |row, value| {
                    row.tooltip(hint(t("Copy"))).on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                    })
                })
        });
        let edge = c(look.edge);
        if is_beside {
            column()
                .w(u(VALUES))
                .flex_none()
                .h_full()
                .p(u(8.))
                .gap(u(1.))
                .overflow_hidden()
                .border_l_1()
                .border_color(edge)
                .child(
                    row()
                        .px(u(8.))
                        .pb(u(6.))
                        .child(text(t("As a number"), 12.5, look.soft).flex_1())
                        .child(orders),
                )
                .children(list)
        } else {
            row()
                .flex_none()
                .flex_wrap()
                .p(u(6.))
                .border_t_1()
                .border_color(edge)
                .child(orders)
                .children(list)
        }
    }

    fn render_foot(&self, cx: &App) -> impl IntoElement + use<> {
        let look = look(cx);
        let start = *self.selected().start();
        let count = self.selected_count();
        let mut words = plural(
            self.len() as usize,
            "{count} byte",
            "{count} bytes",
            &[("count", &grouped(self.len()))],
        );
        if count > 0 {
            words = format!("{words} · at {start:X} ({})", grouped(start));
        }
        if count > 1 {
            words = t!("{words} · {count} selected", words, count = grouped(count));
        }
        row()
            .h(u(28.))
            .flex_none()
            .px(u(14.))
            .border_t_1()
            .border_color(c(look.edge))
            .child(text(words, 12., look.muted).truncate())
    }
}

fn choice(label: &'static str, is_on: bool, look: &Look) -> Stateful<Div> {
    let hover = c(look.hover);
    let color = if is_on { look.fg } else { look.muted };
    row()
        .id(label)
        .h(u(24.))
        .px(u(8.))
        .rounded(u(6.))
        .when(is_on, |button| button.bg(c(look.hover)))
        .hover(move |style| style.bg(hover))
        .role(Role::Button)
        .aria_label(label)
        .child(text(label, 12., color))
}

/// `1234567` as `1,234,567`.
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// How copied bytes are written.
#[derive(Clone, Copy)]
enum Form {
    Hex,
    Text,
    Array,
}

impl Form {
    fn write(self, bytes: &[u8]) -> String {
        let all = |start: &str, between: &str| {
            let words: Vec<_> = bytes
                .iter()
                .map(|byte| format!("{start}{byte:02X}"))
                .collect();
            words.join(between)
        };
        match self {
            Self::Hex => all("", " "),
            Self::Array => format!("{{{}}}", all("0x", ", ")),
            Self::Text => String::from_utf8_lossy(bytes).into_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Place,
    Zero,
    /// One that a keyboard has.
    Letter,
    Other,
}

struct Row {
    text: String,
    /// How many letters have which color.
    colors: Vec<(usize, Kind)>,
}

impl Row {
    fn add(&mut self, words: &str, kind: Kind) {
        self.text.push_str(words);
        match self.colors.last_mut() {
            Some((count, last)) if *last == kind => *count += words.len(),
            _ => self.colors.push((words.len(), kind)),
        }
    }

    /// Spaces until this letter.
    fn until(&mut self, letter: usize) {
        let missing = letter.saturating_sub(self.text.len());
        let kind = self.colors.last().map_or(Kind::Place, |(_, kind)| *kind);
        self.add(&" ".repeat(missing), kind);
    }
}

/// Bytes that weren't read yet stay empty.
fn write_row(grid: Grid, start: u64, byte: impl Fn(u64) -> Option<u8>, end: u64) -> Row {
    let mut row = Row {
        text: String::new(),
        colors: Vec::new(),
    };
    row.add(
        &format!("{start:0digits$X}", digits = grid.digits),
        Kind::Place,
    );
    let bytes: Vec<_> = (start..end).map(byte).collect();
    let kind = |byte: u8| match byte {
        0 => Kind::Zero,
        b' '..=b'~' => Kind::Letter,
        _ => Kind::Other,
    };
    for (index, byte) in bytes.iter().enumerate() {
        if let Some(byte) = *byte {
            row.until(grid.byte(index));
            row.add(&format!("{byte:02X}"), kind(byte));
        }
    }
    for (index, byte) in bytes.iter().enumerate() {
        if let Some(byte) = *byte {
            row.until(grid.text(index));
            let letter = match kind(byte) {
                Kind::Letter => char::from(byte),
                _ => '.',
            };
            row.add(letter.encode_utf8(&mut [0; 4]), kind(byte));
        }
    }
    row
}

impl Render for BytesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let page = column()
            .id("bytes-page")
            .size_full()
            .on_key_down(cx.listener(Self::on_key))
            .child(self.render_bar(cx));
        let problem = match &self.file {
            Ok(file) if file.is_empty() => Some(t("This file is empty.").to_owned()),
            Ok(_) => None,
            Err(error) => Some(t!("This file can’t be read: {error}", error)),
        };
        if let Some(words) = problem {
            return page.child(
                row()
                    .track_focus(&self.focus)
                    .flex_1()
                    .justify_center()
                    .child(text(words, 13., look.muted)),
            );
        }
        let this = cx.entity();
        let picture = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    this.update(cx, |this, cx| this.paint(bounds, window, cx));
                });
            },
        )
        .size_full();
        let menu = cx.weak_entity();
        let is_beside = self.is_beside;
        let bytes = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("bytes")
                    .track_focus(&self.focus)
                    .size_full()
                    .role(Role::Grid)
                    .aria_label(t("Bytes"))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_press))
                    .on_mouse_down(MouseButton::Right, cx.listener(Self::on_press))
                    .on_mouse_move(cx.listener(Self::on_move))
                    .on_scroll(cx.listener(Self::on_wheel))
                    .child(picture)
                    .context_menu(move |shown, _, cx| Self::menu(&menu, shown, cx)),
            )
            .vertical_scrollbar(&self.scroll);
        let bytes = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.render_head(cx))
            .child(bytes);
        page.child(
            div()
                .flex()
                .when(!is_beside, |parts| parts.flex_col())
                .flex_1()
                .min_h_0()
                .child(bytes.min_h_0())
                .child(self.render_values(is_beside, cx)),
        )
        .child(self.render_foot(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn finds_the_byte_under_the_mouse() {
        let grid = Grid::new(1000, 200);
        assert_eq!((grid.digits, grid.columns), (8, 16));
        for index in 0..16 {
            assert_eq!(grid.index_at(grid.byte(index)), index);
            assert_eq!(grid.index_at(grid.byte(index) + 1), index);
            assert_eq!(grid.index_at(grid.text(index)), index);
        }
        assert_eq!(grid.index_at(0), 0);
        assert_eq!(grid.index_at(500), 15);
        let narrow = Grid::new(1 << 40, 60);
        assert_eq!((narrow.digits, narrow.columns), (11, 8));
        for index in 0..8 {
            assert_eq!(narrow.index_at(narrow.byte(index)), index);
            assert_eq!(narrow.index_at(narrow.text(index)), index);
        }
    }

    #[test]
    fn writes_a_row() {
        let bytes = b"\x7fELF\0\x01 z9";
        let grid = Grid::new(9, 200);
        let row = write_row(grid, 0, |at| bytes.get(at as usize).copied(), 9);
        assert_eq!(
            row.text,
            "00000000  7F 45 4C 46 00 01 20 7A  39                       .ELF.. z9"
        );
        let all: usize = row.colors.iter().map(|(count, _)| count).sum();
        assert_eq!(all, row.text.len());
        let unread = write_row(grid, 16, |_| None, 20);
        assert_eq!(unread.text, "00000010");
    }

    #[test]
    fn scrolls_exactly_in_a_very_large_file() {
        let scroll = Scroll::default();
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(500.), px(400.)));
        scroll.0.bounds.set(bounds);
        scroll.0.height.set(20. * 1e9);
        scroll.show(700_000_001, 20., true);
        let top = scroll.0.top.get();
        assert_eq!(top, 700_000_001. * 20. - 190.);
        scroll.show(700_000_001, 20., false);
        assert_eq!(scroll.0.top.get(), top);
        scroll.set_offset(point(px(0.), px(-HIGHEST as f32)));
        assert_eq!(scroll.0.top.get(), 20. * 1e9 - 400.);
        scroll.set_offset(point(px(0.), px(0.)));
        assert_eq!(scroll.offset().y, px(0.));
    }

    #[test]
    fn writes_what_is_copied() {
        let bytes = [0x7f, b'a'];
        assert_eq!(Form::Hex.write(&bytes), "7F 61");
        assert_eq!(Form::Array.write(&bytes), "{0x7F, 0x61}");
        assert_eq!(Form::Text.write(&bytes), "\u{7f}a");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(999), "999");
    }
}
