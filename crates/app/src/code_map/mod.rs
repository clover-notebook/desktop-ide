//! A map of the code as a page: blocks for functions, cells and variables, with arrows
//! for calls and uses. `crates/map` reads the code and arranges the blocks, and
//! `workbench/code_map.rs` says which files are in it.

mod details;
mod picture;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use clover_map::drawing::{Colors, svg};
use clover_map::layout::{Card, Choices, Layout, Scope};
use clover_map::{Kind, Map};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u, zoom};
use crate::save_file::save_file;
use crate::widgets::{column, hint, icon, icon_button, row, text};

/// With less room than this, the details go below the picture.
const WIDE: f32 = 760.;
/// More blocks than this are no longer readable in one view.
const MANY: usize = 40;
/// How large the picture can be drawn, compared with its natural size.
const SCALES: Range<f32> = 0.08..2.5;
/// Fit never makes it larger than this.
const NATURAL: f32 = 1.;

pub enum CodeMapEvent {
    Open(PathBuf, Range<usize>),
    /// The same, as blocks.
    Edit(PathBuf, Range<usize>),
}

/// Finds the same symbol again after the code was read again.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    name: String,
    kind: Kind,
    file: Option<PathBuf>,
    owner: Option<String>,
}

fn key(map: &Map, symbol: usize) -> Key {
    let it = &map.symbols[symbol];
    let file = it.place.and_then(|place| map.sources.get(place.source));
    Key {
        name: it.name.clone(),
        kind: it.kind,
        file: file.map(|source| source.path.clone()),
        owner: it.owner.map(|owner| map.symbols[owner].name.clone()),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    All,
    File,
    Around,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Connections,
    Steps,
}

/// What the pointer moves.
enum Drag {
    Picture(Point<Pixels>),
    /// A block, and where in it the pointer is.
    Card(usize, f32, f32),
}

/// Where someone was when they asked for the map.
#[derive(Clone)]
pub struct Start {
    /// The file or notebook.
    pub file: PathBuf,
    /// The path of the text, which is a cell in a notebook, and the cursor in it.
    pub cursor: Option<(PathBuf, usize)>,
}

pub struct CodeMap {
    root: Option<PathBuf>,
    /// Nothing until the code was read once.
    map: Option<Arc<Map>>,
    /// Some files had no room.
    left_out: usize,
    start: Option<Start>,
    /// The start counts only for the first map after it.
    is_new: bool,
    file: Option<PathBuf>,
    view: View,
    variables: bool,
    library: bool,
    layout: Layout,
    /// Blocks that someone put somewhere else.
    moved: HashMap<Key, (f32, f32)>,
    selected: Option<usize>,
    tab: Tab,
    /// The point of the picture in the left upper corner, and how large it is drawn.
    corner: (f32, f32),
    scale: f32,
    needs_fit: bool,
    drag: Option<Drag>,
    hovered: Option<usize>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    width: f32,
    search: Entity<InputState>,
    focus: FocusHandle,
    _search: Subscription,
}

impl EventEmitter<CodeMapEvent> for CodeMap {}

impl Focusable for CodeMap {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CodeMap {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a name"));
        let events = cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => {
                if let Some(&first) = this.results(cx).0.first() {
                    this.choose(first, window, cx);
                }
            }
            _ => {}
        });
        Self {
            root: None,
            map: None,
            left_out: 0,
            start: None,
            is_new: true,
            file: None,
            view: View::File,
            variables: true,
            library: false,
            layout: Layout::default(),
            moved: HashMap::new(),
            selected: None,
            tab: Tab::Connections,
            corner: (0., 0.),
            scale: 1.,
            needs_fit: true,
            drag: None,
            hovered: None,
            bounds: Rc::default(),
            width: 1000.,
            search,
            focus: cx.focus_handle(),
            _search: events,
        }
    }

    /// Someone asked for the map at another place. The code is read afterwards.
    pub fn begin(&mut self, start: Option<Start>, cx: &mut Context<Self>) {
        if start.is_some() || self.map.is_none() {
            self.start = start;
            self.is_new = true;
        }
        cx.notify();
    }

    pub fn show(
        &mut self,
        root: Option<PathBuf>,
        map: Map,
        left_out: usize,
        cx: &mut Context<Self>,
    ) {
        let old = self.map.replace(Arc::new(map));
        let Some(map) = self.map.clone() else { return };
        if self.root != root {
            self.moved.clear();
        }
        self.root = root;
        self.left_out = left_out;
        self.hovered = None;
        self.drag = None;
        let selected = old.zip(self.selected).map(|(old, it)| key(&old, it));
        self.selected = selected
            .and_then(|wanted| (0..map.symbols.len()).find(|&symbol| key(&map, symbol) == wanted));
        if std::mem::take(&mut self.is_new) {
            self.go_to_start(&map);
        } else if self.selected.is_none() && self.view == View::Around {
            self.view = View::File;
        }
        self.arrange(cx);
    }

    fn go_to_start(&mut self, map: &Map) {
        self.needs_fit = true;
        let start = self.start.take();
        let place_of = |path: &Path| map.sources.iter().position(|it| it.path == path);
        let cursor = start.as_ref().and_then(|start| start.cursor.as_ref());
        self.selected = cursor
            .and_then(|(path, offset)| map.at(place_of(path)?, *offset))
            .or_else(|| {
                let file = start.as_ref().map(|start| &start.file);
                let is_in_file = |source: usize| {
                    Some(file_of(&map.sources[source])) == file.map(PathBuf::as_path)
                };
                map.entry(is_in_file).or_else(|| map.entry(|_| true))
            });
        self.file = start.map(|start| start.file).filter(|file| {
            let mut sources = map.sources.iter();
            sources.any(|source| file_of(source) == file)
        });
        self.view = match self.file {
            Some(_) => View::File,
            None => View::All,
        };
        let layout = Layout::new(map, &self.choices(map));
        let is_large = layout.cards.len() + layout.left_out > MANY;
        if is_large && self.selected.is_some() {
            self.view = View::Around;
        }
    }

    fn choices(&self, map: &Map) -> Choices {
        let scope = match (self.view, self.selected, &self.file) {
            (View::Around, Some(symbol), _) => Scope::Around(map.card_of(symbol)),
            (View::File, _, Some(file)) => {
                let sources = map.sources.iter().enumerate();
                let inside = sources.filter(|(_, source)| file_of(source) == file);
                Scope::Sources(inside.map(|(index, _)| index).collect::<HashSet<_>>())
            }
            _ => Scope::All,
        };
        Choices {
            scope,
            variables: self.variables,
            library: self.library,
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let Some(map) = &self.map else { return };
        self.layout = Layout::new(map, &self.choices(map));
        for card in 0..self.layout.cards.len() {
            let symbol = self.layout.cards[card].symbol;
            if let Some(place) = self.moved.get(&key(map, symbol)) {
                self.layout.put(card, *place);
            }
        }
        self.hovered = None;
        cx.notify();
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.needs_fit = true;
        self.arrange(cx);
    }

    /// Selects a symbol. One without a block in the picture gets one.
    fn choose(&mut self, symbol: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(map) = self.map.clone() else { return };
        self.selected = Some(symbol);
        let card = map.card_of(symbol);
        if self.view == View::Around || self.layout.card_of(card).is_none() {
            // What is hidden by a choice needs that choice.
            let kind = map.symbols[card].kind;
            self.library |= matches!(kind, Kind::External | Kind::Pointer | Kind::Prototype);
            self.variables |= kind == Kind::Global;
            self.set_view(View::Around, cx);
        } else if let Some(card) = self.layout.card_of(card) {
            self.bring_into_view(card, cx);
        }
        if !self.search.read(cx).value().is_empty() {
            let search = self.search.clone();
            search.update(cx, |search, cx| search.set_value("", window, cx));
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn bring_into_view(&mut self, card: usize, cx: &mut Context<Self>) {
        let (width, height) = self.view_size(cx);
        let card = &self.layout.cards[card];
        let (left, top) = self.corner;
        let is_inside = card.x >= left
            && card.right() <= left + width
            && card.y >= top
            && card.y + card.height.min(height) <= top + height;
        if !is_inside {
            let middle = (card.x + card.right()) / 2.;
            self.corner = (middle - width / 2., card.y + card.height / 2. - height / 2.);
        }
    }

    fn open(&self, symbol: usize, cx: &mut Context<Self>) {
        if let Some(place) = self.map.as_ref().and_then(|map| map.symbols[symbol].place) {
            self.open_place(place, cx);
        }
    }

    fn open_place(&self, place: clover_map::Place, cx: &mut Context<Self>) {
        let source = self
            .map
            .as_ref()
            .and_then(|map| map.sources.get(place.source));
        if let Some(source) = source {
            cx.emit(CodeMapEvent::Open(
                source.path.clone(),
                place.start..place.end,
            ));
        }
    }

    fn edit_as_blocks(&self, symbol: usize, cx: &mut Context<Self>) {
        let Some(map) = &self.map else { return };
        if let Some(place) = map.symbols[symbol].place {
            let path = map.sources[place.source].path.clone();
            cx.emit(CodeMapEvent::Edit(path, place.start..place.end));
        }
    }

    /// Pixels of the window for one unit of the picture.
    fn factor(&self, cx: &App) -> f32 {
        self.scale * zoom(cx)
    }

    fn view_size(&self, cx: &App) -> (f32, f32) {
        let size = self.bounds.get().size;
        let factor = self.factor(cx);
        (
            f32::from(size.width) / factor,
            f32::from(size.height) / factor,
        )
    }

    /// The place in the picture under the pointer.
    fn inside(&self, position: Point<Pixels>, cx: &App) -> (f32, f32) {
        let from = position - self.bounds.get().origin;
        let factor = self.factor(cx);
        (
            self.corner.0 + f32::from(from.x) / factor,
            self.corner.1 + f32::from(from.y) / factor,
        )
    }

    fn card_at(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let (x, y) = self.inside(position, cx);
        // The last one is on top.
        self.layout.cards.iter().rposition(|card| card.has(x, y))
    }

    fn zoom_at(&mut self, position: Point<Pixels>, change: f32, cx: &mut Context<Self>) {
        let (x, y) = self.inside(position, cx);
        self.scale = (self.scale * change).clamp(SCALES.start, SCALES.end);
        let now = self.inside(position, cx);
        self.corner.0 += x - now.0;
        self.corner.1 += y - now.1;
        cx.notify();
    }

    fn zoom_by(&mut self, change: f32, cx: &mut Context<Self>) {
        self.zoom_at(self.bounds.get().center(), change, cx);
    }

    fn fit(&mut self, cx: &App) {
        let size = self.bounds.get().size;
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        if width < 1. || height < 1. {
            return;
        }
        self.needs_fit = false;
        let (left, top, right, bottom) = self.layout.bounds();
        let margin = 28.;
        let scale = (width / zoom(cx) / (right - left + 2. * margin))
            .min(height / zoom(cx) / (bottom - top + 2. * margin));
        self.scale = scale.clamp(SCALES.start, NATURAL);
        let (width, height) = self.view_size(cx);
        self.corner = ((left + right - width) / 2., (top + bottom - height) / 2.);
    }

    fn move_back(&mut self, cx: &mut Context<Self>) {
        self.moved.clear();
        self.needs_fit = true;
        self.arrange(cx);
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(index) = self.card_at(event.position, cx) else {
            self.drag = Some(Drag::Picture(event.position));
            return;
        };
        let (x, y) = self.inside(event.position, cx);
        let card = self.layout.cards[index].clone();
        let symbol = row_at(&card, y).unwrap_or(card.symbol);
        if event.click_count == 2 {
            self.open(symbol, cx);
            return;
        }
        self.selected = Some(symbol);
        self.drag = Some(Drag::Card(index, x - card.x, y - card.y));
        cx.notify();
    }

    fn follow_pointer(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
        }
        let position = event.position;
        match self.drag {
            Some(Drag::Picture(before)) => {
                let factor = self.factor(cx);
                self.corner.0 -= f32::from(position.x - before.x) / factor;
                self.corner.1 -= f32::from(position.y - before.y) / factor;
                self.drag = Some(Drag::Picture(position));
                cx.notify();
            }
            Some(Drag::Card(index, dx, dy)) => {
                let (x, y) = self.inside(position, cx);
                let place = (x - dx, y - dy);
                let Some(card) = self.layout.cards.get(index) else {
                    return;
                };
                let distance = (card.x - place.0).abs() + (card.y - place.1).abs();
                let card_key = self.map.as_ref().map(|map| key(map, card.symbol));
                let is_moving = card_key
                    .as_ref()
                    .is_some_and(|it| self.moved.contains_key(it));
                // A hand is never quite still during a click.
                if distance < 4. && !is_moving {
                    return;
                }
                self.layout.put(index, place);
                self.moved.extend(card_key.map(|key| (key, place)));
                cx.notify();
            }
            None => {
                let hovered = self.card_at(position, cx);
                if hovered != self.hovered {
                    self.hovered = hovered;
                    cx.notify();
                }
            }
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        match event.delta {
            // Two fingers on a touchpad move the picture, and a wheel makes it larger.
            ScrollDelta::Pixels(by) if !event.modifiers.secondary(cx) => {
                let factor = self.factor(cx);
                self.corner.0 -= f32::from(by.x) / factor;
                self.corner.1 -= f32::from(by.y) / factor;
                cx.notify();
            }
            ScrollDelta::Pixels(by) => {
                self.zoom_at(event.position, (f32::from(by.y) / 200.).exp(), cx);
            }
            ScrollDelta::Lines(by) => {
                self.zoom_at(event.position, 1.12_f32.powf(by.y.clamp(-4., 4.)), cx);
            }
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        // What someone types into the search isn't for the picture.
        if !self.focus.is_focused(window) {
            return;
        }
        if modifiers.control || modifiers.platform || modifiers.alt {
            return;
        }
        let step = 80. / self.scale;
        match event.keystroke.key.as_str() {
            "left" => self.corner.0 -= step,
            "right" => self.corner.0 += step,
            "up" => self.corner.1 -= step,
            "down" => self.corner.1 += step,
            "+" | "=" => self.zoom_by(1.2, cx),
            "-" => self.zoom_by(1. / 1.2, cx),
            "0" => self.fit(cx),
            "/" => {
                let search = self.search.clone();
                search.update(cx, |search, cx| search.focus(window, cx));
            }
            "enter" => {
                if let Some(symbol) = self.selected {
                    self.open(symbol, cx);
                }
            }
            "escape" => self.selected = None,
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn title(&self) -> String {
        let name = |path: &Path| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        match (self.view, self.selected, &self.file, &self.root) {
            (View::Around, Some(symbol), ..) => {
                let map = self.map.as_ref();
                map.map(|map| map.symbols[map.card_of(symbol)].name.clone())
                    .unwrap_or_default()
            }
            (View::File, _, Some(file), _) => name(file),
            (.., Some(root)) => name(root),
            _ => "Code map".to_owned(),
        }
    }

    fn save(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(map) = self.map.clone() else { return };
        let look = look(cx);
        let css = |color: clover_settings::themes::Color| color.css();
        let colors = Colors {
            background: css(look.bg),
            card: css(look.panel),
            border: css(look.line),
            text: css(look.fg),
            muted: css(look.muted),
            accent: css(look.accent),
            function: css(look.func),
            variable: css(look.number),
            value: css(look.string),
        };
        let layout = self.layout.clone();
        let title = self.title();
        let folder = self
            .root
            .clone()
            .or_else(|| Some(self.file.as_ref()?.parent()?.to_owned()));
        let name = format!("{title} map");
        save_file(
            &name,
            "code map",
            "svg",
            &folder.unwrap_or_default(),
            move |_| Ok(svg(&map, &layout, &title, &colors).into_bytes()),
            window,
            cx,
        );
    }

    fn results(&self, cx: &App) -> (Vec<usize>, usize) {
        const MOST: usize = 200;
        let words = self.search.read(cx).value().trim().to_lowercase();
        let Some(map) = self.map.as_ref().filter(|_| !words.is_empty()) else {
            return (Vec::new(), 0);
        };
        let symbols = map.symbols.iter().enumerate();
        let found = symbols.filter(|(_, it)| it.name.to_lowercase().contains(&words));
        let mut found: Vec<_> = found.map(|(symbol, _)| symbol).collect();
        found.sort_by_cached_key(|&symbol| {
            let name = map.symbols[symbol].name.to_lowercase();
            let last = name.rsplit("::").next().unwrap_or(&name).to_owned();
            let rank = match () {
                () if last == words => 0,
                () if last.starts_with(&words) => 1,
                () => 2,
            };
            (rank, map.symbols[symbol].owner.is_some(), last)
        });
        let count = found.len();
        found.truncate(MOST);
        (found, count)
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let mut views = Vec::new();
        if let Some(file) = &self.file {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            views.push((
                View::File,
                name.into_owned(),
                "This file and what it is connected with",
            ));
        }
        if let Some((map, symbol)) = self.map.as_ref().zip(self.selected) {
            let name = &map.symbols[map.card_of(symbol)].name;
            let name = clover_map::drawing::shorten(name, 28);
            views.push((
                View::Around,
                format!("Around {name}"),
                "Only the selected block and what it is directly connected with",
            ));
        }
        views.push((View::All, "All files".to_owned(), "The whole project"));
        let views = views.into_iter().map(|(view, name, about)| {
            choice(
                ("map-view", view as usize),
                &name,
                about,
                self.view == view,
                true,
                &look,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.set_view(view, cx)))
        });
        let views: Vec<_> = views.collect();
        let extras = [
            (
                "Variables",
                self.variables,
                "Parameters, variables and what each function returns",
            ),
            (
                "Library",
                self.library,
                "Functions of libraries, and calls through pointers",
            ),
        ];
        let extras = extras.map(|(name, is_on, about)| {
            choice(name, name, about, is_on, false, &look).on_click(cx.listener(
                move |this, _, _, cx| {
                    match name {
                        "Library" => this.library = !this.library,
                        _ => this.variables = !this.variables,
                    }
                    this.needs_fit = true;
                    this.arrange(cx);
                },
            ))
        });
        row()
            .flex_none()
            .flex_wrap()
            .min_h(u(40.))
            .py(u(4.))
            .px(u(12.))
            .gap(u(4.))
            .border_b_1()
            .border_color(c(look.line))
            .children(views)
            .child(div().w(u(1.)).h(u(16.)).mx(u(6.)).bg(c(look.line)))
            .children(extras)
            .child(div().flex_1())
            .child(
                row()
                    .h(u(28.))
                    .w(u(210.))
                    .rounded(u(7.))
                    .bg(c(look.field))
                    .border_1()
                    .border_color(c(look.line))
                    .child(
                        Input::new(&self.search)
                            .appearance(false)
                            .flex_1()
                            .text_size(u(13.)),
                    ),
            )
            .child(
                icon_button(
                    "map-save",
                    "download",
                    "Save the map as a picture (SVG)",
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }

    /// The buttons in the corner of the picture.
    fn render_controls(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let percent = format!("{:.0} %", self.scale * 100.);
        row()
            .absolute()
            .left(u(12.))
            .bottom(u(12.))
            .p(u(3.))
            .gap(u(1.))
            .rounded(u(9.))
            .bg(c(look.panel))
            .border_1()
            .border_color(c(look.line))
            .occlude()
            .child(
                icon_button("map-smaller", "minus", "Smaller", cx)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1. / 1.2, cx))),
            )
            .child(text(percent, 12., look.muted).w(u(44.)).text_center())
            .child(
                icon_button("map-larger", "plus", "Larger", cx)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.2, cx))),
            )
            .child(
                icon_button("map-fit", "maximize-2", "Show everything", cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.fit(cx);
                        cx.notify();
                    },
                )),
            )
            .when(!self.moved.is_empty(), |buttons| {
                buttons.child(
                    icon_button("map-reset", "rotate-ccw", "Put moved blocks back", cx)
                        .on_click(cx.listener(|this, _, _, cx| this.move_back(cx))),
                )
            })
    }

    /// What the picture doesn't show, in few words.
    fn note(&self) -> Option<String> {
        let map = self.map.as_ref()?;
        let mut notes = Vec::new();
        if self.layout.left_out > 0 {
            let count = self.layout.left_out;
            notes.push(format!(
                "{count} more blocks have no room here. Search finds them."
            ));
        }
        if self.left_out > 0 {
            let count = self.left_out;
            notes.push(format!(
                "{count} files are left out, because the project is very large."
            ));
        }
        if map.is_incomplete {
            notes.push("Some code couldn't be read, so arrows can be missing.".to_owned());
        }
        (!notes.is_empty()).then(|| notes.join(" "))
    }

    fn render_picture(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let is_empty = self.layout.cards.is_empty();
        let place = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden();
        let this = cx.entity();
        let bounds = self.bounds.clone();
        let draw = canvas(
            {
                let this = this.clone();
                move |now, _, cx| {
                    bounds.set(now);
                    this.update(cx, |this, cx| {
                        if this.needs_fit && this.map.is_some() {
                            this.fit(cx);
                            // The buttons show the size.
                            cx.notify();
                        }
                    });
                }
            },
            move |bounds, (), window, cx| {
                this.update(cx, |this, cx| this.draw(bounds, window, cx));
            },
        );
        let is_moving = matches!(self.drag, Some(Drag::Picture(_)));
        let words = match self.map {
            None => Some("Reading the code…"),
            Some(_) if is_empty => Some("There are no functions here yet."),
            _ => None,
        };
        let words = words.map(|words| {
            row()
                .absolute()
                .size_full()
                .justify_center()
                .child(text(words, 13., look.muted))
        });
        let note = self.note().map(|note| {
            row()
                .absolute()
                .right(u(12.))
                .bottom(u(12.))
                .max_w(relative(0.6))
                .px(u(10.))
                .py(u(6.))
                .gap(u(8.))
                .rounded(u(9.))
                .bg(c(look.panel))
                .border_1()
                .border_color(c(look.line))
                .child(icon("info", 13., look.muted))
                .child(crate::widgets::paragraph(note, 12., look.muted).min_w_0())
        });
        let count = self.layout.cards.len();
        place
            .child(
                div()
                    .id("code-map")
                    .role(Role::Image)
                    .aria_label(format!("A map with {count} blocks"))
                    .track_focus(&self.focus)
                    .size_full()
                    .map(|area| match (is_moving, self.hovered) {
                        (true, _) => area.cursor_grabbing(),
                        (_, Some(_)) => area.cursor_pointer(),
                        _ => area.cursor_grab(),
                    })
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
                    .on_mouse_move(cx.listener(|this, event, _, cx| {
                        this.follow_pointer(event, cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.drag = None;
                            cx.notify();
                        }),
                    )
                    .on_scroll(cx.listener(|this, event, _, cx| {
                        cx.stop_propagation();
                        this.scroll(event, cx);
                    }))
                    .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                        this.zoom_at(event.position, 1. + event.delta, cx);
                    }))
                    .child(draw.size_full()),
            )
            .children(words)
            .when(!is_empty, |place| place.child(self.render_controls(cx)))
            .children(note)
    }
}

