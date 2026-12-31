//! The search over everything: files, commands, lines and themes.

use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use clover_debug::running::Running;
use clover_language::lsp_types::Position;
use clover_libraries::recipe::{self, Recipe};
use clover_settings::commands::Command;
use clover_settings::themes;
use clover_snippets::Snippet;
use clover_words::{plural, t};
use clover_workspace::history::Gone;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::fuzzy;
use crate::history_panel::{clock, day};
use crate::library_page;
use crate::look::{c, look, u};
use crate::outline::{self, Symbol};
use crate::preferences::{self, shortcut};
use crate::settings_view::Setting;
use crate::spoken::{announced, is_on};
use crate::widgets::{column, file_icon, icon, row, text};
use crate::workbench::tasks::{Entry, Which};

/// How many files are drawn at most. More letters find the others.
const SHOWN: usize = 200;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Mode {
    Everything,
    Files,
    Line,
    /// Those in the open file.
    Names,
    ProjectNames,
    Themes,
    /// The other file for a comparison with this one.
    Compare(PathBuf),
    /// Those to insert, or to put around the chosen lines.
    Snippets(Vec<Snippet>, bool),
    /// Those to run, or to change.
    Tasks(Vec<Entry>, bool),
    /// Those that run on this computer.
    Programs(Vec<Running>),
    /// Files that were deleted, with their folder.
    Gone(Vec<Gone>, PathBuf),
    /// What was copied, the last first.
    Copies(Vec<String>),
}

/// Where to look for names.
pub enum Scope {
    File,
    /// All that are like this one.
    Project(String),
}

pub type Finder = Rc<dyn Fn(Scope, &mut App) -> Task<Vec<Symbol>>>;

#[derive(Clone)]
enum Item {
    /// The path and how it is shown.
    File(PathBuf, String),
    Command(Command),
    Line(u32, u32),
    Name(Symbol),
    Theme(&'static themes::Theme),
    Snippet(Snippet),
    Task(Entry),
    Program(Running),
    Gone(Gone, String),
    Copy(String),
    Library(&'static Recipe),
    Setting(Setting),
    /// A file that isn't in the list.
    Elsewhere,
}

/// The search closes with each of them.
pub enum PaletteEvent {
    Close,
    Run(Command),
    Open(PathBuf),
    GoTo(u32, u32),
    Show(PathBuf, Position),
    /// The file that was given, and the chosen one.
    Compare(PathBuf, PathBuf),
    CompareElsewhere(PathBuf),
    /// Whether it goes around lines.
    Insert(Snippet, bool),
    /// Whether someone wants to change it.
    Task(Which, bool),
    /// The debugger should look into it.
    Join(Running),
    BringBack(Gone),
    Paste(String),
    Library(&'static Recipe),
    Setting(Setting),
}

pub struct Palette {
    mode: Mode,
    input: Entity<InputState>,
    files: Arc<Vec<(PathBuf, String)>>,
    /// Those that can be used now.
    commands: Vec<Command>,
    settings: Vec<Setting>,
    finder: Finder,
    /// The names in the open file, once someone wants one of them.
    here: Option<Vec<Symbol>>,
    looking_here: Option<Task<()>>,
    /// The names in the project like `asked`.
    found: Vec<Symbol>,
    asked: String,
    asking: Option<Task<()>>,
    items: Vec<Item>,
    chosen: usize,
    scroll: UniformListScrollHandle,
    /// The theme before trying others.
    before: clover_settings::Settings,
    _events: Subscription,
}

impl EventEmitter<PaletteEvent> for Palette {}

/// "12" or "12:5".
fn read_line(text: &str) -> Option<(u32, u32)> {
    let text = text.trim().trim_start_matches(':');
    let (line, column) = text.split_once([':', ',']).unwrap_or((text, "1"));
    let line = line.trim().parse().ok()?;
    Some((line, column.trim().parse().unwrap_or(1)))
}

impl Item {
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Item::File(path, _), Item::File(other, _)) => path == other,
            (Item::Command(command), Item::Command(other)) => command == other,
            (Item::Name(symbol), Item::Name(other)) => symbol == other,
            (Item::Library(library), Item::Library(other)) => library.id == other.id,
            _ => false,
        }
    }

    fn score(&self, query: &str) -> Option<i32> {
        match self {
            Item::File(_, name) => fuzzy::score(query, name),
            Item::Command(command) => command_score(query, *command),
            Item::Name(symbol) => fuzzy::score(query, &symbol.name),
            Item::Library(library) => library_score(query, library),
            Item::Setting(setting) => setting_score(query, &setting.name, setting.english),
            _ => None,
        }
    }
}

