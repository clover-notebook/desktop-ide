//! The project as a garden. Every file is a plant that someone can pull at, and the
//! line below goes back through the commits, so that the garden grows once more. How
//! the plants look and move is in `art/garden.rs`.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clover_build::testing::is_of_others;
use clover_git::growth::Growth;
use clover_git::program::Repository;
use clover_project::todos::{self, Comments};
use clover_tests::find::{in_file, together};
use clover_toolchain::language::{self, Language};
use clover_words::{plural, t};
use gpui_kit::{prelude::*, *};

use crate::art::Grid;
use crate::art::garden::{Garden, Hand, Seed, Species};
use crate::art::view::{LINE_HEIGHT, paint_grid};
use crate::commits::time;
use crate::history_panel::day;
use crate::look::{c, look, u, zoom};
use crate::widgets::{column, file_icon, icon_button, medium, paragraph, row, text};

/// While something moves by a hand, and while only the wind blows.
const QUICK: Duration = Duration::from_millis(33);
const CALM: Duration = Duration::from_millis(80);
/// How long the plants still move after a hand touched them.
const RESTLESS: Duration = Duration::from_millis(2500);
/// Programs often change many files one after the other.
const PAUSE: Duration = Duration::from_millis(600);
/// How wide a character is.
const LETTER: f32 = 7.4;
/// The longest files are shown. A garden with more is a forest.
const MOST_PLANTS: usize = 240;
const MOST_FILES: usize = 20_000;
/// Longer texts are data, and reading them takes long.
const LONGEST: u64 = 1024 * 1024;
const MOST_COMMITS: usize = 4000;
/// How many seconds the whole history takes.
const PLAY: f32 = 14.;
/// Closer than this, a press is a click and not a pull.
const CLICK: f32 = 4.;

pub enum GardenEvent {
    Open(PathBuf),
}

impl EventEmitter<GardenEvent> for GardenPage {}

/// A file with a plant.
struct Planted {
    path: PathBuf,
    /// From the folder of the project.
    name: String,
    seed: Seed,
}

struct Read {
    files: Vec<Planted>,
    beds: Vec<String>,
    /// All files that could have a plant.
    count: usize,
    growth: Option<Growth>,
}

/// What the mouse button holds.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Plant { index: usize, from: Point<Pixels> },
    Ground { x: Pixels, from: f32 },
    Time,
}

pub struct GardenPage {
    root: PathBuf,
    /// Whose commits are read. Nothing without Git, or while the folder isn't trusted.
    repository: Option<Arc<Repository>>,
    read: Option<Read>,
    /// Made for a height, and made again for another one.
    garden: Option<(usize, Garden)>,
    grid: Grid,
    /// The commit that is shown, or today. It has a part, so that playing is smooth.
    moment: Option<f32>,
    is_playing: bool,
    /// Where the left edge is, and where it goes.
    scroll: f32,
    scroll_to: f32,
    hand: Option<Hand>,
    pointed: Option<usize>,
    held: Option<Held>,
    last: Instant,
    touched: Instant,
    ticking: bool,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    track: Rc<Cell<Bounds<Pixels>>>,
    work: Option<Task<()>>,
    focus: FocusHandle,
}

impl Focusable for GardenPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn species_of(path: &Path) -> Option<Species> {
    if language::is_header(path) {
        return Some(Species::Fern);
    }
    match language::of_source(path) {
        Some(Language::C) => return Some(Species::Clover),
        Some(Language::Cpp) => return Some(Species::Daisy),
        None => {}
    }
    if clover_cells::file::is_notebook(path) {
        return Some(Species::Bells);
    }
    if Comments::of(path) == Some(Comments::Hash) {
        return Some(Species::Cactus);
    }
    let ending = path.extension()?.to_str()?.to_ascii_lowercase();
    match ending.as_str() {
        "md" => Some(Species::Mushroom),
        "txt" | "json" | "csv" | "py" | "sh" | "js" | "ts" | "html" | "css" | "xml" | "toml"
        | "yml" | "yaml" | "ini" | "glsl" | "vert" | "frag" | "hlsl" | "metal" | "asm" | "s"
        | "rs" | "java" | "lua" => Some(Species::Reed),
        _ => None,
    }
}

