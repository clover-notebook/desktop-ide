//! Draws one terminal and sends it keys, text and the mouse.

mod finder;

use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clover_cells::alone::{Reading, VARIABLE};
use clover_run::blocked::StartError;
use clover_run::ending::{Ending, took};
use clover_run::keys::Modifiers as Pressed;
use clover_run::links::{self, Target};
use clover_run::named::{Names, without_detours};
use clover_run::screen::{self, CursorKind, Match, Screen, Style};
use clover_run::terminal::{Command, Event, Size as Cells, Terminal};
use clover_settings::themes::{Color, Palette};
use clover_toolchain::wsl::Wsl;
use clover_words::t;
use gpui_kit::{prelude::*, *};

use self::finder::Finder;
use crate::art::SceneKind;
use crate::art::view::ArtView;
use crate::drawn_panel::{DrawnPanel, DrawnPanelEvent};
use crate::look::{Look, c, look, u, zoom};
use crate::preferences::settings;
use crate::spoken::{self, announced};
use crate::widgets::medium;
use crate::widgets::{Reachable, column, icon, icon_button, paragraph, row, text};

/// The space between the text and the edge.
const EDGE: f32 = 12.;
const LINE_HEIGHT: f32 = 1.45;

/// How much of the width belongs to what the program draws, at first and at the ends.
const DRAWN_SHARE: f32 = 0.42;
const DRAWN_ENDS: (f32, f32) = (0.2, 0.8);

/// What to say below the output.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub good: bool,
    /// Someone ended it, which is neither good nor bad.
    pub stopped: bool,
    pub title: String,
    pub detail: Option<String>,
    /// The list of problems has more about it.
    pub has_problems: bool,
}

pub enum TerminalEvent {
    Ended,
    /// Someone wants to see the problems.
    Problems,
    /// A file that the output names, with the line and the column.
    Open(PathBuf, Option<u32>, Option<u32>),
}

impl EventEmitter<TerminalEvent> for TerminalView {}

/// What a terminal is for. One of Run or of a task is used again for the same name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Shell,
    Program,
    Task,
}

pub struct TerminalView {
    pub title: SharedString,
    pub purpose: Purpose,
    pub note: Option<Note>,
    terminal: Option<Terminal>,
    focus: FocusHandle,
    started: Instant,
    /// Who wants to know how it ends.
    waiting: Option<async_channel::Sender<Ending>>,
    /// The size of one character, and where the first one is.
    cell: Size<Pixels>,
    origin: Point<Pixels>,
    cells: Cells,
    /// Part of a line that the wheel moved so far.
    wheel: f32,
    selecting: bool,
    /// Where names in the output start from.
    names: Names,
    /// Where the program runs, if that is in WSL. It has other names for files.
    linux: Option<Wsl>,
    pressed_at: Option<(usize, usize, bool)>,
    /// What is under the mouse and can be opened.
    link: Option<Under>,
    /// The place that was looked at last, because looking asks the disk.
    looked: Option<(usize, usize)>,
    finder: Option<Finder>,
    art: Entity<ArtView>,
    /// Letters that an accent or an input method is still changing.
    marked: String,
    drawn: Option<Drawn>,
    /// Stays for the next run.
    drawn_share: f32,
    heard: Heard,
}

/// The output that a screen reader said last, and where it ended.
#[derive(Default)]
struct Heard {
    words: String,
    line: usize,
    column: usize,
    /// The program writes what someone types, and a screen reader says that already.
    typed: Option<Instant>,
}

/// What a program draws beside its text.
struct Drawn {
    panel: Entity<DrawnPanel>,
    is_hidden: bool,
    reading: Reading,
    _changes: Subscription,
}

/// Something in the output that a click opens.
#[derive(Clone)]
struct Under {
    place: Match,
    target: Target,
}

/// The edge between the text and the drawings while it is moved.
struct DrawnEdge;

