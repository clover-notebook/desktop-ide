//! The names in the open file, as a tree beside it. What asks for them is in
//! `workbench/outline.rs`.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use clover_language::lsp_types::Position;
use clover_language::outline::Kind;
use clover_settings::commands::Command;
use clover_words::t;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::fuzzy;
use crate::look::{c, look, u};
use crate::notebook::cell_of;
use crate::sides::Sides;
use crate::walk::Walk;
use crate::widgets::{column, heading, hint, icon, icon_button, paragraph, row, text};

#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    /// Its type, or what it belongs to.
    pub detail: String,
    pub kind: Kind,
    /// How many others it is inside of.
    pub depth: usize,
    /// A file or a cell.
    pub path: PathBuf,
    pub place: Position,
    /// Its last line, or `None` if it goes on until the next one.
    pub end: Option<u32>,
}

pub enum OutlineEvent {
    Open(PathBuf, Position),
    /// Call this function with values.
    Try(PathBuf, Position),
}

#[derive(Default)]
enum State {
    /// Nothing is open that could have names.
    #[default]
    Nothing,
    Looking,
    Known(Vec<Symbol>),
    /// Nobody can tell, and why.
    Unknown(String),
}

pub struct Outline {
    state: State,
    /// The places of those whose inside is hidden.
    folded: HashSet<String>,
    /// Which of the symbols are shown, by their place in the list.
    rows: Vec<usize>,
    /// Where the cursor is.
    current: Option<usize>,
    cursor: Option<(PathBuf, Position)>,
    filter: Entity<InputState>,
    walk: Walk,
    _events: Subscription,
}

impl EventEmitter<OutlineEvent> for Outline {}