/// Reads the files, and what the commits did to them. `files` are those of the project.
fn read(root: &Path, files: Vec<PathBuf>, repository: Option<&Repository>) -> Read {
    let mut found = Vec::new();
    for path in files {
        let Some(species) = species_of(&path) else {
            continue;
        };
        if std::fs::metadata(&path).is_ok_and(|about| about.len() > LONGEST) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let todos = Comments::of(&path).map_or(0, |comments| todos::find(&text, comments).len());
        let tests = in_file(&path, &text).map_or(0, |read| {
            let found = together(vec![(&path, read)]);
            found.iter().map(|(_, found)| found.tests.len()).sum()
        });
        let name = path.strip_prefix(root).unwrap_or(&path);
        found.push(Planted {
            name: name.to_string_lossy().into_owned(),
            seed: Seed {
                species,
                bed: 0,
                // A new file is a small plant, not none.
                lines: text.lines().count().max(1),
                todos,
                tests,
                is_fresh: false,
            },
            path,
        });
    }
    let count = found.len();
    found.sort_by_key(|file| std::cmp::Reverse(file.seed.lines));
    found.truncate(MOST_PLANTS);
    found.sort_by(|one, other| {
        let place = |file: &Planted| (file.path.parent().map(Path::to_owned), file.name.clone());
        place(one).cmp(&place(other))
    });
    let mut beds: Vec<String> = Vec::new();
    for file in &mut found {
        let folder = Path::new(&file.name).parent().unwrap_or(Path::new(""));
        let folder = match folder.to_string_lossy() {
            folder if folder.is_empty() => "/".to_owned(),
            folder => folder.replace('\\', "/"),
        };
        if beds.last() != Some(&folder) {
            beds.push(folder);
        }
        file.seed.bed = beds.len() - 1;
    }
    let growth = repository.and_then(|repository| {
        if let Ok(status) = repository.status() {
            let changed: HashSet<PathBuf> = status
                .changes
                .iter()
                .map(|change| repository.root.join(&change.name))
                .collect();
            for file in &mut found {
                file.seed.is_fresh = changed.contains(&file.path);
            }
        }
        let names: Vec<_> = found
            .iter()
            .map(|file| {
                let name = repository.name_of(&file.path).unwrap_or_default();
                (name, file.seed.lines)
            })
            .collect();
        repository.growth(&names, MOST_COMMITS).ok()
    });
    Read {
        files: found,
        beds,
        count,
        // One commit is no history to go through.
        growth: growth.filter(|growth| growth.moments.len() > 1),
    }
}

impl GardenPage {
    pub fn new(root: PathBuf, repository: Option<Arc<Repository>>, cx: &mut Context<Self>) -> Self {
        let now = Instant::now();
        let mut this = Self {
            root,
            repository,
            read: None,
            garden: None,
            grid: Grid::new(0, 0, LINE_HEIGHT),
            moment: None,
            is_playing: false,
            scroll: 0.,
            scroll_to: 0.,
            hand: None,
            pointed: None,
            held: None,
            last: now,
            touched: now,
            ticking: false,
            bounds: Rc::default(),
            track: Rc::default(),
            work: None,
            focus: cx.focus_handle(),
        };
        this.look(Duration::ZERO, cx);
        this
    }

    pub fn is_of(&self, root: &Path) -> bool {
        self.root == root
    }

    /// Files changed on the disk.
    pub fn look_again_at(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if paths.iter().any(|path| path.starts_with(&self.root)) {
            self.look(PAUSE, cx);
        }
    }