impl Render for DrawnEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl TerminalView {
    pub fn new(title: impl Into<SharedString>, purpose: Purpose, cx: &mut Context<Self>) -> Self {
        Self {
            title: title.into(),
            purpose,
            note: None,
            terminal: None,
            focus: cx.focus_handle(),
            started: Instant::now(),
            waiting: None,
            cell: size(px(8.), px(18.)),
            origin: Point::default(),
            cells: Cells::default(),
            wheel: 0.,
            selecting: false,
            names: Names::default(),
            linux: None,
            pressed_at: None,
            link: None,
            looked: None,
            finder: None,
            art: cx.new(|_| ArtView::new(SceneKind::Clovers)),
            marked: String::new(),
            drawn: None,
            drawn_share: DRAWN_SHARE,
            heard: Heard::default(),
        }
    }

    pub fn start(&mut self, command: &Command, cx: &mut Context<Self>) -> Result<(), StartError> {
        self.drawn = self.follow_drawings(command, cx);
        let (sender, receiver) = async_channel::unbounded();
        let history = settings(cx).terminal.history as usize;
        let terminal = Terminal::start(command, self.cells, history, move |event| {
            let _ = sender.try_send(event);
        })?;
        self.terminal = Some(terminal);
        self.names = Names::new(command.folder.clone());
        self.linux = Wsl::of_start(&command.program, &command.arguments);
        (self.link, self.looked) = (None, None);
        self.note = None;
        self.heard = Heard::default();
        self.waiting = None;
        self.started = Instant::now();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = receiver.recv().await {
                // Everything that arrived meanwhile is one new picture.
                let mut events = vec![event];
                events.extend(std::iter::from_fn(|| receiver.try_recv().ok()));
                let alive = this.update(cx, |this, cx| {
                    for event in events {
                        this.on_event(event, cx);
                    }
                    this.find_words(cx);
                    this.hear();
                    this.looked = None;
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
        Ok(())
    }

    /// Shows what it draws, if it was built and started for that.
    fn follow_drawings(&self, command: &Command, cx: &mut Context<Self>) -> Option<Drawn> {
        let mut variables = command.environment.iter();
        let (_, path) = variables.find(|(name, path)| name == VARIABLE && !path.is_empty())?;
        let (sender, receiver) = async_channel::unbounded();
        let reading = Reading::start(path.as_ref(), move |event| {
            let _ = sender.try_send(event);
        });
        let panel = cx.new(|_| DrawnPanel::new(&command.folder));
        let weak = panel.downgrade();
        cx.spawn(async move |_, cx| {
            while let Ok(event) = receiver.recv().await {
                if weak.update(cx, |panel, cx| panel.add(event, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe(&panel, |_, _, cx| cx.notify()).detach();
        let changes = cx.subscribe(&panel, |this, _, event, cx| match event {
            DrawnPanelEvent::Hide => this.hide_drawn(true, cx),
        });
        Some(Drawn {
            panel,
            is_hidden: false,
            reading: reading.ok()?,
            _changes: changes,
        })
    }

    fn hide_drawn(&mut self, is_hidden: bool, cx: &mut Context<Self>) {
        if let Some(drawn) = &mut self.drawn {
            drawn.is_hidden = is_hidden;
        }
        cx.notify();
    }

    /// Notes what the program wrote since the last time.
    fn hear(&mut self) {
        let Some(terminal) = self.terminal.as_ref().filter(|_| spoken::is_on()) else {
            return;
        };
        let screen = terminal.screen();
        let Some(cursor) = screen.cursor.filter(|_| screen.scrolled == 0) else {
            return;
        };
        let (line, heard) = (screen.history + cursor.line, &mut self.heard);
        let is_typed = heard
            .typed
            .is_some_and(|when| when.elapsed() < Duration::from_millis(500));
        let words = match line == heard.line && is_typed {
            true => String::new(),
            false => screen.text_since(heard.line, heard.column),
        };
        (heard.line, heard.column) = (line, cursor.column);
        if !words.trim().is_empty() {
            // The same words again are only said if something differs.
            let is_again = words == heard.words;
            heard.words = words + if is_again { " " } else { "" };
        }
    }

    /// Everything that the program wrote, also what is scrolled away.
    pub fn all_text(&self) -> String {
        let terminal = self.terminal.as_ref();
        terminal.map(Terminal::all_text).unwrap_or_default()
    }

    /// Says why the program ended, now that this is known better.
    pub fn explain(&mut self, words: Option<String>, cx: &mut Context<Self>) {
        // It may run again already.
        if self.is_running() {
            return;
        }
        if let Some(note) = &mut self.note {
            match words {
                Some(words) => {
                    note.good = false;
                    note.detail = Some(words);
                    note.has_problems = true;
                }
                None if note.good => {
                    note.detail = Some(t("The checks found no mistake.").to_owned());
                }
                None => {}
            }
        }
        cx.notify();
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Title(title) if self.purpose == Purpose::Shell && !title.trim().is_empty() => {
                self.title = title.into();
            }
            Event::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Event::Ended(ending) => {
                if let Some(waiting) = self.waiting.take() {
                    let _ = waiting.try_send(ending.clone());
                }
                if let Some(drawn) = &self.drawn {
                    drawn.reading.end();
                }
                let took = took(self.started.elapsed());
                self.note = Some(Note {
                    good: ending.is_success() || ending.stopped,
                    stopped: ending.stopped,
                    title: t!("{title} after {took}", title = ending.title(), took),
                    detail: ending.reason().map(str::to_owned),
                    has_problems: false,
                });
                cx.emit(TerminalEvent::Ended);
            }
            Event::Changed | Event::Title(_) | Event::Bell => {}
        }
    }

    pub fn is_running(&self) -> bool {
        self.terminal.as_ref().is_some_and(Terminal::is_running)
    }

    /// Gets how the program ends. Closes without an answer if another one takes its
    /// place before.
    pub fn wait(&mut self) -> async_channel::Receiver<Ending> {
        let (sender, receiver) = async_channel::bounded(1);
        self.waiting = Some(sender);
        receiver
    }

    pub fn stop(&self) {
        if let Some(terminal) = &self.terminal {
            terminal.stop();
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    /// Empties it for the next run.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.stop();
        self.terminal = None;
        self.link = None;
        self.drawn = None;
        self.note = None;
        cx.notify();
    }

    fn copy(&self, cx: &mut Context<Self>) -> bool {
        let selected = self.terminal.as_ref().and_then(Terminal::selected_text);
        let Some(selected) = selected else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(selected));
        true
    }

    fn paste_text(&self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let (Some(terminal), Some(text)) = (&self.terminal, text) {
            terminal.paste(&text);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // What is written in the bar that finds words isn't for the program.
        let Some(terminal) = self
            .terminal
            .as_ref()
            .filter(|_| self.focus.is_focused(window))
        else {
            return;
        };
        self.heard.typed = Some(Instant::now());
        let key = &event.keystroke;
        let held = key.modifiers;
        let mac = cfg!(target_os = "macos");
        // Ctrl C stops a program, so copying needs Shift too, except when text is
        // selected, where it can only mean copying.
        let ours = if mac {
            held.platform
        } else {
            held.control && held.shift
        };
        match key.key.as_str() {
            "c" if ours => drop(self.copy(cx)),
            "c" if held.control && !mac && terminal.selected_text().is_some() => {
                self.copy(cx);
                terminal.clear_selection();
            }
            "v" if ours || held.control && !held.alt && !mac => self.paste_text(cx),
            "insert" if held.shift => self.paste_text(cx),
            "a" if ours => terminal.select_all(),
            "f" if ours || held.control && !held.alt && !mac => self.open_finder(window, cx),
            "pageup" if held.shift => terminal.scroll(i32::from(self.cells.lines) - 1),
            "pagedown" if held.shift => terminal.scroll(1 - i32::from(self.cells.lines)),
            _ if held.platform => return,
            name => {
                let pressed = Pressed {
                    control: held.control,
                    alt: held.alt,
                    shift: held.shift,
                };
                // Letters come as text instead, because accents and other
                // languages need more than one key for them.
                let typed = key.key_char.as_deref();
                let writes = typed.is_some() && name.chars().count() == 1 || name == "space";
                let combined = held.control || held.alt && !mac;
                let with_alt_gr = held.control && held.alt && typed.is_some();
                if writes && (!combined || with_alt_gr) {
                    return;
                }
                if !terminal.press(name, typed, pressed) {
                    return;
                }
                terminal.clear_selection();
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The character under the pointer, and whether it is on its right half.
    fn place(&self, position: Point<Pixels>) -> (usize, usize, bool) {
        let across = ((position.x - self.origin.x) / self.cell.width).max(0.);
        let down = ((position.y - self.origin.y) / self.cell.height).max(0.);
        (down as usize, across as usize, across.fract() > 0.5)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus(window, cx);
        let (line, column, after) = self.place(event.position);
        if let Some(terminal) = &self.terminal {
            terminal.start_selection(line, column, after, event.click_count);
            self.selecting = true;
            self.pressed_at = Some((line, column, after));
            cx.notify();
        }
    }

    /// Opens what is under the mouse, unless the click chose some text.
    fn on_mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let has_moved = self.pressed_at != Some(self.place(event.position));
        let Some(link) = self
            .link
            .clone()
            .filter(|_| !has_moved && event.click_count == 1)
        else {
            return;
        };
        if let Some(terminal) = &self.terminal {
            terminal.clear_selection();
        }
        match link.target {
            Target::Web(address) => cx.open_url(&address),
            Target::File { path, line, column } => {
                if let Some(path) = self.place_of(&path) {
                    cx.emit(TerminalEvent::Open(path, line, column));
                }
            }
        }
        cx.notify();
    }

    /// The file that the program means with this name.
    fn place_of(&self, name: &str) -> Option<PathBuf> {
        match &self.linux {
            Some(linux) if name.starts_with('/') => {
                let path = linux.file(name);
                path.is_file().then(|| without_detours(&path))
            }
            _ => {
                let here = self.names.from_folder(name);
                here.or_else(|| self.names.from_builds(name))
            }
        }
    }

    /// Finds out what is under the mouse.
    fn look_for_link(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(terminal) = &self.terminal else {
            return;
        };
        let (line, column, _) = self.place(position);
        if self.looked.replace((line, column)) == Some((line, column)) {
            return;
        }
        let row = terminal.line_at(line, column);
        let screen = terminal.screen();
        let line = (line + screen.history).saturating_sub(screen.scrolled);
        let is_file = |name: &str| self.place_of(name).is_some();
        let link = row.offset(line, column).and_then(|at| {
            let link = links::at(&row.text, at, is_file)?;
            let place = row.place(link.range)?;
            let target = link.target;
            Some(Under { place, target })
        });
        let place = |link: &Option<Under>| link.as_ref().map(|link| link.place);
        if place(&link) != place(&self.link) {
            self.link = link;
            cx.notify();
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.selecting &= event.pressed_button == Some(MouseButton::Left);
        if let (true, Some(terminal)) = (self.selecting, &self.terminal) {
            let (line, column, after) = self.place(event.position);
            terminal.extend_selection(line, column, after);
            cx.notify();
        }
        if event.pressed_button.is_none() {
            self.look_for_link(event.position, cx);
        }
    }

    fn on_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.wheel += event.delta.pixel_delta(self.cell.height).y / self.cell.height;
        let lines = self.wheel.trunc();
        self.wheel -= lines;
        if let (true, Some(terminal)) = (lines != 0., &self.terminal) {
            terminal.scroll(lines as i32);
            (self.link, self.looked) = (None, None);
            cx.notify();
        }
    }

    fn measure(&mut self, bounds: Bounds<Pixels>, window: &Window, cx: &App) -> Pixels {
        let font_size = px(f32::from(settings(cx).terminal.font_size) * zoom(cx));
        let system = window.text_system();
        let font = system.resolve_font(&look(cx).code_font);
        let width = system
            .ch_advance(font, font_size)
            .unwrap_or(font_size * 0.6);
        self.cell = size(width, (font_size * LINE_HEIGHT).round());
        let edge = px(EDGE * zoom(cx));
        self.origin = bounds.origin + point(edge, edge / 2.);
        self.cells = Cells {
            columns: ((bounds.size.width - edge * 2.) / self.cell.width) as u16,
            lines: ((bounds.size.height - edge) / self.cell.height) as u16,
        };
        if let Some(terminal) = &self.terminal {
            terminal.resize(self.cells);
        }
        font_size
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let font_size = self.measure(bounds, window, cx);
        let Some(terminal) = &self.terminal else {
            return;
        };
        let look = look(cx).clone();
        let screen = terminal.screen();
        let running = terminal.is_running();
        self.paint_matches(&screen, &look, window);
        for (line, runs) in screen.lines.iter().enumerate() {
            for run in runs {
                self.paint_run(run, line, font_size, &look, window, cx);
            }
        }
        if let Some(link) = &self.link {
            for (corner, width) in self.on_screen(&link.place, &screen) {
                let below = corner + point(px(0.), self.cell.height - px(2.));
                let line = Bounds::new(below, size(width, px(1.)));
                window.paint_quad(fill(line, c(look.accent)));
            }
        }
        if running && screen.scrolled == 0 {
            self.paint_cursor(&screen, font_size, &look, window, cx);
        }
        self.paint_scrollbar(&screen, bounds, &look, window);
    }

    fn corner(&self, line: usize, column: usize) -> Point<Pixels> {
        self.origin
            + point(
                self.cell.width * column as f32,
                self.cell.height * line as f32,
            )
    }

    /// The corners and widths of the parts of a place that are seen now.
    fn on_screen(&self, place: &Match, screen: &Screen) -> Vec<(Point<Pixels>, Pixels)> {
        let first = screen.history.saturating_sub(screen.scrolled);
        let lines = 0..screen.lines.len();
        let parts = lines.filter_map(|line| {
            let columns = place.columns(first + line, screen.columns)?;
            let width = self.cell.width * columns.len() as f32;
            Some((self.corner(line, columns.start), width))
        });
        parts.collect()
    }

    fn paint_run(
        &self,
        run: &screen::Run,
        line: usize,
        font_size: Pixels,
        look: &Look,
        window: &mut Window,
        cx: &mut App,
    ) {
        let origin = self.corner(line, run.column);
        let (color, background) = colors(&run.style, look);
        if let Some(background) = background {
            let extent = size(self.cell.width * run.width as f32, self.cell.height);
            window.paint_quad(fill(Bounds::new(origin, extent), background));
        }
        if run.text.trim().is_empty() && !run.style.underline {
            return;
        }
        let mut font = look.code_font.clone();
        if run.style.bold {
            font.weight = FontWeight::BOLD;
        }
        if run.style.italic {
            font.style = FontStyle::Italic;
        }
        let line_of = |on: bool| on.then_some(px(1.));
        let part = TextRun {
            len: run.text.len(),
            font,
            color,
            background_color: None,
            underline: line_of(run.style.underline).map(|thickness| UnderlineStyle {
                thickness,
                color: Some(color),
                wavy: false,
            }),
            strikethrough: line_of(run.style.strikeout).map(|thickness| StrikethroughStyle {
                thickness,
                color: Some(color),
            }),
        };
        // Characters that are two columns wide come in runs of their own.
        let wide = run.width > run.text.chars().count();
        let forced = (!wide).then_some(self.cell.width);
        let text = SharedString::from(run.text.clone());
        let shaped = window
            .text_system()
            .shape_line(text, font_size, &[part], forced);
        let _ = shaped.paint(origin, self.cell.height, TextAlign::Left, None, window, cx);
    }

    fn paint_cursor(
        &self,
        screen: &Screen,
        font_size: Pixels,
        look: &Look,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(cursor) = screen.cursor else { return };
        let origin = self.corner(cursor.line, cursor.column);
        let whole = Bounds::new(origin, self.cell);
        let color = c(look.accent);
        if !self.focus.is_focused(window) {
            window.paint_quad(outline(whole, color, BorderStyle::Solid));
            return;
        }
        if !self.marked.is_empty() {
            let style = Style {
                underline: true,
                ..Style::default()
            };
            let run = screen::Run {
                column: cursor.column,
                width: self.marked.chars().count(),
                text: self.marked.clone(),
                style,
            };
            self.paint_run(&run, cursor.line, font_size, look, window, cx);
            return;
        }
        let shape = match cursor.kind {
            CursorKind::Block => whole,
            CursorKind::Bar => Bounds::new(origin, size(px(2.), self.cell.height)),
            CursorKind::Underline => Bounds::new(
                origin + point(px(0.), self.cell.height - px(2.)),
                size(self.cell.width, px(2.)),
            ),
        };
        window.paint_quad(fill(shape, color.opacity(0.75)));
    }

    fn paint_scrollbar(
        &self,
        screen: &Screen,
        bounds: Bounds<Pixels>,
        look: &Look,
        window: &mut Window,
    ) {
        if screen.history == 0 {
            return;
        }
        let shown = screen.lines.len() as f32;
        let total = shown + screen.history as f32;
        let above = (screen.history - screen.scrolled.min(screen.history)) as f32;
        let height = (bounds.size.height * (shown / total)).max(px(24.));
        let top = (bounds.size.height - height) * (above / screen.history as f32);
        let bar = Bounds::new(
            point(bounds.right() - px(8.), bounds.top() + top),
            size(px(5.), height),
        );
        window.paint_quad(fill(bar, c(look.hint).opacity(0.4)).corner_radii(px(3.)));
    }

    fn render_note(&self, note: &Note, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let (sign, color) = match (note.good, note.stopped) {
            (true, true) => ("square", look.muted),
            (true, false) => ("circle-check", look.accent),
            (false, _) => ("circle-x", look.bad),
        };
        row()
            .items_start()
            .flex_none()
            .gap(u(9.))
            .px(u(EDGE))
            .py(u(8.))
            .border_t_1()
            .border_color(c(look.edge))
            .child(div().pt(u(1.)).child(icon(sign, 15., color)))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(text(note.title.clone(), 12.5, color).font_weight(medium()))
                    .children(
                        note.detail
                            .clone()
                            .map(|detail| paragraph(detail, 12.5, look.soft)),
                    ),
            )
            .when(note.has_problems, |line| {
                line.child(
                    text(t("Show the problem"), 12.5, look.accent)
                        .id("problem")
                        .role(Role::Button)
                        .reachable(cx)
                        .flex_none()
                        .cursor_pointer()
                        .hover(|style| style.underline())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(TerminalEvent::Problems))),
                )
            })
    }
}

impl TerminalView {
    /// The edge that people drag. A double click brings the usual size back.
    fn render_drawn_edge(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = c(look(cx).accent).opacity(0.5);
        div()
            .id("edge-drawn")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-2.))
            .w(px(5.))
            .cursor_ew_resize()
            .occlude()
            .hover(move |style| style.bg(accent))
            .on_drag(DrawnEdge, |_, _, _, cx| cx.new(|_| DrawnEdge))
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    this.drawn_share = DRAWN_SHARE;
                    cx.notify();
                }
            }))
    }
}

/// The first 16 colors of terminals, from the theme.
fn themed(index: u8, look: &Palette) -> Color {
    match index % 8 {
        0 if index == 0 => look.dull,
        0 => look.hint,
        1 => look.bad,
        2 => look.string,
        3 => look.warn,
        4 => look.func,
        5 => look.keyword,
        6 => look.accent,
        _ if index == 7 => look.soft,
        _ => look.fg,
    }
}

/// The part of the width that the plants take beside output.
const PLANTS: f32 = 0.42;

/// Below this, letters are hard to read.
const READABLE: f32 = 3.;

fn colors(style: &Style, look: &Palette) -> (Hsla, Option<Hsla>) {
    let of = |color: screen::Color| match color {
        screen::Color::Default => None,
        screen::Color::Indexed(index @ 0..16) => Some(themed(index, look)),
        screen::Color::Indexed(index) => {
            let (red, green, blue) = screen::fixed_color(index);
            Some(solid(red, green, blue))
        }
        screen::Color::Rgb(red, green, blue) => Some(solid(red, green, blue)),
    };
    let mut text = of(style.text).unwrap_or(look.code);
    let mut behind = match style.background {
        // Programs that fill the terminal mean its usual background with this.
        screen::Color::Indexed(0) => None,
        color => of(color),
    };
    if style.selected {
        behind = Some(look.select);
    } else if style.inverse {
        let usual = behind.unwrap_or(look.bg);
        behind = Some(text);
        text = usual;
    }
    // The colors of a theme are made to be read on its background, not on each other.
    let is_themed = |color| matches!(color, screen::Color::Default | screen::Color::Indexed(..16));
    if let Some(behind) = behind
        && is_themed(style.text)
        && text.contrast(behind) < READABLE
    {
        let choices = [look.bg, look.fg];
        let best = choices
            .into_iter()
            .max_by(|one, other| one.contrast(behind).total_cmp(&other.contrast(behind)));
        text = best.unwrap_or(text);
    }
    let mut text = c(text);
    if style.dim {
        text = text.opacity(0.6);
    }
    (text, behind.map(c))
}

fn solid(red: u8, green: u8, blue: u8) -> Color {
    Color(u32::from_be_bytes([red, green, blue, 0xff]))
}

impl EntityInputHandler for TerminalView {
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
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        if let (Some(terminal), false) = (&self.terminal, text.is_empty()) {
            terminal.clear_selection();
            terminal.write(text.as_bytes().to_vec());
        }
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
        self.marked = text.to_owned();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cursor = self.terminal.as_ref()?.screen().cursor?;
        Some(Bounds::new(
            self.corner(cursor.line, cursor.column),
            self.cell,
        ))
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

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let focus = self.focus.clone();
        // The plants keep to the right, so short lines of output don't meet them. They leave
        // when a line or a program needs the whole width.
        let has_room = match &self.terminal {
            Some(terminal) => !terminal.screen().reaches(1. - PLANTS),
            None => true,
        };
        let art = (look(cx).art && has_room).then(|| {
            div()
                .absolute()
                .right_0()
                .top_0()
                .bottom_0()
                .w(if self.terminal.is_some() {
                    relative(PLANTS)
                } else {
                    relative(1.)
                })
                .opacity(if self.terminal.is_some() { 0.45 } else { 1. })
                .child(self.art.clone())
        });
        let drawn = self.drawn.as_ref();
        let drawn = drawn.filter(|drawn| !drawn.panel.read(cx).is_empty());
        let hidden = drawn.filter(|drawn| drawn.is_hidden).map(|_| {
            let words = t("Show what the program draws");
            icon_button("show-drawn", "chart-line", words, cx)
                .absolute()
                .top(u(6.))
                .right(u(6.))
                .on_click(cx.listener(|this, _, _, cx| this.hide_drawn(false, cx)))
        });
        let drawn = drawn.filter(|drawn| !drawn.is_hidden).map(|drawn| {
            div()
                .relative()
                .flex_none()
                .h_full()
                .w(relative(self.drawn_share))
                .child(drawn.panel.clone())
                .child(self.render_drawn_edge(cx))
        });
        // Two things in motion beside each other are too much.
        let art = art.filter(|_| drawn.is_none());
        let note = self.note.clone();
        let ended = note.as_ref().map_or_else(String::new, |note| {
            let detail = note.detail.as_deref().unwrap_or_default();
            format!("{}\n{detail}", note.title)
        });
        let picture = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let handler = ElementInputHandler::new(bounds, this.clone());
                window.handle_input(&focus, handler, cx);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    this.update(cx, |this, cx| this.paint(bounds, window, cx));
                });
            },
        );
        column()
            .id("terminal")
            // Nothing reads the keys anymore once the program has ended, so all shortcuts
            // belong to the window again.
            .key_context(if self.is_running() {
                "Terminal"
            } else {
                "Ended"
            })
            .role(Role::Terminal)
            .aria_label(self.title.clone())
            .a11y_synthetic_children({
                let screen = self.terminal.as_ref().filter(|_| spoken::is_on());
                let lines = screen.map(|it| it.screen().text_lines());
                move |builder| {
                    for (index, line) in lines.into_iter().flatten().enumerate() {
                        let mut node = accesskit::Node::new(Role::Label);
                        node.set_value(line);
                        let id = builder.synthetic_node_id(index);
                        builder.push_child(id, node);
                    }
                }
            })
            .children(announced("terminal-new", self.heard.words.clone()))
            .children(announced("terminal-end", ended))
            .track_focus(&self.focus)
            .size_full()
            .on_key_down(cx.listener(Self::on_key))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .on_drag_move(cx.listener(|this, drag: &DragMoveEvent<DrawnEdge>, _, cx| {
                        let from = drag.bounds.right() - drag.event.position.x;
                        let share = from / drag.bounds.size.width.max(px(1.));
                        this.drawn_share = share.clamp(DRAWN_ENDS.0, DRAWN_ENDS.1);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .map(|text| match self.link {
                                Some(_) => text.cursor_pointer(),
                                None => text.cursor_text(),
                            })
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
                            .on_mouse_move(cx.listener(Self::on_mouse_move))
                            .on_scroll(cx.listener(Self::on_wheel))
                            .children(art)
                            .child(picture.absolute().size_full())
                            .children(hidden)
                            .children(self.render_finder(cx)),
                    )
                    .children(drawn),
            )
            .children(note.map(|note| self.render_note(&note, cx)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn colors_of_programs_stay_readable() {
        for theme in clover_settings::themes::all() {
            let look = &theme.palette;
            // White on black is how such programs look by default.
            let style = Style {
                text: screen::Color::Indexed(7),
                background: screen::Color::Indexed(0),
                ..Style::default()
            };
            assert_eq!(colors(&style, look), (c(look.soft), None), "{}", theme.id);
            for text in 0..16 {
                for background in 1..16 {
                    let style = Style {
                        text: screen::Color::Indexed(text),
                        background: screen::Color::Indexed(background),
                        ..Style::default()
                    };
                    let behind = themed(background, look);
                    let (color, _) = colors(&style, look);
                    let best = look.bg.contrast(behind).max(look.fg.contrast(behind));
                    let choices = [themed(text, look), look.bg, look.fg];
                    let it = choices.into_iter().find(|it| c(*it) == color).unwrap();
                    assert!(
                        it.contrast(behind) >= best.min(READABLE),
                        "{} {text} on {background}",
                        theme.id
                    );
                }
            }
        }
    }
}
