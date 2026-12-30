//! A PDF file as its pages, with text to select and search, links and chapters. Only
//! the pages near the visible ones are drawn.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use clover_pdf::{Area, Entry, File, Goal, Link, Problem, Words};
use clover_words::t;
use clover_workspace::save::{self, Stamp};
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::{ScrollableElement, ScrollbarHandle};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::markdown::{Folders, Link as Leads};
use crate::pages::{self, PageEvent};
use crate::widgets::{Reachable, column, hint, icon, icon_button, paragraph, row, text};

mod layout;

use layout::{Layout, Zoom, step};

/// A page is drawn in bands of this height, so that a large one needs no large picture.
const BAND: f64 = 1400.;
const GAP: f32 = 14.;
/// Of a page on paper, on a screen without any scaling.
const WHOLE: f64 = 96. / 72.;
/// Larger files would fill the memory.
const LARGEST: u64 = 1024 * 1024 * 1024;
const TYPING: Duration = Duration::from_millis(200);

enum State {
    Reading,
    /// It needs a password. `true` if one was tried.
    Locked(bool),
    Broken(String),
    Open(Arc<File>),
}

/// How far the pages are scrolled, in pixels of the screen.
#[derive(Default)]
struct Place {
    left: Cell<f64>,
    top: Cell<f64>,
    width: Cell<f64>,
    height: Cell<f64>,
    bounds: Cell<Bounds<Pixels>>,
    /// Pixels of the screen in one of the window.
    factor: Cell<f64>,
}

#[derive(Clone, Default)]
struct Scroll(Rc<Place>);

impl Scroll {
    fn seen(&self) -> (f64, f64) {
        let (size, factor) = (self.0.bounds.get().size, self.0.factor.get());
        let long = |length: Pixels| f64::from(f32::from(length)) * factor;
        (long(size.width), long(size.height))
    }

    fn go(&self, left: f64, top: f64) {
        let (across, down) = self.seen();
        let place = &self.0;
        let most = |all: f64, seen: f64| (all - seen).max(0.);
        // Between two pixels, the pages would be blurred.
        let left = left.clamp(0., most(place.width.get(), across)).round();
        let top = top.clamp(0., most(place.height.get(), down)).round();
        place.left.set(left);
        place.top.set(top);
    }

    /// A place of the window among the pages.
    fn inside(&self, at: Point<Pixels>) -> (f64, f64) {
        let (place, factor) = (&self.0, self.0.factor.get());
        let at = at - place.bounds.get().origin;
        let long = |length: Pixels| f64::from(f32::from(length)) * factor;
        (long(at.x) + place.left.get(), long(at.y) + place.top.get())
    }

    fn in_window(&self, pixels: f64) -> Pixels {
        px((pixels / self.0.factor.get().max(0.1)) as f32)
    }
}

impl ScrollbarHandle for Scroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.bounds.get()
    }

    fn content_size(&self) -> Size<Pixels> {
        size(
            self.in_window(self.0.width.get()),
            self.in_window(self.0.height.get()),
        )
    }

    fn offset(&self) -> Point<Pixels> {
        point(
            -self.in_window(self.0.left.get()),
            -self.in_window(self.0.top.get()),
        )
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let factor = self.0.factor.get();
        let long = |length: Pixels| -f64::from(f32::from(length)) * factor;
        self.go(long(offset.x), long(offset.y));
    }
}

/// A part of a page that was drawn, or is being drawn.
struct Band {
    page: usize,
    /// From 0 to 1 on the page.
    part: Range<f64>,
    /// Of the layout it was made for.
    scale: f64,
    picture: Option<Arc<RenderImage>>,
}

/// A page and a place in its text.
type Spot = (usize, usize);

struct Match {
    page: usize,
    areas: Vec<Area>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Under {
    #[default]
    Nothing,
    Text,
    Link(usize, usize),
}

pub struct PdfPage {
    /// Empty for a preview, which isn't a file.
    path: PathBuf,
    is_preview: bool,
    /// How many PDFs a preview was given.
    shown: usize,
    stamp: Option<Stamp>,
    state: State,
    /// The one that opened the file, to read it again.
    password: String,
    /// What was asked before the file or the size changed isn't needed anymore.
    reading: Arc<AtomicU64>,
    zoom: Zoom,
    layout: Layout,
    scroll: Scroll,
    bands: Vec<Band>,
    broken: HashSet<usize>,
    words: HashMap<usize, Arc<(Words, Vec<Link>)>>,
    asked: HashSet<usize>,
    selection: Option<(Spot, Spot)>,
    /// Where the mouse went down, and whether it selects since then.
    press: Option<(Point<Pixels>, bool)>,
    under: Under,
    contents: Rc<Vec<Entry>>,
    has_contents: bool,
    finder: Entity<InputState>,
    goer: Entity<InputState>,
    unlocker: Entity<InputState>,
    found: Vec<Match>,
    current: usize,
    search: Option<(Arc<AtomicBool>, Task<()>)>,
    message: Option<String>,
    focus: FocusHandle,
    _changes: [Subscription; 3],
}

impl EventEmitter<PageEvent> for PdfPage {}

impl Focusable for PdfPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Whether a file is a PDF, also under another name.
pub fn is_pdf(path: &Path) -> bool {
    use std::io::Read;
    let mut start = [0; 5];
    let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut start));
    read.is_ok() && start == *b"%PDF-"
}

