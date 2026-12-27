//! The search over everything: files, commands, lines and themes.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use clover_settings::commands::Command;
use clover_settings::themes;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::fuzzy;
use crate::look::{c, look, u};
use crate::preferences::{self, shortcut};
use crate::widgets::{column, file_icon, icon, row, text};

/// How many files are drawn at most. More letters find the others.
const SHOWN: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Everything,
    Files,
    Line,
    Themes,
}

#[derive(Clone)]
enum Item {
    /// The path and how it is shown.
    File(PathBuf, String),
    Command(Command),
    Line(u32, u32),
    Theme(&'static themes::Theme),
}

/// The search closes with each of them.
pub enum PaletteEvent {
    Close,
    Run(Command),
    Open(PathBuf),
    GoTo(u32, u32),
}

pub struct Palette {
    mode: Mode,
    input: Entity<InputState>,
    files: Arc<Vec<(PathBuf, String)>>,
    items: Vec<Item>,
    chosen: usize,
    scroll: UniformListScrollHandle,
    /// The theme before trying others.
    before: clover_settings::Settings,
    _events: Subscription,
}

impl EventEmitter<PaletteEvent> for Palette {}

/// Commands whose feature isn't in this version yet.
pub fn is_available(command: Command) -> bool {
    !matches!(
        command,
        Command::Format | Command::Rename | Command::GoToDefinition | Command::FindReferences
    )
}

/// "12" or "12:5".
fn read_line(text: &str) -> Option<(u32, u32)> {
    let text = text.trim().trim_start_matches(':');
    let (line, column) = text.split_once([':', ',']).unwrap_or((text, "1"));
    let line = line.trim().parse().ok()?;
    Some((line, column.trim().parse().unwrap_or(1)))
}

impl Palette {
    /// `files` come with the names to show, the recent ones first.
    pub fn new(
        mode: Mode,
        files: Arc<Vec<(PathBuf, String)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hint = match mode {
            Mode::Everything => "Search files and commands, or :12 for a line",
            Mode::Files => "Go to file",
            Mode::Line => "Line, or line:column",
            Mode::Themes => "Choose a theme",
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
            items: Vec::new(),
            chosen: 0,
            scroll: UniformListScrollHandle::new(),
            before,
            _events: events,
        };
        this.find(cx);
        if mode == Mode::Themes {
            let now = &look(cx).palette;
            let at = this
                .items
                .iter()
                .position(|item| matches!(item, Item::Theme(theme) if theme.palette.bg == now.bg));
            this.chosen = at.unwrap_or(0);
        }
        this
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_string();
        let commands = |query: &str| {
            let all = Command::ALL
                .iter()
                .copied()
                .filter(|&command| is_available(command) && command != Command::Palette);
            fuzzy::sort(query, all, |command| command.label())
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
        self.items = match self.mode {
            Mode::Line => line(&query).into_iter().collect(),
            Mode::Files => files(&query, SHOWN).collect(),
            Mode::Themes => fuzzy::sort(&query, themes::all().iter(), |theme| &theme.name)
                .into_iter()
                .map(Item::Theme)
                .collect(),
            Mode::Everything => match query.chars().next() {
                Some(':') => line(&query).into_iter().collect(),
                Some('>') => commands(&query[1..]).collect(),
                None => files("", 6).chain(commands("")).collect(),
                Some(_) => {
                    let mut files: Vec<_> = files(&query, SHOWN).collect();
                    let commands: Vec<_> = commands(&query).collect();
                    let best = |item: Option<&Item>| match item {
                        Some(Item::File(_, name)) => fuzzy::score(&query, name),
                        Some(Item::Command(command)) => fuzzy::score(&query, command.label()),
                        _ => None,
                    };
                    if best(commands.first()) > best(files.first()) {
                        commands.into_iter().chain(files).collect()
                    } else {
                        files.extend(commands);
                        files
                    }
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
            Item::File(path, _) => cx.emit(PaletteEvent::Open(path)),
            Item::Command(command) => cx.emit(PaletteEvent::Run(command)),
            Item::Line(line, column) => cx.emit(PaletteEvent::GoTo(line, column)),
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

    fn render_item(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let chosen = index == self.chosen;
        let (sign, name, detail): (AnyElement, String, Option<String>) = match &self.items[index] {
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
                format!("Go to line {line}"),
                None,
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
                    Some(if theme.dark { "Dark" } else { "Light" }.to_owned()),
                )
            }
        };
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
                    .child(text(name, 13.5, look.fg))
                    .child(div().flex_1())
                    .children(detail.map(|detail| text(detail, 12., look.hint))),
            )
            .role(Role::ListBoxOption)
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
        let nothing = match (self.mode, self.input.read(cx).value().is_empty()) {
            (Mode::Line, _) => "Write the number of a line",
            (_, true) => "Nothing here yet",
            _ => "Nothing found",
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
                    .bg(c(look.pop))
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
}