impl Outline {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(t("Find a name")));
        let events = cx.subscribe(&filter, |this, _, event, cx| match event {
            InputEvent::Change => this.arrange(cx),
            InputEvent::PressEnter { .. } => {
                if let Some(&first) = this.rows.first() {
                    this.open(first, cx);
                }
            }
            _ => {}
        });
        Self {
            state: State::Nothing,
            folded: HashSet::new(),
            rows: Vec::new(),
            current: None,
            cursor: None,
            filter,
            walk: Walk::default(),
            _events: events,
        }
    }

    fn symbols(&self) -> &[Symbol] {
        match &self.state {
            State::Known(symbols) => symbols,
            _ => &[],
        }
    }

    pub fn show_nothing(&mut self, cx: &mut Context<Self>) {
        self.set(State::Nothing, cx);
    }

    /// Another file is in front.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        self.folded.clear();
        self.set(State::Looking, cx);
    }

    pub fn show(&mut self, found: Result<Vec<Symbol>, String>, cx: &mut Context<Self>) {
        let state = match found {
            Ok(symbols) => State::Known(symbols),
            Err(why) => State::Unknown(why),
        };
        self.set(state, cx);
    }

    fn set(&mut self, state: State, cx: &mut Context<Self>) {
        self.state = state;
        self.current = None;
        self.arrange(cx);
        self.find_current(false, cx);
    }

    /// The cursor is at this place of a file or a cell.
    pub fn follow(&mut self, cursor: Option<(PathBuf, Position)>, cx: &mut Context<Self>) {
        if self.cursor != cursor {
            self.cursor = cursor;
            self.find_current(true, cx);
        }
    }

    fn find_current(&mut self, moved: bool, cx: &mut Context<Self>) {
        let cursor = self.cursor.as_ref();
        let current = cursor.and_then(|(path, place)| symbol_at(self.symbols(), path, *place));
        if current == self.current {
            return;
        }
        self.current = current;
        let shown = self.shown_current();
        if let Some(row) = shown.filter(|_| moved) {
            self.walk.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// The row of the symbol with the cursor, or of the one around it if that is folded.
    fn shown_current(&self) -> Option<usize> {
        let current = self.current?;
        self.rows.iter().rposition(|&at| {
            at == current || (at < current && self.around(current).any(|outer| outer == at))
        })
    }

    /// Those that a symbol is inside of, the nearest first.
    fn around(&self, symbol: usize) -> impl Iterator<Item = usize> {
        let symbols = self.symbols();
        let mut depth = symbols[symbol].depth;
        (0..symbol).rev().filter(move |&at| {
            let is_outer = symbols[at].depth < depth;
            if is_outer {
                depth = symbols[at].depth;
            }
            is_outer
        })
    }

    /// The name with those around it, which stays when lines are added above.
    fn key(&self, symbol: usize) -> String {
        let symbols = self.symbols();
        let names = self.around(symbol).map(|at| symbols[at].name.as_str());
        let names: Vec<_> = std::iter::once(symbols[symbol].name.as_str())
            .chain(names)
            .collect();
        names.join("\n")
    }

    fn has_inside(&self, symbol: usize) -> bool {
        let symbols = self.symbols();
        let next = symbols.get(symbol + 1);
        next.is_some_and(|next| next.depth > symbols[symbol].depth)
    }

    fn is_filtered(&self, cx: &App) -> bool {
        !self.filter.read(cx).value().trim().is_empty()
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.read(cx).value().trim().to_owned();
        let symbols = self.symbols();
        let rows = if query.is_empty() {
            let mut hidden_below = None;
            let mut rows = Vec::new();
            for (at, symbol) in symbols.iter().enumerate() {
                if hidden_below.is_some_and(|depth| symbol.depth > depth) {
                    continue;
                }
                hidden_below = (!self.folded.is_empty() && self.folded.contains(&self.key(at)))
                    .then_some(symbol.depth);
                rows.push(at);
            }
            rows
        } else {
            let found = fuzzy::sort(&query, symbols.iter().enumerate(), |(_, it)| &it.name);
            found.into_iter().map(|(at, _)| at).collect()
        };
        self.rows = rows;
        cx.notify();
    }

    fn turn(&mut self, symbol: usize, cx: &mut Context<Self>) {
        let key = self.key(symbol);
        if !self.folded.remove(&key) {
            self.folded.insert(key);
        }
        self.arrange(cx);
    }

    /// Folds everything, or opens everything if it is.
    fn turn_all(&mut self, cx: &mut Context<Self>) {
        if self.folded.is_empty() {
            let all = 0..self.symbols().len();
            let folded = all.filter(|&at| self.has_inside(at));
            self.folded = folded.map(|at| self.key(at)).collect();
        } else {
            self.folded.clear();
        }
        self.arrange(cx);
    }

    fn open(&self, symbol: usize, cx: &mut Context<Self>) {
        let symbol = &self.symbols()[symbol];
        cx.emit(OutlineEvent::Open(symbol.path.clone(), symbol.place));
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let at = self.rows[index];
        let symbol = &self.symbols()[at];
        let is_filtered = self.is_filtered(cx);
        let is_current = self.shown_current() == Some(index);
        let hover = c(look.hover);
        let depth = if is_filtered { 0 } else { symbol.depth };
        let arrow = (!is_filtered && self.has_inside(at)).then(|| {
            let name = match self.folded.contains(&self.key(at)) {
                true => "chevron-right",
                false => "chevron-down",
            };
            icon(name, 13., look.hint)
        });
        let arrow = div()
            .id(("fold", index))
            .flex_none()
            .size(u(13.))
            .when_some(arrow, |slot, arrow| {
                slot.role(Role::Button)
                    .aria_label(t("Show or hide what is inside"))
                    .child(arrow)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.turn(at, cx);
                    }))
            });
        // A cell only works together with the others.
        let is_alone = cell_of(&symbol.path).is_none();
        // One of a class needs an object, and `main` is what Run is for.
        let is_of_class = self
            .around(at)
            .any(|it| self.symbols()[it].kind == Kind::Type);
        let can_try =
            symbol.kind == Kind::Function && is_alone && !is_of_class && symbol.name != "main";
        let trial = can_try.then(|| {
            let label = Command::TryFunction.label();
            icon_button(("try", index), "flask-conical", label, cx)
                .size(u(21.))
                .flex_none()
                .invisible()
                .group_hover("symbol", |it| it.visible())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let symbol = &this.symbols()[at];
                    cx.emit(OutlineEvent::Try(symbol.path.clone(), symbol.place));
                }))
        });
        let words = match symbol.detail.is_empty() {
            true => symbol.name.clone(),
            false => format!("{}: {}", symbol.name, symbol.detail),
        };
        let line = row()
            .id(("symbol", index))
            .group("symbol")
            .role(Role::Button)
            .aria_label(words.clone())
            .tooltip(hint(words))
            .h(u(25.))
            .w_full()
            .ps(u(10. + 13. * depth as f32))
            .pe(u(10.))
            .gap(u(6.))
            .overflow_hidden()
            .when(is_current, |line| line.bg(c(look.pick)))
            .when(!is_current, |line| line.hover(move |style| style.bg(hover)))
            .child(arrow)
            .child(sign(symbol.kind, cx))
            .child(text(symbol.name.clone(), 13., look.fg).flex_none())
            .child(
                text(symbol.detail.clone(), 12., look.hint)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .children(trial)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let is_open = !this.folded.contains(&this.key(at));
                let turns = match event.keystroke.key.as_str() {
                    "right" => !is_open,
                    "left" => is_open,
                    _ => false,
                };
                if turns && !this.is_filtered(cx) && this.has_inside(at) {
                    this.turn(at, cx);
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.open(at, cx)));
        self.walk.line(index, line, cx).into_any_element()
    }
}

/// The innermost symbol around the cursor.
fn symbol_at(symbols: &[Symbol], path: &Path, cursor: Position) -> Option<usize> {
    let is_around = |symbol: &&Symbol| {
        symbol.path == path
            && symbol.place.line <= cursor.line
            && symbol.end.is_none_or(|end| cursor.line <= end)
    };
    let last = symbols.iter().rposition(|symbol| is_around(&symbol))?;
    let line = symbols[last].place.line;
    if line < cursor.line {
        return Some(last);
    }
    // Several can be in one line. In front of all, the first one is meant.
    let mut here = (0..=last).filter(|&at| {
        let symbol = &symbols[at];
        symbol.place.line == line && is_around(&symbol)
    });
    let first = here.next()?;
    let before = here.take_while(|&at| symbols[at].place.character <= cursor.character);
    before.last().or(Some(first))
}