fn read(path: &Path, password: &str) -> Result<(File, Vec<Entry>), State> {
    let broken = |words: String| State::Broken(words);
    let length = std::fs::metadata(path).map_or(0, |it| it.len());
    if length > LARGEST {
        return Err(broken(t("This PDF is too large to show.").into()));
    }
    let bytes = std::fs::read(path);
    let bytes = bytes.map_err(|error| broken(t!("This file can’t be read: {error}", error)))?;
    read_bytes(bytes, password)
}

fn read_bytes(bytes: Vec<u8>, password: &str) -> Result<(File, Vec<Entry>), State> {
    let broken = |words: &str| State::Broken(words.into());
    let file = File::open(bytes, password).map_err(|problem| match problem {
        Problem::Password => State::Locked(!password.is_empty()),
        Problem::Protected => broken(t("This PDF is protected in a way that the app can’t read.")),
        Problem::Broken => broken(t("This PDF is damaged and can’t be shown.")),
    })?;
    let contents = file.contents();
    Ok((file, contents))
}

impl PdfPage {
    pub fn new(path: &Path, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self::empty(path, false, window, cx);
        this.open(cx);
        this
    }

    /// Shows PDFs that were just made, one after the other, with less around them.
    pub fn preview(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::empty(Path::new(""), true, window, cx)
    }