/// Commands are found in the language of the app and in English, because help on
/// the internet often names them in English.
fn command_score(query: &str, command: Command) -> Option<i32> {
    let score = |name: &str| fuzzy::score(query, name);
    // The menu calls it so until someone did.
    let other = (command == Command::GitHubPanel).then_some("Sign in to GitHub");
    let other = other.and_then(|name| score(t(name)).max(score(name)));
    score(command.label())
        .max(score(command.english()))
        .max(other)
}

/// Someone may know its name, its header or only what it is about, such as "physics". A
/// part of a word would find libraries that nobody thought of.
fn library_score(query: &str, library: &Recipe) -> Option<i32> {
    let wanted = query.trim().to_lowercase();
    if wanted.chars().count() < 2 {
        return None;
    }
    let headers = library.headers.iter().map(String::as_str);
    let words = headers.chain(library.words.iter().map(String::as_str));
    let is_about = words
        .chain([library.id.as_str()])
        .any(|word| word.to_lowercase().starts_with(&wanted));
    let is_named = library.name.to_lowercase().contains(&wanted);
    let name = fuzzy::score(query, &library.name).filter(|_| is_named);
    name.or_else(|| is_about.then_some(0))
}

/// Settings have long names in which any letters can be found, so whole parts of words
/// count here.
fn setting_score(query: &str, name: &str, english: &str) -> Option<i32> {
    let query = query.to_lowercase();
    let score = |name: &str| {
        let lower = name.to_lowercase();
        let words = || query.split_whitespace();
        if !words().all(|word| lower.contains(word)) {
            return None;
        }
        // The words may come in any order.
        fuzzy::score(&query, name).or_else(|| {
            let scores = words().filter_map(|word| fuzzy::score(word, name));
            scores.min()
        })
    };
    score(name).max(score(english))
}

/// Starts with the group whose first item fits best. Groups stay together, so that
/// people see at once what they can choose.
fn best_first(query: &str, mut groups: [Vec<Item>; 5]) -> Vec<Item> {
    groups.sort_by_cached_key(|group| {
        std::cmp::Reverse(group.first().and_then(|item| item.score(query)))
    });
    groups.into_iter().flatten().collect()
}