    fn look(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let (root, repository) = (self.root.clone(), self.repository.clone());
        self.work = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let work = cx.background_executor().spawn(async move {
                let mut files = clover_workspace::files::all(&root, MOST_FILES);
                files.retain(|path| !is_of_others(path, &root));
                read(&root, files, repository.as_deref())
            });
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                let before = this.read.replace(found);
                let old = this.garden.take();
                if let Some((rows, garden)) = old {
                    // What grew already stays as high as it is.
                    let before = before.map(|read| read.files).unwrap_or_default();
                    this.plant(rows, Some((&garden, &before)));
                }
                this.touched = Instant::now();
                cx.notify();
            });
        }));
    }

    /// Makes the garden for this many rows.
    fn plant(&mut self, rows: usize, old: Option<(&Garden, &[Planted])>) {
        let Some(read) = &self.read else {
            return;
        };
        let seeds = read.files.iter().map(|file| file.seed.clone()).collect();
        let height = rows as f32 * LINE_HEIGHT;
        let mut garden = Garden::new(seeds, &read.beds, height, LINE_HEIGHT);
        if let Some((old, before)) = old {
            for (index, file) in read.files.iter().enumerate() {
                let same = before.iter().position(|it| it.path == file.path);
                if let Some(same) = same {
                    garden.take_over(index, old, same);
                }
            }
        }
        self.garden = Some((rows, garden));
        self.follow_time();
    }

    /// Lets the plants grow to where they were at the commit that is shown.
    fn follow_time(&mut self) {
        let (Some(read), Some((_, garden))) = (&self.read, &mut self.garden) else {
            return;
        };
        for (index, file) in read.files.iter().enumerate() {
            let lines = match (self.moment, &read.growth) {
                (Some(moment), Some(growth)) => growth.lines(index, moment as usize),
                _ => file.seed.lines,
            };
            garden.grow_to(index, lines);
        }
    }

    fn last_moment(&self) -> f32 {
        let growth = self.read.as_ref().and_then(|read| read.growth.as_ref());
        growth.map_or(0., |growth| growth.moments.len() as f32 - 1.)
    }

    fn show_moment(&mut self, moment: f32, cx: &mut Context<Self>) {
        let last = self.last_moment();
        // After the last commit comes what is on the disk.
        self.moment = (moment < last).then_some(moment.max(0.));
        self.follow_time();
        self.touched = Instant::now();
        cx.notify();
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        self.is_playing = !self.is_playing;
        if self.is_playing && self.moment.is_none() {
            self.show_moment(0., cx);
        }
        cx.notify();
    }

    fn letter(cx: &App) -> Pixels {
        px(LETTER * zoom(cx))
    }

    /// A place of the window in the garden.
    fn inside(&self, position: Point<Pixels>, cx: &App) -> (f32, f32) {
        let bounds = self.bounds.get();
        let letter = Self::letter(cx);
        let high = letter * LINE_HEIGHT * self.grid.rows as f32;
        let top = bounds.bottom() - high;
        (
            (position.x - bounds.left()) / letter + self.left(),
            (position.y - top) / letter,
        )
    }

    /// What is at the left edge. A small garden stands in the middle.
    fn left(&self) -> f32 {
        let wide = self.garden.as_ref().map_or(0., |(_, garden)| garden.width);
        self.scroll - (self.grid.columns as f32 - wide).max(0.) / 2.
    }

    fn most_scroll(&self) -> f32 {
        let wide = self.garden.as_ref().map_or(0., |(_, garden)| garden.width);
        (wide - self.grid.columns as f32).max(0.)
    }

    fn scroll_by(&mut self, by: f32, cx: &mut Context<Self>) {
        self.scroll_to = (self.scroll_to + by).clamp(0., self.most_scroll());
        self.touched = Instant::now();
        cx.notify();
    }

    fn on_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.touched = Instant::now();
        match self.held {
            Some(Held::Time) => return self.move_time(event.position, cx),
            Some(Held::Ground { x, from }) => {
                let by = (event.position.x - x) / Self::letter(cx);
                self.scroll_to = (from - by).clamp(0., self.most_scroll());
                self.scroll = self.scroll_to;
            }
            _ => {}
        }
        let (x, y) = self.inside(event.position, cx);
        let speed = self.hand.map_or(0., |hand| hand.speed);
        let by = self.hand.map_or(0., |hand| x - hand.x);
        // The next step turns this into a speed.
        self.hand = Some(Hand {
            x,
            y,
            speed: speed + by * 9.,
        });
        if !matches!(self.held, Some(Held::Plant { .. })) {
            let garden = self.garden.as_ref();
            self.pointed = garden.and_then(|(_, garden)| garden.plant_at(x, y));
        }
        cx.notify();
    }

    fn on_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (x, y) = self.inside(event.position, cx);
        let garden = self.garden.as_ref();
        self.pointed = garden.and_then(|(_, garden)| garden.plant_at(x, y));
        self.held = Some(match self.pointed {
            Some(index) => Held::Plant {
                index,
                from: event.position,
            },
            None => Held::Ground {
                x: event.position.x,
                from: self.scroll,
            },
        });
        self.touched = Instant::now();
        cx.notify();
    }

    fn on_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(Held::Plant { index, from }) = self.held.take() {
            let far = event.position - from;
            if f32::from(far.x).hypot(f32::from(far.y)) < CLICK {
                self.open(index, cx);
            }
        }
        self.touched = Instant::now();
        cx.notify();
    }

    fn open(&self, index: usize, cx: &mut Context<Self>) {
        let read = self.read.as_ref();
        if let Some(file) = read.and_then(|read| read.files.get(index)) {
            cx.emit(GardenEvent::Open(file.path.clone()));
        }
    }

    fn move_time(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let track = self.track.get();
        let part = (position.x - track.left()) / track.size.width.max(px(1.));
        self.is_playing = false;
        self.show_moment(part.clamp(0., 1.) * self.last_moment(), cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.read.as_ref().map_or(0, |read| read.files.len());
        if count == 0 || event.keystroke.modifiers.modified() {
            return;
        }
        // Arrows go from plant to plant, so that no mouse is needed.
        let next = match event.keystroke.key.as_str() {
            "right" => self.pointed.map_or(0, |at| (at + 1).min(count - 1)),
            "left" => self.pointed.map_or(0, |at| at.saturating_sub(1)),
            "home" => 0,
            "end" => count - 1,
            "space" => {
                cx.stop_propagation();
                return if self.last_moment() > 0. {
                    self.play(cx);
                };
            }
            "enter" => {
                cx.stop_propagation();
                if let Some(index) = self.pointed {
                    self.open(index, cx);
                }
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.pointed = Some(next);
        let place = self
            .garden
            .as_ref()
            .and_then(|(_, garden)| garden.top_of(next));
        if let Some((x, _)) = place {
            let middle = x - self.grid.columns as f32 / 2.;
            self.scroll_to = middle.clamp(0., self.most_scroll());
        }
        self.touched = Instant::now();
        cx.notify();
    }

    /// Draws the next moment soon, as long as someone draws this one.
    fn tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.ticking || !window.is_window_active() {
            return;
        }
        let is_restless = self.is_playing || self.touched.elapsed() < RESTLESS;
        if cx.reduce_motion() && !is_restless {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            let pause = if is_restless { QUICK } else { CALM };
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, |this, cx| {
                this.ticking = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// What happened since the last picture.
    fn step(&mut self, cx: &App) {
        let passed = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();
        if self.is_playing {
            let last = self.last_moment();
            let next = self.moment.unwrap_or(last) + passed * last / PLAY;
            self.moment = (next < last).then_some(next);
            self.is_playing = self.moment.is_some();
            self.follow_time();
            self.touched = Instant::now();
        }
        let is_calm = cx.reduce_motion();
        let part = if is_calm { 1. } else { (passed * 9.).min(1.) };
        self.scroll_to = self.scroll_to.clamp(0., self.most_scroll());
        self.scroll += (self.scroll_to - self.scroll) * part;
        let held = match self.held {
            Some(Held::Plant { index, .. }) => Some(index),
            _ => None,
        };
        let Some((_, garden)) = &mut self.garden else {
            return;
        };
        if is_calm {
            garden.finish();
        } else {
            garden.step(passed, self.hand, held);
        }
        if let Some(hand) = &mut self.hand {
            hand.speed *= 1. - (passed * 12.).min(1.);
        }
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        self.bounds.set(bounds);
        let letter = Self::letter(cx);
        let columns = (bounds.size.width / letter).ceil() as usize;
        let rows = (bounds.size.height / (letter * LINE_HEIGHT)).ceil() as usize;
        if (self.grid.columns, self.grid.rows) != (columns, rows) {
            self.grid = Grid::new(columns, rows, LINE_HEIGHT);
        }
        if self.garden.as_ref().is_none_or(|(made, _)| *made != rows) {
            let old = self.garden.take();
            self.plant(rows, None);
            // The same files, only with another height.
            if let (Some((_, old)), Some((_, garden))) = (old, &mut self.garden) {
                garden.take_all_over(&old);
            }
        }
        self.step(cx);
        let left = self.left();
        let Some((_, garden)) = &self.garden else {
            return;
        };
        garden.draw(&mut self.grid, left, self.pointed);
        paint_grid(&self.grid, bounds, letter, look(cx), window);
    }

    fn render_head(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = look(cx).clone();
        let read = self.read.as_ref()?;
        let lines = read.files.iter().map(|file| file.seed.lines).sum();
        let mut about = vec![
            plural(read.count, "{count} file", "{count} files", &[]),
            plural(lines, "{count} line", "{count} lines", &[]),
        ];
        let hidden = read.count - read.files.len();
        if hidden > 0 {
            about.push(plural(
                hidden,
                "{count} short file has no room here",
                "{count} short files have no room here",
                &[],
            ));
        }
        let name = self.root.file_name().unwrap_or_default().to_string_lossy();
        Some(
            row()
                .absolute()
                .top(u(18.))
                .left(u(22.))
                .right(u(22.))
                .gap(u(14.))
                .child(text(name.into_owned(), 15., look.fg).font_weight(medium()))
                .child(text(about.join(" · "), 12.5, look.muted))
                .child(div().flex_1())
                .child(text(
                    t("Pull at a plant, or click it to open its file"),
                    12.,
                    look.muted,
                )),
        )
    }

    /// The name of the plant under the pointer, above it.
    fn render_card(&self, cx: &App) -> Option<Div> {
        let look = look(cx);
        let read = self.read.as_ref()?;
        let index = self.pointed?;
        let file = read.files.get(index)?;
        let (_, garden) = self.garden.as_ref()?;
        let (x, y) = garden.top_of(index)?;
        let letter = f32::from(Self::letter(cx));
        let bounds = self.bounds.get();
        let high = self.grid.rows as f32 * LINE_HEIGHT * letter;
        let above = f32::from(bounds.size.height) - high;
        let left = (x - self.left()) * letter;
        let top = (above + y * letter - 66. * zoom(cx)).max(48. * zoom(cx));
        let lines = match (self.moment, &read.growth) {
            (Some(moment), Some(growth)) => growth.lines(index, moment as usize),
            _ => file.seed.lines,
        };
        let mut about = vec![plural(lines, "{count} line", "{count} lines", &[])];
        if file.seed.tests > 0 {
            about.push(plural(
                file.seed.tests,
                "{count} test",
                "{count} tests",
                &[],
            ));
        }
        if file.seed.todos > 0 {
            about.push(plural(
                file.seed.todos,
                "{count} thing to do",
                "{count} things to do",
                &[],
            ));
        }
        if file.seed.is_fresh {
            about.push(t("Not committed yet").to_owned());
        }
        let wide = 260. * zoom(cx);
        let most = f32::from(bounds.size.width) - wide - 12.;
        Some(
            div()
                .absolute()
                .left(px((left - wide / 2.).clamp(12., most.max(12.))))
                .top(px(top))
                .w(px(wide))
                .flex()
                .justify_center()
                .child(
                    column()
                        .max_w_full()
                        .px(u(12.))
                        .py(u(8.))
                        .gap(u(3.))
                        .rounded(u(9.))
                        .border_1()
                        .border_color(c(look.edge))
                        .bg(look.floating())
                        .shadow_md()
                        .child(
                            row()
                                .gap(u(7.))
                                .child(file_icon(&file.name, 14., cx))
                                .child(
                                    text(file.name.clone(), 13., look.fg)
                                        .font_weight(medium())
                                        .min_w_0()
                                        .truncate(),
                                ),
                        )
                        .child(text(about.join(" · "), 11.5, look.muted).truncate()),
                ),
        )
    }

    /// The line through the commits.
    fn render_time(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = look(cx).clone();
        let growth = self.read.as_ref()?.growth.as_ref()?;
        let last = self.last_moment();
        let part = self.moment.map_or(1., |moment| moment / last);
        let (day, words) = match self.moment {
            None => (t("Today").to_owned(), String::new()),
            Some(moment) => {
                let moment = growth.moments.get(moment as usize)?;
                (day(time(moment.when)), moment.subject.clone())
            }
        };
        let (sign, about) = match self.is_playing {
            true => ("pause", t("Pause")),
            false => ("play", t("Let it grow")),
        };
        let track = self.track.clone();
        let line = div()
            .id("time")
            .relative()
            .flex_1()
            .h(u(24.))
            .cursor_pointer()
            .role(Role::Slider)
            .aria_label(t("Commits"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.held = Some(Held::Time);
                    this.move_time(event.position, cx);
                }),
            )
            .child(
                canvas(move |bounds, _, _| track.set(bounds), |_, (), _, _| ())
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(u(10.))
                    .w_full()
                    .h(u(4.))
                    .rounded_full()
                    .bg(c(look.edge)),
            )
            .child(
                div()
                    .absolute()
                    .top(u(10.))
                    .w(relative(part))
                    .h(u(4.))
                    .rounded_full()
                    .bg(c(look.accent)),
            )
            .child(
                div()
                    .absolute()
                    .top(u(5.))
                    .left(relative(part))
                    .ml(u(-7.))
                    .size(u(14.))
                    .rounded_full()
                    .bg(c(look.accent)),
            );
        Some(
            row()
                .flex_none()
                .px(u(18.))
                .py(u(9.))
                .gap(u(14.))
                .border_t_1()
                .border_color(c(look.edge))
                .child(
                    icon_button("play", sign, about, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.play(cx))),
                )
                .child(line)
                .child(
                    row()
                        .w(u(330.))
                        .flex_none()
                        .gap(u(10.))
                        .child(text(day, 12.5, look.fg).flex_none())
                        .child(text(words, 12., look.muted).min_w_0().truncate()),
                ),
        )
    }
}

impl Render for GardenPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tick(window, cx);
        let look = look(cx).clone();
        let page = column().size_full().track_focus(&self.focus);
        let note = |words: &str| {
            div()
                .p(u(22.))
                .child(paragraph(words.to_owned(), 13., look.muted))
        };
        match &self.read {
            None => return page.child(note(t("Planting the garden"))),
            Some(read) if read.files.is_empty() => {
                return page.child(note(t(
                    "Nothing grows here yet. Every file that you write becomes a plant.",
                )));
            }
            _ => {}
        }
        let this = cx.entity();
        let picture = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    this.update(cx, |this, cx| this.paint(bounds, window, cx));
                });
            },
        )
        .size_full();
        let is_pointed = self.pointed.is_some();
        page.on_key_down(cx.listener(Self::on_key))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_up))
            .child(
                div()
                    .id("garden")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(is_pointed, |garden| garden.cursor_pointer())
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                        let by = event.delta.pixel_delta(px(60.));
                        let by = if by.x.abs() > by.y.abs() { by.x } else { by.y };
                        this.scroll_by(-(by / Self::letter(cx)), cx);
                    }))
                    .child(picture)
                    .children(self.render_head(cx))
                    .children(self.render_card(cx)),
            )
            .children(self.render_time(cx))
    }
}