    /// The pages of a preview. What was in view stays there.
    pub fn show(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.shown += 1;
        let shown = self.shown;
        let work = cx.background_spawn(async move { read_bytes(bytes, "") });
        cx.spawn(async move |this, cx| {
            let read = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.shown == shown {
                    this.take(read, cx);
                }
            });
        })
        .detach();
    }

    fn empty(path: &Path, is_preview: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let finder = cx.new(|cx| InputState::new(window, cx).placeholder(t("Find text")));
        let goer = cx.new(|cx| InputState::new(window, cx).placeholder(t("Go to page")));
        let unlocker = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t("Password"))
        });
        let changes = [
            cx.subscribe(&finder, |this, _, event, cx| match event {
                InputEvent::Change => this.find(cx),
                InputEvent::PressEnter { shift, .. } => this.find_next(*shift, cx),
                _ => {}
            }),
            cx.subscribe_in(&goer, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.go(window, cx);
                }
            }),
            cx.subscribe_in(&unlocker, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.unlock(window, cx);
                }
            }),
        ];
        let this = Self {
            path: path.to_owned(),
            is_preview,
            shown: 0,
            stamp: None,
            state: State::Reading,
            password: String::new(),
            reading: Arc::default(),
            zoom: Zoom::Auto,
            layout: Layout::default(),
            scroll: Scroll::default(),
            bands: Vec::new(),
            broken: HashSet::new(),
            words: HashMap::new(),
            asked: HashSet::new(),
            selection: None,
            press: None,
            under: Under::Nothing,
            contents: Rc::default(),
            has_contents: false,
            finder,
            goer,
            unlocker,
            found: Vec::new(),
            current: 0,
            search: None,
            message: None,
            focus: cx.focus_handle(),
            _changes: changes,
        };
        cx.on_release(|this, cx| {
            this.stop_search();
            this.reading.fetch_add(1, Ordering::Relaxed);
            for band in this.bands.drain(..) {
                if let Some(picture) = band.picture {
                    cx.drop_image(picture, None);
                }
            }
        })
        .detach();
        this
    }

    pub fn finder(&self) -> Entity<InputState> {
        self.finder.clone()
    }

    pub fn goer(&self) -> Entity<InputState> {
        self.goer.clone()
    }

    pub fn moved(&mut self, path: &Path) {
        self.path = path.to_owned();
    }

    /// Shows the file again if another program made a new one, such as LaTeX.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if save::stamp(&self.path).ok() != self.stamp {
            self.open(cx);
        }
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        self.stamp = save::stamp(&self.path).ok();
        let (path, password) = (self.path.clone(), self.password.clone());
        let work = cx.background_spawn(async move { read(&path, &password) });
        let stamp = self.stamp;
        cx.spawn(async move |this, cx| {
            let read = work.await;
            let _ = this.update(cx, |this, cx| {
                // A newer one is being read.
                if this.stamp == stamp {
                    this.take(read, cx);
                }
            });
        })
        .detach();
    }

    fn take(&mut self, read: Result<(File, Vec<Entry>), State>, cx: &mut Context<Self>) {
        match read {
            Ok((file, contents)) => {
                self.reading.fetch_add(1, Ordering::Relaxed);
                // The old pictures stay until the new ones are there.
                self.bands.retain(|band| band.picture.is_some());
                for band in &mut self.bands {
                    band.scale = 0.;
                }
                let is_first = !matches!(self.state, State::Open(_));
                if is_first && !self.is_preview {
                    self.has_contents = !contents.is_empty();
                }
                self.contents = Rc::new(contents);
                let point = self.middle();
                let (gap, room) = (self.gap(cx), self.scroll.seen().0);
                // Pages of a preview can have another direction now.
                let scale = match self.is_preview {
                    true => self.zoom.scale(&file.sizes, room, gap, self.whole()),
                    false => self.layout.scale,
                };
                self.state = State::Open(Arc::new(file));
                self.broken.clear();
                self.words.clear();
                self.asked.clear();
                self.selection = None;
                self.message = None;
                if !is_first {
                    self.lay_out(scale, gap, room, point);
                    self.find(cx);
                }
            }
            // A program that writes the file again may only be halfway.
            Err(State::Broken(_)) if matches!(self.state, State::Open(_)) => {
                self.message = Some(t("The file changed, but can’t be read now").into());
            }
            Err(state) => self.state = state,
        }
        cx.notify();
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.password = self.unlocker.read(cx).value().to_string();
        self.state = State::Reading;
        self.unlocker
            .update(cx, |field, cx| field.set_value("", window, cx));
        window.focus(&self.focus, cx);
        self.open(cx);
        cx.notify();
    }

    fn file(&self) -> Option<&Arc<File>> {
        match &self.state {
            State::Open(file) => Some(file),
            _ => None,
        }
    }

    fn gap(&self, cx: &App) -> f64 {
        (f64::from(GAP * zoom(cx)) * self.scroll.0.factor.get()).round()
    }

    /// What is in the middle of the upper edge, which stays there when pages change.
    fn middle(&self) -> ((usize, f64, f64), (f64, f64)) {
        let across = self.scroll.seen().0 / 2.;
        let place = &self.scroll.0;
        let point = self
            .layout
            .point_at(place.left.get() + across, place.top.get());
        (point, (across, 0.))
    }

    /// Makes a new layout and keeps a point of a page at its place in the view.
    fn lay_out(
        &mut self,
        scale: f64,
        gap: f64,
        room: f64,
        (point, seen_at): ((usize, f64, f64), (f64, f64)),
    ) {
        let Some(file) = self.file() else { return };
        self.layout = Layout::new(&file.sizes, scale, gap, room);
        let place = &self.scroll.0;
        place.width.set(self.layout.width);
        place.height.set(self.layout.height);
        let (across, down) = self.layout.place_of(point);
        self.scroll.go(across - seen_at.0, down - seen_at.1);
    }

    /// 1 is the size on paper.
    fn size(&self) -> f64 {
        self.layout.scale / self.whole()
    }

    fn whole(&self) -> f64 {
        WHOLE * self.scroll.0.factor.get()
    }

    /// Changes the size around a place of the window, or around the middle.
    fn resize(&mut self, wanted: Zoom, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let Some(file) = self.file().cloned() else {
            return;
        };
        self.zoom = wanted;
        let place = &self.scroll.0;
        let fixed = match at {
            Some(at) => {
                let (across, down) = self.scroll.inside(at);
                let seen_at = (across - place.left.get(), down - place.top.get());
                (self.layout.point_at(across, down), seen_at)
            }
            None => self.middle(),
        };
        let (gap, room) = (self.gap(cx), self.scroll.seen().0);
        let scale = wanted.scale(&file.sizes, room, gap, self.whole());
        if scale != self.layout.scale {
            self.reading.fetch_add(1, Ordering::Relaxed);
            self.bands.retain(|band| band.picture.is_some());
            self.lay_out(scale, gap, room, fixed);
        }
        cx.notify();
    }

    fn scroll_by(&mut self, across: f64, down: f64, cx: &mut Context<Self>) {
        let place = &self.scroll.0;
        self.scroll
            .go(place.left.get() + across, place.top.get() + down);
        cx.notify();
    }

    fn go_to(&mut self, page: usize, down: Option<f32>, cx: &mut Context<Self>) {
        let Some(sheet) = self.layout.sheets.get(page) else {
            return;
        };
        let down = f64::from(down.unwrap_or(0.)) * self.layout.scale;
        let top = sheet.top + down - self.gap(cx);
        self.scroll.go(self.scroll.0.left.get(), top);
        cx.notify();
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.layout.sheets.len();
        let words = self.goer.read(cx).value();
        match words.trim().parse::<usize>() {
            Ok(page) if (1..=count).contains(&page) => {
                self.message = None;
                self.go_to(page - 1, None, cx);
                self.goer
                    .update(cx, |field, cx| field.set_value("", window, cx));
                window.focus(&self.focus, cx);
            }
            _ if words.trim().is_empty() => {}
            _ => self.message = Some(t!("Write a page from 1 to {count}", count)),
        }
        cx.notify();
    }

    fn follow(&mut self, goal: &Goal, cx: &mut Context<Self>) {
        match goal {
            Goal::Page(page, down) => self.go_to(*page, *down, cx),
            // The file can be anyone's, so only what a browser or a mail program opens.
            Goal::Address(address) => match Folders::default().link(address) {
                Leads::Web => cx.open_url(address),
                _ => {
                    self.message =
                        Some(t("This link leads to something that isn’t a website").into());
                    cx.notify();
                }
            },
        }
    }

    /// Asks for the pictures and words that are missing for what is seen.
    fn need(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.file().cloned() else {
            return;
        };
        let (top, seen) = (self.scroll.0.top.get(), self.scroll.seen().1);
        let near = top - seen * 0.5..top + seen * 1.5;
        let far = top - seen * 2.5..top + seen * 3.5;
        let layout = &self.layout;
        let is_in = |view: &Range<f64>, page: usize, part: &Range<f64>| {
            layout.sheets.get(page).is_some_and(|sheet| {
                let place = |part: f64| sheet.top + part * sheet.height;
                place(part.start) < view.end && place(part.end) > view.start
            })
        };
        let scale = layout.scale;
        let mut wanted = Vec::new();
        let first = layout.page_at(near.start);
        for (page, sheet) in layout.sheets.iter().enumerate().skip(first) {
            if sheet.top > near.end {
                break;
            }
            let count = (sheet.height / BAND).ceil().max(1.) as usize;
            for number in 0..count {
                let from = number as f64 * BAND;
                let to = (from + BAND).min(sheet.height);
                let part = from / sheet.height..to / sheet.height;
                let is_known = |band: &Band| {
                    band.page == page && band.scale == scale && band.part.start == part.start
                };
                if is_in(&near, page, &part)
                    && !self.broken.contains(&page)
                    && !self.bands.iter().any(is_known)
                {
                    wanted.push((
                        page,
                        part,
                        from as u32,
                        sheet.width as u32,
                        (to - from) as u32,
                    ));
                }
            }
            if self.asked.insert(page) {
                let (file, reading) = (file.clone(), self.reading_of_file());
                let work = cx.background_spawn(async move { (file.words(page), file.links(page)) });
                cx.spawn(async move |this, cx| {
                    let read = work.await;
                    let _ = this.update(cx, |this, cx| {
                        if this.reading_of_file() == reading {
                            this.words.insert(page, Arc::new(read));
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        // Old sizes are only shown until the new one is there.
        let is_covered = |old: &Band| {
            let mut new = self.bands.iter().filter(|band| {
                band.page == old.page
                    && band.scale == scale
                    && band.part.start < old.part.end
                    && band.part.end > old.part.start
                    && is_in(&near, band.page, &band.part)
            });
            let is_waiting = wanted.iter().any(|(page, ..)| *page == old.page);
            !is_waiting && new.all(|band| band.picture.is_some())
        };
        let is_needed: Vec<_> = self
            .bands
            .iter()
            .map(|band| {
                let is_near = is_in(&far, band.page, &band.part);
                is_near && (band.scale == scale || !is_covered(band))
            })
            .collect();
        let mut is_needed = is_needed.into_iter();
        let mut gone = Vec::new();
        self.bands.retain_mut(|band| {
            let stays = is_needed.next().unwrap_or(true);
            if !stays {
                gone.extend(band.picture.take());
            }
            stays
        });
        for picture in gone {
            cx.drop_image(picture, Some(window));
        }
        for (page, part, from, width, height) in wanted {
            self.bands.push(Band {
                page,
                part: part.clone(),
                scale,
                picture: None,
            });
            let (file, reading) = (file.clone(), self.reading.clone());
            let now = reading.load(Ordering::Relaxed);
            let work = cx.background_spawn(async move {
                if reading.load(Ordering::Relaxed) != now {
                    return None;
                }
                Some(draw(&file, page, scale, from, width, height))
            });
            cx.spawn(async move |this, cx| {
                let Some(picture) = work.await else { return };
                let _ = this.update(cx, |this, cx| {
                    if this.reading.load(Ordering::Relaxed) != now {
                        return;
                    }
                    if picture.is_none() {
                        this.broken.insert(page);
                    }
                    let mut bands = this.bands.iter_mut();
                    let band = bands
                        .find(|band| band.page == page && band.scale == scale && band.part == part);
                    if let Some(band) = band {
                        band.picture = picture;
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Tells whether words belong to the file that is open now.
    fn reading_of_file(&self) -> usize {
        self.file().map_or(0, |file| Arc::as_ptr(file) as usize)
    }

    /// The page at a place of the window, and where it is on it in points.
    fn at(&self, at: Point<Pixels>) -> (usize, f32, f32) {
        let (across, down) = self.scroll.inside(at);
        let (page, across, down) = self.layout.point_at(across, down);
        let size = self.file().and_then(|file| file.sizes.get(page));
        let (width, height) = size.copied().unwrap_or_default();
        (page, across as f32 * width, down as f32 * height)
    }

    fn spot(&self, at: Point<Pixels>) -> Option<Spot> {
        let (page, across, down) = self.at(at);
        let read = self.words.get(&page)?;
        Some((page, read.0.near(across, down)))
    }

    fn under(&self, at: Point<Pixels>) -> Under {
        let (page, across, down) = self.at(at);
        let Some(read) = self.words.get(&page) else {
            return Under::Nothing;
        };
        let mut links = read.1.iter();
        match links.position(|link| link.place.contains(across, down)) {
            Some(link) => Under::Link(page, link),
            None if read.0.at(across, down).is_some() => Under::Text,
            None => Under::Nothing,
        }
    }

    fn on_press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.press = Some((event.position, false));
        self.message = None;
        let spot = self.spot(event.position);
        let part = |range: fn(&Words, usize) -> Range<usize>| {
            let (page, _) = spot?;
            let (_, across, down) = self.at(event.position);
            let words = &self.words.get(&page)?.0;
            let place = words.at(across, down).or(spot.map(|spot| spot.1))?;
            let range = range(words, place);
            Some(((page, range.start), (page, range.end)))
        };
        self.selection = match event.click_count {
            1 if event.modifiers.shift => self.selection.map(|it| it.0).or(spot).zip(spot),
            1 => spot.map(|spot| (spot, spot)),
            2 => part(Words::word),
            _ => part(Words::line),
        };
        cx.notify();
    }

    fn on_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let is_held = event.pressed_button == Some(MouseButton::Left);
        if !is_held {
            self.press = None;
        }
        if let Some((from, is_selecting)) = self.press {
            let is_far = (event.position - from).magnitude() > 4.;
            if is_selecting || is_far {
                self.press = Some((from, true));
                if let (Some(spot), Some(selection)) =
                    (self.spot(event.position), &mut self.selection)
                    && selection.1 != spot
                {
                    selection.1 = spot;
                    cx.notify();
                }
            }
            return;
        }
        let under = self.under(event.position);
        if under != self.under {
            self.under = under;
            cx.notify();
        }
    }

    fn on_release(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let press = self.press.take();
        if event.click_count != 1 || !matches!(press, Some((_, false))) {
            return;
        }
        if let Under::Link(page, link) = self.under(event.position)
            && let Some(read) = self.words.get(&page).cloned()
        {
            self.follow(&read.1[link].goal, cx);
        }
    }

    fn on_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(window.line_height());
        let (across, down) = (f64::from(f32::from(delta.x)), f64::from(f32::from(delta.y)));
        if event.modifiers.secondary(cx) {
            let size = self.size() * (down / 240.).clamp(-0.5, 0.5).exp();
            let size = size.clamp(layout::SMALLEST, layout::LARGEST);
            self.resize(Zoom::Exact(size), Some(event.position), cx);
            return cx.stop_propagation();
        }
        let factor = self.scroll.0.factor.get();
        let (across, down) = if event.modifiers.shift && across == 0. {
            (down, 0.)
        } else {
            (across, down)
        };
        self.scroll_by(-across * factor, -down * factor, cx);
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
        if held.alt || self.file().is_none() {
            return;
        }
        let line = 48. * self.scroll.0.factor.get();
        let page = self.scroll.seen().1 * 0.9;
        let end = self.layout.height;
        let written = keys.key_char.as_deref();
        match keys.key.as_str() {
            "c" if is_main && !held.shift => self.copy(cx),
            "a" if is_main && !held.shift => {
                let last = self.layout.sheets.len().saturating_sub(1);
                self.selection = Some(((0, 0), (last, usize::MAX)));
                cx.notify();
            }
            "home" => self.scroll_by(0., -end, cx),
            "end" => self.scroll_by(0., end, cx),
            _ if held.control || held.platform => return,
            "up" => self.scroll_by(0., -line, cx),
            "down" => self.scroll_by(0., line, cx),
            "left" => self.scroll_by(-line, 0., cx),
            "right" => self.scroll_by(line, 0., cx),
            "pageup" => self.scroll_by(0., -page, cx),
            "pagedown" => self.scroll_by(0., page, cx),
            "space" => self.scroll_by(0., if held.shift { -page } else { page }, cx),
            "escape" if self.selection.is_some() => {
                self.selection = None;
                cx.notify();
            }
            _ if written == Some("+") => self.step(true, cx),
            _ if written == Some("-") => self.step(false, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn step(&mut self, is_larger: bool, cx: &mut Context<Self>) {
        self.resize(Zoom::Exact(step(self.size(), is_larger)), None, cx);
    }

    /// The selected part of a page.
    fn selected(&self, page: usize) -> Option<Range<usize>> {
        let (one, other) = self.selection?;
        let (from, to) = (one.min(other), one.max(other));
        if from == to || !(from.0..=to.0).contains(&page) {
            return None;
        }
        let start = if page == from.0 { from.1 } else { 0 };
        let end = if page == to.0 { to.1 } else { usize::MAX };
        Some(start..end)
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let (Some(file), Some((one, other))) = (self.file().cloned(), self.selection) else {
            return;
        };
        let pages = one.0.min(other.0)..=one.0.max(other.0);
        let parts: Vec<_> = pages
            .filter_map(|page| Some((page, self.selected(page)?, self.words.get(&page).cloned())))
            .collect();
        if parts.is_empty() {
            return;
        }
        // Pages that nobody saw yet are read first.
        let work = cx.background_spawn(async move {
            let parts = parts.into_iter().map(|(page, part, read)| {
                let text = match read {
                    Some(read) => read.0.text.clone(),
                    None => file.words(page).text,
                };
                let end = part.end.min(text.len());
                text.get(part.start..end).unwrap_or_default().to_owned()
            });
            parts.collect::<Vec<_>>().join("\n")
        });
        cx.spawn(async move |this, cx| {
            let text = work.await;
            let _ = this.update(cx, |this, cx| {
                this.message = Some(t("Copied").into());
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                cx.notify();
            });
        })
        .detach();
    }

    fn stop_search(&mut self) {
        if let Some((stop, _)) = self.search.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        self.stop_search();
        self.found.clear();
        self.message = None;
        cx.notify();
        let wanted = self.finder.read(cx).value().to_string();
        let Some(file) = self.file().cloned() else {
            return;
        };
        if wanted.trim().is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING).await;
            let work = cx.background_spawn(async move {
                let mut found = Vec::new();
                for page in 0..file.sizes.len() {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let words = file.words(page);
                    found.extend(words.find(&wanted).into_iter().map(|text| Match {
                        page,
                        areas: words.areas(&text),
                    }));
                }
                found
            });
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.search = None;
                let seen = this.seen_page();
                let next = found.iter().position(|it| it.page >= seen);
                this.found = found;
                this.show_match(next.unwrap_or(0), cx);
            });
        });
        self.search = Some((stop, task));
    }

    fn find_next(&mut self, is_back: bool, cx: &mut Context<Self>) {
        let count = self.found.len();
        if count > 0 {
            let step = if is_back { count - 1 } else { 1 };
            self.show_match((self.current + step) % count, cx);
        }
    }

    fn show_match(&mut self, number: usize, cx: &mut Context<Self>) {
        self.current = number;
        cx.notify();
        let Some(found) = self.found.get(number) else {
            self.message = Some(t("Nothing found").into());
            return;
        };
        let count = self.found.len();
        self.message = Some(t!("{at} of {count}", at = number + 1, count));
        let sheet = self.layout.sheets.get(found.page).copied();
        let (Some(sheet), Some(area)) = (sheet, found.areas.first()) else {
            return;
        };
        let scale = self.layout.scale;
        let place = &self.scroll.0;
        let (across, down) = self.scroll.seen();
        let top = sheet.top + f64::from(area.top) * scale;
        let bottom = sheet.top + f64::from(area.bottom) * scale;
        let left = sheet.left + f64::from(area.left) * scale;
        let right = sheet.left + f64::from(area.right) * scale;
        let is_seen =
            |from: f64, to: f64, start: f64, seen: f64| from >= start && to <= start + seen;
        let new_top = if is_seen(top, bottom, place.top.get(), down) {
            place.top.get()
        } else {
            (top + bottom - down) / 2.
        };
        let new_left = if is_seen(left, right, place.left.get(), across) {
            place.left.get()
        } else {
            (left + right - across) / 2.
        };
        self.scroll.go(new_left, new_top);
    }

    fn seen_page(&self) -> usize {
        let place = &self.scroll.0;
        self.layout.current(place.top.get(), self.scroll.seen().1)
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.file().cloned() else {
            return;
        };
        let factor = f64::from(window.scale_factor());
        let place = self.scroll.0.clone();
        let is_other = place.bounds.get().size != bounds.size || place.factor.get() != factor;
        let is_first = self.layout.sheets.is_empty();
        let fixed = self.middle();
        place.bounds.set(bounds);
        place.factor.set(factor);
        if is_other || is_first {
            let (gap, room) = (self.gap(cx), self.scroll.seen().0);
            let scale = self.zoom.scale(&file.sizes, room, gap, self.whole());
            if scale != self.layout.scale {
                self.reading.fetch_add(1, Ordering::Relaxed);
                self.bands.retain(|band| band.picture.is_some());
            }
            let fixed = if is_first {
                ((0, 0.5, 0.), (room / 2., gap))
            } else {
                fixed
            };
            self.lay_out(scale, gap, room, fixed);
            // The size and the page above were drawn before this.
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        self.need(window, cx);
        let look = look(cx).clone();
        let (top, left) = (place.top.get(), place.left.get());
        let end = top + self.scroll.seen().1;
        let first = self.layout.page_at(top);
        for (page, sheet) in self.layout.sheets.iter().enumerate().skip(first) {
            if sheet.top > end {
                break;
            }
            // Counted from the first pixel of the window, so that nothing is between two.
            let edge = |pixels: f64, from: Pixels| {
                let from = (f64::from(f32::from(from)) * factor).round();
                self.scroll.in_window(from + pixels)
            };
            let area = |from_left: f64, from_top: f64, width: f64, height: f64| Bounds {
                origin: point(
                    edge(sheet.left - left + from_left, bounds.origin.x),
                    edge(sheet.top - top + from_top, bounds.origin.y),
                ),
                size: size(self.scroll.in_window(width), self.scroll.in_window(height)),
            };
            let whole = area(0., 0., sheet.width, sheet.height);
            let rim = area(-1., -1., sheet.width + 2., sheet.height + 2.);
            window.paint_quad(fill(rim, c(look.edge)));
            window.paint_quad(fill(whole, white()));
            let scale = self.layout.scale;
            let of_page = self.bands.iter().filter(|band| band.page == page);
            let (new, old): (Vec<_>, Vec<_>) = of_page.partition(|band| band.scale == scale);
            for band in old.into_iter().chain(new) {
                let Some(picture) = &band.picture else {
                    continue;
                };
                let from = (band.part.start * sheet.height).round();
                let to = (band.part.end * sheet.height).round();
                let at = area(0., from, sheet.width, to - from);
                let _ = window.paint_image(at, at, Corners::default(), picture.clone(), 0, false);
            }
            let mut mark = |it: &Area, color: Hsla| {
                let long = |points: f32| f64::from(points) * scale;
                let at = area(
                    long(it.left),
                    long(it.top),
                    long(it.right - it.left),
                    long(it.bottom - it.top),
                );
                window.paint_quad(fill(at.intersect(&whole), color));
            };
            let found = self.found.partition_point(|it| it.page < page);
            for (number, it) in self.found.iter().enumerate().skip(found) {
                if it.page != page {
                    break;
                }
                let is_current = number == self.current;
                let color = if is_current { look.accent } else { look.warn };
                for it in &it.areas {
                    mark(it, c(color).opacity(if is_current { 0.5 } else { 0.35 }));
                }
            }
            if let (Some(part), Some(read)) = (self.selected(page), self.words.get(&page)) {
                for it in read.0.areas(&part) {
                    mark(&it, rgb(0x2f7de1).alpha(0.3).into());
                }
            }
        }
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let count = self.layout.sheets.len();
        let is_fit = self.zoom == Zoom::Width;
        let address = match self.under {
            Under::Link(page, link) => {
                let link = self.words.get(&page).and_then(|read| read.1.get(link));
                link.map(|link| match &link.goal {
                    Goal::Page(page, _) => t!("Page {page}", page = page + 1),
                    Goal::Address(address) => address.clone(),
                })
            }
            _ => None,
        };
        let words = match (address, &self.search, &self.message) {
            (Some(address), ..) => address,
            (_, Some(_), _) => t("Searching…").into(),
            (_, _, Some(message)) => message.clone(),
            _ => String::new(),
        };
        let hover = c(look.hover);
        let choice = |id: &'static str, label: String, is_on: bool, words: &'static str| {
            row()
                .id(id)
                .h(u(24.))
                .px(u(8.))
                .flex_none()
                .rounded(u(6.))
                .when(is_on, |button| button.bg(hover))
                .hover(move |style| style.bg(hover))
                .role(Role::Button)
                .reachable(cx)
                .aria_label(words)
                .tooltip(hint(words))
                .child(text(label, 12., look.soft))
        };
        let size = format!("{:.0}%", self.size() * 100.);
        let is_file = !self.is_preview;
        pages::bar(cx)
            .when(is_file && !self.contents.is_empty(), |bar| {
                bar.child(
                    icon_button("pdf-contents", "list-tree", t("Contents"), cx).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.has_contents = !this.has_contents;
                            cx.notify();
                        }),
                    ),
                )
            })
            .when(is_file, |bar| {
                bar.child(
                    div()
                        .w(u(96.))
                        .flex_none()
                        .child(Input::new(&self.goer).small()),
                )
            })
            .child(
                text(
                    t!("{at} of {count}", at = self.seen_page() + 1, count),
                    12.,
                    look.muted,
                )
                .flex_none(),
            )
            .child(
                icon_button("pdf-smaller", "minus", t("Smaller"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
            )
            .child(
                choice("pdf-size", size, false, t("As large as on paper"))
                    .on_click(cx.listener(|this, _, _, cx| this.resize(Zoom::Exact(1.), None, cx))),
            )
            .child(
                icon_button("pdf-larger", "plus", t("Larger"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
            )
            .child(
                choice(
                    "pdf-width",
                    t("Fit").into(),
                    is_fit,
                    t("As wide as the window"),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let is_fit = this.zoom == Zoom::Width;
                    let zoom = if is_fit { Zoom::Auto } else { Zoom::Width };
                    this.resize(zoom, None, cx);
                })),
            )
            .child(
                text(words, 12., look.muted)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right(),
            )
            .when(is_file, |bar| {
                bar.child(pages::finder(&self.finder))
                    .child(
                        icon_button("find-before", "arrow-up", t("The one before"), cx)
                            .on_click(cx.listener(|this, _, _, cx| this.find_next(true, cx))),
                    )
                    .child(
                        icon_button("find-next", "arrow-down", t("The next one"), cx)
                            .on_click(cx.listener(|this, _, _, cx| this.find_next(false, cx))),
                    )
            })
    }

    fn render_contents(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let edge = c(look(cx).edge);
        let entries = self.contents.clone();
        let list = uniform_list(
            "pdf-contents-list",
            entries.len(),
            cx.processor(move |_, rows: Range<usize>, _, cx| {
                let look = look(cx).clone();
                let hover = c(look.hover);
                rows.map(|number| {
                    let entry = &entries[number];
                    let goal = entry.goal.clone();
                    let color = if entry.depth == 0 { look.fg } else { look.soft };
                    row()
                        .id(number)
                        .role(Role::Link)
                        .h(u(26.))
                        .w_full()
                        .pl(u(10. + 12. * entry.depth.min(6) as f32))
                        .pr(u(8.))
                        .rounded(u(6.))
                        .overflow_hidden()
                        .hover(move |style| style.bg(hover))
                        .tooltip(hint(entry.title.clone()))
                        .child(text(entry.title.clone(), 12.5, color).min_w_0().truncate())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            window.focus(&this.focus, cx);
                            if let Some(goal) = &goal {
                                this.follow(goal, cx);
                            }
                        }))
                })
                .collect::<Vec<_>>()
            }),
        );
        div()
            .w(u(230.))
            .flex_none()
            .h_full()
            .p(u(6.))
            .border_r_1()
            .border_color(edge)
            .child(list.size_full())
    }

    fn render_lock(&self, was_tried: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let words = if was_tried {
            (t("That isn’t the password. Try again."), look.bad)
        } else {
            (
                t("This PDF is protected. Write its password to read it."),
                look.soft,
            )
        };
        column()
            .size_full()
            .items_center()
            .justify_center()
            .gap(u(14.))
            .child(icon("lock", 28., look.muted))
            .child(paragraph(words.0, 13.5, words.1))
            .child(
                row()
                    .gap(u(8.))
                    .child(div().w(u(220.)).child(Input::new(&self.unlocker)))
                    .child(
                        Button::new("unlock")
                            .primary()
                            .label(t("Open"))
                            .on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))),
                    ),
            )
    }
}

/// Draws a part of a page. `None` if the page is broken.
pub fn draw(
    file: &File,
    page: usize,
    scale: f64,
    from: u32,
    width: u32,
    height: u32,
) -> Option<Arc<RenderImage>> {
    let picture = file.draw(page, scale as f32, from, width, height)?;
    let mut pixels = picture.pixels;
    // The window wants blue first.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(picture.width, picture.height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
}

impl Render for PdfPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        if matches!(self.state, State::Locked(_)) && self.focus.is_focused(window) {
            // The password is the only thing to write here.
            let field = self.unlocker.clone();
            window.defer(cx, move |window, cx| {
                field.update(cx, |field, cx| field.focus(window, cx));
            });
        }
        let words = |words: String| {
            row()
                .size_full()
                .justify_center()
                .child(text(words, 13., look.muted))
        };
        let page = column()
            .id("pdf-page")
            .size_full()
            .on_key_down(cx.listener(Self::on_key));
        let other = match &self.state {
            State::Open(_) => None,
            State::Reading => Some(words(t("Opening…").into()).into_any_element()),
            State::Broken(problem) => Some(words(problem.clone()).into_any_element()),
            State::Locked(was_tried) => Some(self.render_lock(*was_tried, cx).into_any_element()),
        };
        if let Some(other) = other {
            return page.child(div().track_focus(&self.focus).size_full().child(other));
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
        let cursor = match self.under {
            Under::Link(..) => CursorStyle::PointingHand,
            Under::Text => CursorStyle::IBeam,
            Under::Nothing => CursorStyle::Arrow,
        };
        let sheets = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                div()
                    .id("pdf-sheets")
                    .track_focus(&self.focus)
                    .size_full()
                    .cursor(cursor)
                    .role(Role::Document)
                    .aria_label(t("Pages"))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_press))
                    .on_mouse_move(cx.listener(Self::on_move))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::on_release))
                    .on_scroll(cx.listener(Self::on_wheel))
                    .child(picture),
            )
            .vertical_scrollbar(&self.scroll)
            .horizontal_scrollbar(&self.scroll);
        page.child(self.render_bar(cx)).child(
            row()
                .items_stretch()
                .flex_1()
                .min_h_0()
                .when(self.has_contents && !self.contents.is_empty(), |parts| {
                    parts.child(self.render_contents(cx))
                })
                .child(sheets),
        )
    }
}