impl Palette {
    /// `files` come with the names to show, the recent ones first.
    pub fn new(
        mode: Mode,
        files: Arc<Vec<(PathBuf, String)>>,
        commands: Vec<Command>,
        settings: Vec<Setting>,
        finder: Finder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hint = match mode {
            Mode::Everything => t("Search files, commands and names, or :12 for a line"),
            Mode::Names => t("Go to a function, type or heading in this file"),
            Mode::ProjectNames => t("Go to a function, type or variable in the project"),
            Mode::Files => t("Go to file"),
            Mode::Line => t("Line, or line:column"),
            Mode::Themes => t("Choose a theme"),
            Mode::Compare(_) => t("Compare with"),
            Mode::Snippets(_, false) => t("Insert a snippet"),
            Mode::Snippets(_, true) => t("Surround with"),
            Mode::Tasks(_, false) => t("Run a task"),
            Mode::Tasks(_, true) => t("Change a task"),
            Mode::Programs(_) => t("Debug a program that already runs"),
            Mode::Gone(..) => t("Bring back a deleted file"),
            Mode::Copies(_) => t("Paste something that you copied earlier"),
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let events = cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
            InputEvent::Change => {
                this.chosen = 0;
                this.find(cx);
                this.scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            InputEvent::PressEnter { .. } => this.choose(this.chosen, cx),
            _ => {}
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let before = preferences::settings(cx).clone();
        let mut this = Self {
            mode,
            input,
            files,
            commands,
            settings,
            finder,
            here: None,
            looking_here: None,
            found: Vec::new(),
            asked: String::new(),
            asking: None,
            items: Vec::new(),
            chosen: 0,
            scroll: UniformListScrollHandle::new(),
            before,
            _events: events,
        };
        this.find(cx);
        if this.mode == Mode::Themes {
            let now = &look(cx).palette;
            let at = this
                .items
                .iter()
                .position(|item| matches!(item, Item::Theme(theme) if theme.palette.bg == now.bg));
            this.chosen = at.unwrap_or(0);
        }
        this
    }

    fn look_here(&mut self, cx: &mut Context<Self>) {
        if self.looking_here.is_some() {
            return;
        }
        let names = (self.finder)(Scope::File, cx);
        self.looking_here = Some(cx.spawn(async move |this, cx| {
            let names = names.await;
            let _ = this.update(cx, |this, cx| {
                this.here = Some(names);
                this.find(cx);
            });
        }));
    }

    fn look_in_project(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.asked == query {
            return;
        }
        self.asked = query.to_owned();
        if query.is_empty() {
            (self.asking, self.found) = (None, Vec::new());
            return;
        }
        let names = (self.finder)(Scope::Project(self.asked.clone()), cx);
        self.asking = Some(cx.spawn(async move |this, cx| {
            let names = names.await;
            let _ = this.update(cx, |this, cx| {
                (this.found, this.asking) = (names, None);
                let chosen = this.items.get(this.chosen).cloned();
                this.find(cx);
                // Someone may already be on the way to another line.
                if let Some(chosen) = chosen.filter(|_| this.chosen > 0) {
                    let at = this.items.iter().position(|item| item.is_same(&chosen));
                    this.chosen = at.unwrap_or(0);
                }
            });
        }));
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_string();
        let first = query.chars().next();
        let is_everything = self.mode == Mode::Everything;
        if self.mode == Mode::Names || (is_everything && first == Some('@')) {
            self.look_here(cx);
        }
        // One letter would find nearly everything.
        let is_word = first.is_some_and(|first| !":>@#".contains(first)) && query.len() > 1;
        if self.mode == Mode::ProjectNames || (is_everything && is_word) {
            self.look_in_project(query.trim(), cx);
        } else if is_everything {
            let wanted = query.strip_prefix('#').unwrap_or_default();
            self.look_in_project(wanted.trim(), cx);
        }
        let here = |query: &str| {
            let names = self.here.iter().flatten();
            fuzzy::sort(query, names, |symbol| &symbol.name)
                .into_iter()
                .map(|symbol| Item::Name(symbol.clone()))
        };
        // While the next answer is on its way, the last one shows what still fits.
        let in_project = |query: &str, most: usize| {
            fuzzy::sort(query, self.found.iter(), |symbol| &symbol.name)
                .into_iter()
                .take(most)
                .map(|symbol| Item::Name(symbol.clone()))
        };
        let commands = |query: &str| {
            let all = self
                .commands
                .iter()
                .copied()
                .filter(|&command| command != Command::Palette);
            fuzzy::sort_by(all, |&command| command_score(query, command))
                .into_iter()
                .map(Item::Command)
        };
        let files = |query: &str, most: usize| {
            fuzzy::sort(query, self.files.iter(), |(_, name)| name)
                .into_iter()
                .take(most)
                .map(|(path, name)| Item::File(path.clone(), name.clone()))
        };
        let line = |query: &str| read_line(query).map(|(line, column)| Item::Line(line, column));
        self.items = match &self.mode {
            Mode::Line => line(&query).into_iter().collect(),
            Mode::Names => here(query.trim()).collect(),
            Mode::ProjectNames => in_project(query.trim(), SHOWN).collect(),
            Mode::Files => files(&query, SHOWN).collect(),
            Mode::Compare(_) => files(&query, SHOWN).chain([Item::Elsewhere]).collect(),
            Mode::Snippets(all, _) => {
                let name =
                    |snippet: &&Snippet| format!("{} {}", snippet.words.join(" "), snippet.name);
                let named: Vec<_> = all
                    .iter()
                    .map(|snippet| (name(&snippet), snippet))
                    .collect();
                fuzzy::sort(query.trim(), named.iter(), |(name, _)| name)
                    .into_iter()
                    .map(|(_, snippet)| Item::Snippet((*snippet).clone()))
                    .collect()
            }
            Mode::Tasks(all, _) => fuzzy::sort(query.trim(), all.iter(), |entry| entry.name())
                .into_iter()
                .cloned()
                .map(Item::Task)
                .collect(),
            Mode::Programs(all) => {
                let query = query.trim();
                // Some people know its number.
                let number = all
                    .iter()
                    .filter(|program| program.number.to_string() == query);
                let named = fuzzy::sort(query, all.iter(), |program| &program.name);
                let all = number.chain(named).cloned();
                all.map(Item::Program).collect()
            }
            Mode::Gone(all, folder) => {
                let name = |gone: &Gone| {
                    let path = gone.file.strip_prefix(folder).unwrap_or(&gone.file);
                    path.display().to_string()
                };
                let named: Vec<_> = all.iter().map(|gone| (name(gone), gone)).collect();
                fuzzy::sort(query.trim(), named.iter(), |(name, _)| name)
                    .into_iter()
                    .map(|(name, gone)| Item::Gone((*gone).clone(), name.clone()))
                    .collect()
            }
            Mode::Copies(all) => {
                let found = fuzzy::sort(query.trim(), all.iter(), |words| words.as_str());
                found.into_iter().cloned().map(Item::Copy).collect()
            }
            Mode::Themes => fuzzy::sort(&query, themes::all().iter(), |theme| &theme.name)
                .into_iter()
                .map(Item::Theme)
                .collect(),
            Mode::Everything => match first {
                Some(':') => line(&query).into_iter().collect(),
                Some('@') => here(query[1..].trim()).collect(),
                Some('#') => in_project(query[1..].trim(), SHOWN).collect(),
                Some('>') => commands(&query[1..]).collect(),
                None => files("", 6).chain(commands("")).collect(),
                Some(_) => {
                    let files = files(&query, SHOWN).collect();
                    let commands = commands(&query).collect();
                    let names = in_project(query.trim(), SHOWN).collect();
                    let settings = fuzzy::sort_by(self.settings.iter(), |setting| {
                        setting_score(&query, &setting.name, setting.english)
                    });
                    let settings = settings.into_iter().cloned().map(Item::Setting).collect();
                    let libraries = recipe::all().iter();
                    let libraries =
                        fuzzy::sort_by(libraries, |library| library_score(&query, library));
                    let libraries = libraries.into_iter().map(Item::Library).collect();
                    best_first(&query, [files, commands, names, settings, libraries])
                }
            },
        };
        cx.notify();
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(index).cloned() else {
            return;
        };
        if let Item::Theme(_) = item {
            self.before = preferences::settings(cx).clone();
        }
        match item {
            Item::File(path, _) => cx.emit(match &self.mode {
                Mode::Compare(file) => PaletteEvent::Compare(file.clone(), path),
                _ => PaletteEvent::Open(path),
            }),
            Item::Elsewhere => {
                if let Mode::Compare(file) = &self.mode {
                    cx.emit(PaletteEvent::CompareElsewhere(file.clone()));
                }
            }
            Item::Command(command) => cx.emit(PaletteEvent::Run(command)),
            Item::Line(line, column) => cx.emit(PaletteEvent::GoTo(line, column)),
            Item::Name(symbol) => cx.emit(PaletteEvent::Show(symbol.path, symbol.place)),
            Item::Snippet(snippet) => {
                let is_around = matches!(self.mode, Mode::Snippets(_, true));
                cx.emit(PaletteEvent::Insert(snippet, is_around));
            }
            Item::Task(entry) => {
                let is_change = matches!(self.mode, Mode::Tasks(_, true));
                cx.emit(PaletteEvent::Task(entry.which, is_change));
            }
            Item::Program(program) => cx.emit(PaletteEvent::Join(program)),
            Item::Gone(gone, _) => cx.emit(PaletteEvent::BringBack(gone)),
            Item::Copy(words) => cx.emit(PaletteEvent::Paste(words)),
            Item::Library(library) => cx.emit(PaletteEvent::Library(library)),
            Item::Setting(setting) => cx.emit(PaletteEvent::Setting(setting)),
            Item::Theme(theme) => {
                preferences::choose_theme(theme, cx);
                cx.emit(PaletteEvent::Close);
            }
        }
    }

    fn go(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.items.len() as isize;
        if count == 0 {
            return;
        }
        self.chosen = (self.chosen as isize + by).rem_euclid(count) as usize;
        self.scroll
            .scroll_to_item(self.chosen, ScrollStrategy::Center);
        // Themes show at once while you go through them.
        if let Some(Item::Theme(theme)) = self.items.get(self.chosen) {
            preferences::choose_theme(theme, cx);
        }
        cx.notify();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.mode == Mode::Themes {
            let before = self.before.appearance.clone();
            preferences::change(cx, |settings| settings.appearance = before);
        }
        cx.emit(PaletteEvent::Close);
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => self.cancel(cx),
            "down" => self.go(1, cx),
            "up" => self.go(-1, cx),
            "pagedown" => self.go(8, cx),
            "pageup" => self.go(-8, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Its sign, its name and what stands behind it.
    fn parts_of(&self, item: &Item, cx: &App) -> (AnyElement, String, Option<String>) {
        let look = look(cx).clone();
        match item {
            Item::File(_, name) => {
                let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
                (
                    file_icon(file, 15., cx),
                    file.to_owned(),
                    Some(folder.to_owned()),
                )
            }
            Item::Command(command) => (
                icon("command", 14., look.muted).into_any_element(),
                command.label().to_owned(),
                shortcut(*command, cx),
            ),
            Item::Line(line, _) => (
                icon("arrow-right", 14., look.muted).into_any_element(),
                t!("Go to line {line}", line),
                None,
            ),
            Item::Name(symbol) => (
                outline::sign(symbol.kind, cx).into_any_element(),
                symbol.name.clone(),
                Some(symbol.detail.clone()),
            ),
            Item::Elsewhere => (
                icon("folder-open", 14., look.muted).into_any_element(),
                t("Another file on this computer…").to_owned(),
                None,
            ),
            Item::Snippet(snippet) => (
                icon("file-braces", 14., look.muted).into_any_element(),
                snippet.name.clone(),
                Some(snippet.words.join(", ")),
            ),
            Item::Task(entry) => {
                let sign = match entry.which {
                    Which::New => "plus",
                    _ => "square-terminal",
                };
                (
                    icon(sign, 14., look.muted).into_any_element(),
                    entry.name().to_owned(),
                    Some(entry.detail.clone()),
                )
            }
            Item::Program(program) => (
                icon("app-window", 14., look.muted).into_any_element(),
                program.name.clone(),
                Some(program.detail()),
            ),
            Item::Gone(gone, name) => (
                file_icon(name, 14., cx).into_any_element(),
                name.clone(),
                Some(format!(
                    "{}, {}",
                    day(gone.version.when),
                    clock(gone.version.when)
                )),
            ),
            Item::Copy(words) => {
                let lines = words.lines().filter(|line| !line.trim().is_empty());
                let first = lines.clone().next().unwrap_or_default().trim();
                let count = lines.count();
                (
                    icon("clipboard", 14., look.muted).into_any_element(),
                    first.chars().take(120).collect(),
                    (count > 1).then(|| plural(count, "{count} line", "{count} lines", &[])),
                )
            }
            Item::Setting(setting) => (
                icon("settings", 14., look.muted).into_any_element(),
                setting.name.to_string(),
                Some(format!("{} · {}", t("Settings"), setting.page)),
            ),
            Item::Library(library) => (
                library_page::emblem(library, 18., cx).into_any_element(),
                library.name.clone(),
                Some(t("Library").to_owned()),
            ),
            Item::Theme(theme) => {
                let p = &theme.palette;
                let colors = [p.bg, p.accent, p.keyword, p.string]
                    .map(|color| div().w(u(9.)).h(u(16.)).bg(c(color)));
                (
                    row()
                        .rounded(u(4.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(c(look.line))
                        .children(colors)
                        .into_any_element(),
                    theme.name.clone(),
                    Some(if theme.dark { t("Dark") } else { t("Light") }.to_owned()),
                )
            }
        }
    }

    fn render_item(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let chosen = index == self.chosen;
        let (sign, name, detail) = self.parts_of(&self.items[index], cx);
        let hover = c(look.hover);
        div()
            .id(("item", index))
            .w_full()
            .h(u(34.))
            .px(u(8.))
            .child(
                row()
                    .size_full()
                    .px(u(10.))
                    .gap(u(10.))
                    .rounded(u(8.))
                    .when(chosen, |row| row.bg(c(look.pick)))
                    .when(!chosen, |row| row.hover(move |style| style.bg(hover)))
                    .child(sign)
                    .child(text(name.clone(), 13.5, look.fg))
                    .child(div().flex_1())
                    .children(detail.map(|detail| text(detail, 12., look.hint))),
            )
            .role(Role::ListBoxOption)
            .aria_label(name)
            .aria_selected(chosen)
            .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx)))
            .into_any_element()
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let count = self.items.len();
        let list = uniform_list(
            "items",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|index| this.render_item(index, cx)).collect()
            }),
        )
        .track_scroll(&self.scroll)
        .h(u(34. * count.min(11) as f32));
        let is_looking =
            self.asking.is_some() || (self.here.is_none() && self.looking_here.is_some());
        let nothing = match (&self.mode, self.input.read(cx).value().is_empty()) {
            (Mode::Line, _) => t("Write the number of a line"),
            _ if is_looking => t("Looking"),
            (Mode::ProjectNames, true) => t("Write a part of the name"),
            (Mode::Names, true) => t("There are no names in this file"),
            (_, true) => t("Nothing here yet"),
            _ => t("Nothing found"),
        };
        let chosen = match self.items.get(self.chosen) {
            Some(item) if is_on() => {
                let (_, name, detail) = self.parts_of(item, cx);
                let words: Vec<_> = [Some(name), detail]
                    .into_iter()
                    .flatten()
                    .filter(|words| !words.is_empty())
                    .collect();
                words.join(", ")
            }
            _ => nothing.to_owned(),
        };
        // A click beside it closes it.
        div()
            .id("palette-back")
            .absolute()
            .size_full()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.cancel(cx)),
            )
            .on_key_down(cx.listener(Self::on_key))
            .child(
                column()
                    .id("palette")
                    .occlude()
                    .mt(u(52.))
                    .w(u(600.))
                    .max_w(relative(0.94))
                    .rounded(u(14.))
                    .overflow_hidden()
                    .bg(look.floating())
                    .border_1()
                    .border_color(c(look.line))
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        row()
                            .h(u(46.))
                            .px(u(16.))
                            .gap(u(8.))
                            .border_b_1()
                            .border_color(c(look.edge))
                            .child(icon("search", 16., look.muted))
                            .child(
                                Input::new(&self.input)
                                    .appearance(false)
                                    .flex_1()
                                    .text_size(u(14.5)),
                            ),
                    )
                    .children(announced("palette-chosen", chosen))
                    .child(div().py(u(7.)).child(if count > 0 {
                        list.into_any_element()
                    } else {
                        row()
                            .h(u(40.))
                            .px(u(18.))
                            .child(text(nothing, 13., look.muted))
                            .into_any_element()
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn reads_places() {
        assert_eq!(read_line(":12"), Some((12, 1)));
        assert_eq!(read_line("12:5"), Some((12, 5)));
        assert_eq!(read_line("12:"), Some((12, 1)));
        assert_eq!(read_line("a"), None);
    }

    #[test]
    fn finds_the_sign_in() {
        assert!(command_score("sign in", Command::GitHubPanel).is_some());
        assert!(command_score("github", Command::GitHubPanel).is_some());
        assert!(command_score("sign in", Command::Commit).is_none());
    }

    #[test]
    fn finds_settings_by_whole_words() {
        let score = |query| setting_score(query, "Retours à la ligne", "Wrap long lines");
        assert!(score("wrap").is_some());
        assert!(score("long wrap").is_some());
        assert!(score("LIGNE").is_some());
        // Letters that are only somewhere in it.
        assert!(score("wpl").is_none());
        assert!(score("wrap cells").is_none());
    }

    #[test]
    fn puts_what_fits_best_first() {
        let file = Item::File("/a/src/buoy.cpp".into(), "src/buoy.cpp".to_owned());
        let name = Item::Name(Symbol {
            name: "Boat".to_owned(),
            detail: String::new(),
            kind: clover_language::outline::Kind::Type,
            depth: 0,
            path: "/a/src/boat.h".into(),
            place: Position::default(),
            end: None,
        });
        let command = Item::Command(Command::BreakpointOptions);
        let groups = || {
            [
                vec![file.clone()],
                vec![command.clone()],
                vec![name.clone()],
                Vec::new(),
                Vec::new(),
            ]
        };
        let first = |query: &str| best_first(query, groups()).remove(0);
        assert!(first("boat").is_same(&name));
        assert!(first("buoy").is_same(&file));
        assert!(first("breakpoint").is_same(&command));
    }

    #[test]
    fn finds_libraries_by_what_people_know_of_them() {
        let find = |query: &str| {
            let all = recipe::all().iter();
            let found = fuzzy::sort_by(all, |library| library_score(query, library));
            let ids: Vec<_> = found.iter().map(|library| library.id.as_str()).collect();
            ids.join(" ")
        };
        // The one with exactly this name comes first.
        assert_eq!(find("raylib"), "raylib raylib-cpp rlimgui");
        assert_eq!(find("lua.h"), "lua");
        assert_eq!(find("yaml"), "yaml-cpp");
        assert_eq!(find("physics"), "jolt box2d chipmunk");
        assert_eq!((find("a"), find("main")), (String::new(), String::new()));
    }
}