/// A small sign with the first letter of what a name is.
pub fn sign(kind: Kind, cx: &App) -> Div {
    let look = look(cx);
    let (letter, color) = match kind {
        Kind::Namespace => ("N", look.keyword),
        Kind::Type => ("T", look.type_),
        Kind::Enum => ("E", look.type_),
        Kind::Value => ("e", look.number),
        Kind::Function => ("f", look.func),
        Kind::Field => ("a", look.accent),
        Kind::Variable => ("v", look.accent),
        Kind::Macro => ("#", look.number),
        Kind::Heading => ("H", look.muted),
    };
    row()
        .flex_none()
        .size(u(16.))
        .justify_center()
        .rounded(u(4.))
        .bg(c(color).opacity(0.16))
        .child(text(letter, 10.5, color).font(look.code_font.clone()))
}

impl Render for Outline {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let can_fold = !self.is_filtered(cx)
            && (0..self.symbols().len()).any(|symbol| self.has_inside(symbol));
        let (fold, words) = match self.folded.is_empty() {
            true => ("chevrons-down-up", t("Fold all")),
            false => ("chevrons-up-down", t("Open all")),
        };
        let head = row()
            .flex_none()
            .h(u(38.))
            .ps(u(14.))
            .pe(u(8.))
            .child(heading(t("Outline"), cx))
            .child(div().flex_1())
            .when(can_fold, |line| {
                line.child(
                    icon_button("fold-outline", fold, words, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.turn_all(cx))),
                )
            });
        let words = match &self.state {
            State::Nothing => Some(
                t("Open a file with code, a notebook or a Markdown text to see what is in it.")
                    .to_owned(),
            ),
            State::Looking => Some(t("Reading the file").to_owned()),
            State::Unknown(why) => Some(why.clone()),
            State::Known(symbols) if symbols.is_empty() => {
                Some(t("There are no functions, types or headings here yet.").to_owned())
            }
            State::Known(_) if self.rows.is_empty() => Some(t("Nothing has this name.").to_owned()),
            State::Known(_) => None,
        };
        let filter = (!self.symbols().is_empty()).then(|| {
            div().flex_none().px(u(12.)).pb(u(8.)).child(
                row()
                    .h(u(29.))
                    .px(u(8.))
                    .rounded(u(7.))
                    .bg(c(look.field))
                    .border_1()
                    .border_color(c(look.line))
                    .child(
                        Input::new(&self.filter)
                            .appearance(false)
                            .flex_1()
                            .text_size(u(13.)),
                    ),
            )
        });
        let list = uniform_list(
            "outline",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|index| this.render_row(index, cx)).collect()
            }),
        )
        .track_scroll(&self.walk.scroll)
        .size_full();
        let list = self
            .walk
            .around(list, self.rows.len(), |_| true, window, cx);
        column()
            .size_full()
            .child(head)
            .children(filter)
            .child(match words {
                Some(words) => div()
                    .px(u(14.))
                    .child(paragraph(words, 12.5, look.muted))
                    .into_any_element(),
                None => list.into_any_element(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn finds_what_the_cursor_is_in() {
        let symbol = |path: &str, line, end| Symbol {
            name: "a".to_owned(),
            detail: String::new(),
            kind: Kind::Function,
            depth: 0,
            path: path.into(),
            place: Position::new(line, 0),
            end,
        };
        let symbols = [
            symbol("a.c", 2, Some(9)),
            symbol("a.c", 4, Some(4)),
            symbol("b.md", 0, None),
            symbol("b.md", 6, None),
        ];
        let at = |path: &str, line| symbol_at(&symbols, Path::new(path), Position::new(line, 0));
        assert_eq!(at("a.c", 1), None);
        assert_eq!(at("a.c", 4), Some(1));
        assert_eq!(at("a.c", 9), Some(0));
        assert_eq!(at("a.c", 10), None);
        assert_eq!(at("b.md", 5), Some(2));
        assert_eq!(at("b.md", 50), Some(3));
    }

    #[test]
    fn finds_what_the_cursor_is_in_within_a_line() {
        // enum Wind { calm, storm };
        let symbols = [5, 12, 18].map(|column| Symbol {
            name: "a".to_owned(),
            detail: String::new(),
            kind: Kind::Value,
            depth: 0,
            path: "a.c".into(),
            place: Position::new(3, column),
            end: Some(3),
        });
        let at = |column| symbol_at(&symbols, Path::new("a.c"), Position::new(3, column));
        assert_eq!([0, 8, 12, 17, 30].map(at), [0, 0, 1, 1, 2].map(Some));
    }
}