/// The variable in a line of a block.
fn row_at(card: &Card, y: f32) -> Option<usize> {
    let line = (y - card.y - clover_map::layout::HEAD) / clover_map::layout::ROW;
    if line < 0. {
        return None;
    }
    card.rows.get(line as usize)?.symbol
}

/// The notebook of a cell, or the file itself.
fn file_of(source: &clover_map::Source) -> &Path {
    match &source.cell {
        Some(cell) => &cell.notebook,
        None => &source.path,
    }
}

fn choice(
    id: impl Into<ElementId>,
    name: &str,
    about: &'static str,
    is_on: bool,
    is_one_of: bool,
    look: &Look,
) -> Stateful<Div> {
    let hover = c(look.hover);
    let role = match is_one_of {
        true => Role::RadioButton,
        false => Role::CheckBox,
    };
    row()
        .id(id)
        .role(role)
        .aria_label(name.to_owned())
        .h(u(26.))
        .px(u(9.))
        .gap(u(6.))
        .flex_none()
        .rounded(u(6.))
        .tooltip(hint(about))
        .when(is_on && is_one_of, |it| it.bg(c(look.pick)))
        .hover(move |style| style.bg(hover))
        .when(!is_one_of, |it| {
            let sign = div()
                .size(u(14.))
                .rounded(u(4.))
                .border_1()
                .border_color(c(if is_on { look.accent } else { look.hint }))
                .when(is_on, |sign| {
                    sign.bg(c(look.accent)).child(icon("check", 12., look.bg))
                });
            it.child(sign)
        })
        .child(text(
            name.to_owned(),
            12.5,
            if is_on { look.fg } else { look.muted },
        ))
}

impl Render for CodeMap {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width) / zoom(cx);
                this.update(cx, |this, cx| {
                    if this.width != width {
                        this.width = width;
                        cx.notify();
                    }
                });
            },
            |_, (), _, _| {},
        );
        let is_wide = self.width >= WIDE;
        column()
            .relative()
            .size_full()
            .on_key_down(cx.listener(Self::on_key))
            .child(measure.absolute().size_full())
            .child(self.render_bar(cx))
            .child(
                div()
                    .flex()
                    .when(!is_wide, |place| place.flex_col())
                    .flex_1()
                    .min_h_0()
                    .child(self.render_picture(cx))
                    .children(self.render_side(is_wide, cx)),
            )
    }
}
