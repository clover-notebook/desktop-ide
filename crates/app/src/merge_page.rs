//! A file that both sides changed: mine, what comes in, and between them what is in the
//! file now. The file is the only copy of what was decided, so it can also be edited in
//! any other way meanwhile.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clover_git::program::Repository;
use clover_git::status::{Change, Doing};
use clover_words::{plural, t};
use clover_workspace::merge::{Decision, Merge, Origin, Section};
use clover_workspace::text as format;
use gpui_kit::component::button::Button;
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Rope, Sizable};
use gpui_kit::{prelude::*, *};

use crate::document::{Document, DocumentEvent, language_name};
use crate::look::{Look, c, look, u, zoom};
use crate::preferences::settings;
use crate::spoken::spoken;
use crate::widgets::menu_item;
use crate::widgets::{
    code_icon, code_row, column, file_icon, hint, icon, icon_button, main_button, paragraph,
    quiet_button, row, text,
};

/// Typing in the file changes the page after this pause.
const WAIT: Duration = Duration::from_millis(300);
/// The buttons above a conflict need this much.
const LOWEST: f32 = 24.;
const NUMBERS: f32 = 44.;

pub enum MergeEvent {
    /// The file gets this text.
    Write(PathBuf, String),
    /// Opens the file at a line, counted from 1.
    Edit(PathBuf, u32),
    Solved(Change),
    /// The whole file from one side: mine, or the one that comes in.
    Take(Change, bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Mine,
    Result,
    Theirs,
}

impl Column {
    const ALL: [Self; 3] = [Self::Mine, Self::Result, Self::Theirs];
}

/// A line as it is drawn, with its colors.
type Line = (SharedString, Vec<(Range<usize>, HighlightStyle)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    /// The buttons of a conflict.
    Head(usize),
    /// A line of a section, in all three columns.
    Line(usize, usize),
}

/// What is needed to draw both sides and the file.
struct Drawn {
    merge: Merge,
    /// A rebase puts mine second.
    is_first_mine: bool,
    /// In the order of `Column::ALL`.
    lines: [Vec<Line>; 3],
    rows: Vec<Row>,
}

enum Shown {
    Looking,
    /// There is nothing to put together, only one side or the other.
    Whole(String),
    Drawn(Box<Drawn>),
}

/// How a text gets its colors.
#[derive(Clone)]
struct Colors {
    language: &'static str,
    theme: Arc<HighlightTheme>,
    tab: usize,
}

pub struct MergePage {
    pub change: Change,
    repository: Arc<Repository>,
    doing: Option<Doing>,
    /// The file, while it is open in a tab. Its text may not be saved.
    document: Option<(WeakEntity<Document>, Subscription)>,
    shown: Shown,
    colors: Option<Colors>,
    looking: Option<Task<()>>,
    /// The conflict that someone went to.
    current: Option<usize>,
    scroll: UniformListScrollHandle,
    /// How far long lines are moved to the left.
    shift: f32,
    focus: FocusHandle,
}

impl EventEmitter<MergeEvent> for MergePage {}

impl Focusable for MergePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn decode(bytes: &[u8]) -> Option<String> {
    format::decode(bytes).map(|text| text.source)
}

fn colored(source: &str, colors: &Colors) -> Vec<Line> {
    let source = source.replace('\t', &" ".repeat(colors.tab));
    let mut highlighter = SyntaxHighlighter::new(colors.language);
    highlighter.update(None, &Rope::from_str(&source), None);
    let styles = highlighter.styles(&(0..source.len()), &*colors.theme);
    let mut styles = styles.into_iter().peekable();
    let mut start = 0;
    let lines = source.split_inclusive('\n').map(|line| {
        let whole = start..start + line.len();
        start = whole.end;
        let line = line.trim_end_matches('\n');
        let mut marked = Vec::new();
        while let Some((range, style)) = styles.peek() {
            let from = range.start.max(whole.start) - whole.start;
            let to = range.end.saturating_sub(whole.start).min(line.len());
            if range.start < whole.end && from < to {
                marked.push((from..to, *style));
            }
            // It may go on in the next line, as a long comment does.
            if range.end > whole.end {
                break;
            }
            styles.next();
        }
        (SharedString::from(line.to_owned()), marked)
    });
    lines.collect()
}

/// A section is as high as its longest side.
fn rows(sections: &[Section]) -> Vec<Row> {
    let mut rows = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        if section.origin == Origin::Conflict {
            rows.push(Row::Head(index));
        }
        // An open conflict has both sides in the file, which are beside it already.
        let now = if section.is_open() {
            0
        } else {
            section.now.len()
        };
        let height = now.max(section.first.len()).max(section.second.len());
        rows.extend((0..height).map(|line| Row::Line(index, line)));
    }
    rows
}

impl Drawn {
    fn new(merge: Merge, is_first_mine: bool, colors: &Colors) -> Self {
        let first = colored(&merge.first, colors);
        let second = colored(&merge.second, colors);
        let now = colored(&merge.now, colors);
        let (mine, theirs) = if is_first_mine {
            (first, second)
        } else {
            (second, first)
        };
        Self {
            rows: rows(&merge.sections),
            merge,
            is_first_mine,
            lines: [mine, now, theirs],
        }
    }

    /// The file has another text, or something was decided.
    fn redraw(&mut self, colors: &Colors) {
        self.rows = rows(&self.merge.sections);
        self.lines[Column::Result as usize] = colored(&self.merge.now, colors);
    }

    fn range(&self, section: &Section, column: Column) -> Range<usize> {
        match (column, self.is_first_mine) {
            (Column::Result, _) => section.now.clone(),
            (Column::Mine, true) | (Column::Theirs, false) => section.first.clone(),
            _ => section.second.clone(),
        }
    }

    fn side(&self, mine: bool) -> Decision {
        if mine == self.is_first_mine {
            Decision::First
        } else {
            Decision::Second
        }
    }

    fn both(&self, mine_first: bool) -> Decision {
        if mine_first == self.is_first_mine {
            Decision::FirstThenSecond
        } else {
            Decision::SecondThenFirst
        }
    }

    /// Whether the file has what a side wrote here.
    fn uses(&self, section: &Section, mine: bool) -> bool {
        match section.origin {
            Origin::Same => false,
            Origin::Both => true,
            Origin::First => mine == self.is_first_mine,
            Origin::Second => mine != self.is_first_mine,
            Origin::Conflict => match section.decision {
                Decision::First => mine == self.is_first_mine,
                Decision::Second => mine != self.is_first_mine,
                Decision::FirstThenSecond | Decision::SecondThenFirst => true,
                Decision::Open | Decision::Nothing | Decision::Own => false,
            },
        }
    }

    /// What the file has now, in words.
    fn words(&self, section: &Section) -> &'static str {
        match section.decision {
            Decision::Open => t("Not decided yet"),
            Decision::Nothing => t("Neither"),
            Decision::Own => t("Your own text"),
            Decision::First | Decision::Second => {
                if section.decision == self.side(true) {
                    t("Mine")
                } else {
                    t("What comes in")
                }
            }
            decision if decision == self.both(true) => t("Both, mine first"),
            _ => t("Both, mine last"),
        }
    }

    fn conflicts(&self) -> Vec<usize> {
        let sections = self.merge.sections.iter().enumerate();
        let conflicts = sections.filter(|(_, it)| it.origin == Origin::Conflict);
        conflicts.map(|(index, _)| index).collect()
    }
}

impl MergePage {
    pub fn new(
        change: Change,
        repository: Arc<Repository>,
        doing: Option<Doing>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            change,
            repository,
            doing,
            document: None,
            shown: Shown::Looking,
            colors: None,
            looking: None,
            current: None,
            scroll: UniformListScrollHandle::new(),
            shift: 0.,
            focus: cx.focus_handle(),
        }
    }

    pub fn name(&self) -> String {
        let name = self.change.path.file_name().unwrap_or_default();
        t!("{name}, both sides", name = name.to_string_lossy())
    }

    /// Goes on with another file in the same tab.
    pub fn show(&mut self, change: Change, doing: Option<Doing>) {
        self.change = change;
        self.doing = doing;
        self.shown = Shown::Looking;
        self.current = None;
        self.shift = 0.;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Shows the text of the file in its tab from now on, if it is open, and reads both
    /// sides again.
    pub fn follow(&mut self, document: Option<Entity<Document>>, cx: &mut Context<Self>) {
        self.document = document.map(|document| {
            let events = cx.subscribe(&document, |this, _, event, cx| {
                if matches!(event, DocumentEvent::Changed | DocumentEvent::Saved) {
                    this.look_again(WAIT, cx);
                }
            });
            (document.downgrade(), events)
        });
        self.read(cx);
    }

    /// The text of the file, which may not be saved yet.
    fn text_now(&self, cx: &App) -> Result<String, String> {
        let document = self.document.as_ref();
        let document = document.and_then(|(document, _)| document.upgrade());
        if let Some(document) = document.filter(|document| document.read(cx).has_text()) {
            return Ok(document.read(cx).source(cx));
        }
        let bytes = std::fs::read(&self.change.path).map_err(|error| error.to_string())?;
        decode(&bytes).ok_or_else(|| t("it is not text").to_owned())
    }

    fn colors_for(&self, source: &str, cx: &App) -> Colors {
        Colors {
            language: language_name(&self.change.path, source),
            theme: cx.theme().highlight_theme.clone(),
            tab: usize::from(settings(cx).editor.tab_width),
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let now = self.text_now(cx);
        let colors = self.colors_for(now.as_deref().unwrap_or_default(), cx);
        self.colors = Some(colors.clone());
        let (repository, change, doing) =
            (self.repository.clone(), self.change.clone(), self.doing);
        let work = cx.background_executor().spawn(async move {
            let Some(sides) = repository
                .sides(&change, doing)
                .map_err(|problem| t!("Git can't show both sides: {problem}", problem))?
            else {
                return Err(
                    t("One side deleted this file and the other one changed it.").to_owned(),
                );
            };
            let texts = (
                decode(&sides.first),
                decode(&sides.second),
                decode(&sides.merged),
            );
            let ((Some(first), Some(second), Some(merged)), Ok(now)) = (texts, now) else {
                return Err(
                    t("This file isn't text, so both sides can't be put together.").to_owned(),
                );
            };
            let merge = Merge::new(first, second, merged, now);
            Ok(Drawn::new(merge, sides.is_first_mine, &colors))
        });
        self.looking = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                let was_there = matches!(this.shown, Shown::Drawn(_));
                this.shown = match found {
                    Ok(drawn) => Shown::Drawn(Box::new(drawn)),
                    Err(words) => Shown::Whole(words),
                };
                // It may have changed while both sides were read.
                this.catch_up(cx);
                if !was_there {
                    this.go(true, cx);
                }
                cx.notify();
            });
        }));
    }

    /// The file may have another text now.
    pub fn look_again(&mut self, wait: Duration, cx: &mut Context<Self>) {
        // Reading both sides writes into the folder of Git, which calls this again.
        if !matches!(self.shown, Shown::Drawn(_)) {
            return;
        }
        self.looking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| this.catch_up(cx));
        }));
    }

    /// Takes the text of the file as it is at this moment.
    fn catch_up(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(now) = self.text_now(cx) else {
            return false;
        };
        let (Shown::Drawn(drawn), Some(colors)) = (&mut self.shown, &self.colors) else {
            return false;
        };
        if drawn.merge.now != now {
            drawn.merge.follow(now);
            drawn.redraw(colors);
            cx.notify();
        }
        true
    }

    fn decide(
        &mut self,
        wanted: impl Fn(usize, &Section) -> bool,
        decision: Decision,
        cx: &mut Context<Self>,
    ) {
        // What someone typed a moment ago must not get lost.
        if !self.catch_up(cx) {
            return;
        }
        let (Shown::Drawn(drawn), Some(colors)) = (&mut self.shown, &self.colors) else {
            return;
        };
        let sections = drawn.merge.sections.iter().enumerate();
        let chosen: Vec<_> = sections.map(|(index, it)| wanted(index, it)).collect();
        let text = drawn.merge.decide(|index| chosen[index], decision);
        drawn.redraw(colors);
        cx.emit(MergeEvent::Write(self.change.path.clone(), text));
        cx.notify();
    }

    /// Goes to the next conflict, or to the one before.
    pub fn go(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Shown::Drawn(drawn) = &self.shown else {
            return;
        };
        let conflicts = drawn.conflicts();
        let next = match (self.current, forward) {
            (None, _) => conflicts.first(),
            (Some(now), true) => conflicts.iter().find(|it| **it > now).or(conflicts.first()),
            (Some(now), false) => {
                let before = conflicts.iter().rev().find(|it| **it < now);
                before.or(conflicts.last())
            }
        };
        let Some(&next) = next else {
            return;
        };
        self.current = Some(next);
        let row = drawn.rows.iter().position(|row| *row == Row::Head(next));
        let above = row.unwrap_or(0).saturating_sub(4);
        self.scroll
            .scroll_to_item_strict(above, ScrollStrategy::Top);
        cx.notify();
    }

    fn move_sideways(&mut self, by: f32, window: &Window, cx: &mut Context<Self>) {
        let Shown::Drawn(drawn) = &self.shown else {
            return;
        };
        let lines = drawn.lines.iter().flatten();
        let longest = lines.map(|(line, _)| line.chars().count()).max();
        let size = px(f32::from(settings(cx).editor.font_size) * zoom(cx));
        let system = window.text_system();
        let letter = system.ch_advance(system.resolve_font(&look(cx).code_font), size);
        let width = f32::from(letter.unwrap_or(size * 0.6)) * longest.unwrap_or(0) as f32;
        let column = f32::from(window.viewport_size().width) / 5.;
        let shift = (self.shift + by).clamp(0., (width - column).max(0.));
        if shift != self.shift {
            self.shift = shift;
            cx.notify();
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.modified() {
            return;
        }
        match key.key.as_str() {
            "down" => self.go(true, cx),
            "up" => self.go(false, cx),
            "left" => self.move_sideways(-60., window, cx),
            "right" => self.move_sideways(60., window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_bar(&self, drawn: &Drawn, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let (open, all) = (drawn.merge.count_open(), drawn.merge.count_conflicts());
        let count = match (open, all) {
            (0, 0) => t("Everything fits together").to_owned(),
            (0, 1) => t("The conflict is decided").to_owned(),
            (0, 2) => t("Both conflicts are decided").to_owned(),
            (0, _) => plural(
                all,
                "{count} conflict is decided",
                "All {count} conflicts are decided",
                &[],
            ),
            (_, 1) => plural(1, "{count} conflict", "{count} conflicts", &[]),
            _ => plural(
                all,
                "{open} of {count} conflict left",
                "{open} of {count} conflicts left",
                &[("open", &open)],
            ),
        };
        let name = self.change.path.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        let this = cx.entity();
        let more = Button::new("all")
            .outline()
            .small()
            .label(t("All"))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let item = |words: &'static str, run: fn(&mut Self, &mut Context<Self>)| {
                    let this = this.clone();
                    menu_item(words).on_click(move |_, _, cx| this.update(cx, run))
                };
                menu.item(item(t("Take mine where nothing is decided"), |this, cx| {
                    this.take_rest(true, cx);
                }))
                .item(item(
                    t("Take what comes in where nothing is decided"),
                    |this, cx| {
                        this.take_rest(false, cx);
                    },
                ))
                .separator()
                .item(item(t("Decide everything again"), |this, cx| {
                    this.decide(|_, _| true, Decision::Open, cx);
                }))
            });
        row()
            .h(u(46.))
            .flex_none()
            .px(u(14.))
            .gap(u(8.))
            .border_b_1()
            .border_color(c(look.edge))
            .child(file_icon(&name, 16., cx))
            .child(text(name, 13., look.fg).truncate())
            .child(
                text(count, 13., if open > 0 { look.warn } else { look.accent })
                    .ml(u(6.))
                    .flex_none(),
            )
            .child(div().flex_1())
            .when(all > 0, |bar| {
                bar.child(
                    icon_button("before", "chevron-up", t("Conflict before"), cx)
                        .on_click(cx.listener(|this, _, _, cx| this.go(false, cx))),
                )
                .child(
                    icon_button("next", "chevron-down", t("Next conflict"), cx)
                        .on_click(cx.listener(|this, _, _, cx| this.go(true, cx))),
                )
                .child(more)
            })
            .when(open == 0, |bar| {
                bar.child(
                    main_button("solved", "check", t("Mark as solved"), cx).on_click(cx.listener(
                        |this, _, _, cx| cx.emit(MergeEvent::Solved(this.change.clone())),
                    )),
                )
            })
            .into_any_element()
    }

    fn take_rest(&mut self, mine: bool, cx: &mut Context<Self>) {
        if let Shown::Drawn(drawn) = &self.shown {
            let side = drawn.side(mine);
            self.decide(|_, section| section.is_open(), side, cx);
        }
    }

    fn render_titles(look: &Look) -> AnyElement {
        let title = |words: &'static str, column: Column| {
            code_row()
                .flex_1()
                .min_w_0()
                .px(u(12.))
                .when(column != Column::Mine, |cell| cell.border_l_1())
                .border_color(c(look.edge))
                .child(
                    text(words, 12., look.soft)
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate(),
                )
        };
        code_row()
            .h(u(28.))
            .flex_none()
            .items_stretch()
            .bg(c(look.bar))
            .border_b_1()
            .border_color(c(look.edge))
            .child(title(t("Mine"), Column::Mine))
            .child(title(t("In the file"), Column::Result))
            .child(title(t("What comes in"), Column::Theirs))
            .into_any_element()
    }

    /// The buttons above a conflict.
    fn render_head(
        &self,
        drawn: &Drawn,
        index: usize,
        column: Column,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = look(cx).clone();
        let section = &drawn.merge.sections[index];
        let small = |id: &'static str, words: &'static str, hinted: &'static str| {
            let hover = c(look.hover);
            row()
                .id((id, index))
                .h(u(20.))
                .px(u(7.))
                .gap(u(4.))
                .flex_none()
                .rounded(u(5.))
                .border_1()
                .border_color(c(look.line))
                .bg(c(look.bg))
                .hover(move |style| style.bg(hover))
                .role(Role::Button)
                .aria_label(hinted)
                .tooltip(hint(hinted))
                .when(!words.is_empty(), |button| {
                    button.child(text(words, 11.5, look.fg))
                })
        };
        let to = |decision: Decision| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.current = Some(index);
                this.decide(|at, _| at == index, decision, cx);
            })
        };
        let cell = code_row().gap(u(6.)).px(u(8.)).size_full();
        match column {
            Column::Mine => cell.justify_end().child(
                small("mine", t("Take"), t("Take mine"))
                    .child(code_icon("arrow-right", 11., look.soft))
                    .on_click(to(drawn.side(true))),
            ),
            Column::Theirs => cell.child(
                small("theirs", "", t("Take what comes in"))
                    .child(code_icon("arrow-left", 11., look.soft))
                    .child(text(t("Take"), 11.5, look.fg))
                    .on_click(to(drawn.side(false))),
            ),
            Column::Result => {
                let is_open = section.is_open();
                let color = if is_open { look.warn } else { look.accent };
                // A second click takes them the other way around.
                let mine_first = section.decision != drawn.both(true);
                let both = if mine_first {
                    t("Take both, mine first")
                } else {
                    t("Take both, mine last")
                };
                let line = u32::try_from(section.now.start + 1).unwrap_or(1);
                let path = self.change.path.clone();
                cell.child(
                    text(drawn.words(section), 11.5, color)
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate(),
                )
                .child(div().flex_1())
                .when(!is_open, |cell| {
                    cell.child(
                        small("again", "", t("Decide again"))
                            .child(icon("rotate-ccw", 11., look.soft))
                            .on_click(to(Decision::Open)),
                    )
                })
                .child(small("both", t("Both"), both).on_click(to(drawn.both(mine_first))))
                .child(
                    small("neither", t("Neither"), t("Leave both out"))
                        .on_click(to(Decision::Nothing)),
                )
                .child(
                    small("edit", "", t("Edit it in the file"))
                        .child(icon("pencil", 11., look.soft))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(MergeEvent::Edit(path.clone(), line));
                        })),
                )
            }
        }
    }

    fn render_cell(
        &self,
        drawn: &Drawn,
        section: &Section,
        line: usize,
        column: Column,
        cx: &App,
    ) -> Div {
        let look = look(cx);
        let range = drawn.range(section, column);
        let is_hidden = column == Column::Result && section.is_open();
        let at = range.start + line;
        let found = drawn.lines[column as usize].get(at);
        let Some((words, styles)) = found.filter(|_| at < range.end && !is_hidden) else {
            return div();
        };
        code_row()
            .size_full()
            .child(
                text((at + 1).to_string(), 11., look.dull)
                    .w(u(NUMBERS))
                    .flex_none()
                    .pr(u(10.))
                    .text_right(),
            )
            .child(
                div().flex_1().min_w_0().h_full().overflow_hidden().child(
                    row()
                        .h_full()
                        .ml(px(-self.shift))
                        .font(look.code_font.clone())
                        .text_size(u(f32::from(settings(cx).editor.font_size)))
                        .text_color(c(look.code))
                        .whitespace_nowrap()
                        .child(spoken(
                            &words.clone().into(),
                            StyledText::new(words.clone()).with_highlights(styles.clone()),
                        )),
                ),
            )
    }

    fn render_row(&self, at: usize, height: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let Shown::Drawn(drawn) = &self.shown else {
            return div().into_any_element();
        };
        let Some(&row_) = drawn.rows.get(at) else {
            return div().h(height).into_any_element();
        };
        let look = look(cx).clone();
        let (Row::Head(index) | Row::Line(index, _)) = row_;
        let section = &drawn.merge.sections[index];
        let is_conflict = section.origin == Origin::Conflict;
        let (mine, theirs) = (drawn.uses(section, true), drawn.uses(section, false));
        let cells = Column::ALL.map(|column| {
            let (color, is_used) = match column {
                Column::Mine => (look.accent, mine),
                Column::Theirs => (look.func, theirs),
                Column::Result if theirs && !mine => (look.func, true),
                Column::Result => (look.accent, section.origin != Origin::Same),
            };
            let color = if section.is_open() { look.warn } else { color };
            let is_left_out = is_conflict && !section.is_open() && !is_used;
            let is_marked = is_conflict || is_used;
            let content = match row_ {
                Row::Head(_) => self.render_head(drawn, index, column, cx),
                Row::Line(_, line) => self.render_cell(drawn, section, line, column, cx),
            };
            let is_line = matches!(row_, Row::Line(..));
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .when(column != Column::Mine, |cell| cell.border_l_1())
                .border_color(c(look.edge))
                .when(is_marked, |cell| {
                    let strength = if is_left_out { 0.04 } else { 0.13 };
                    cell.bg(c(color).opacity(strength))
                })
                .child(content.when(is_left_out && is_line, |it| it.opacity(0.45)))
        });
        let is_current = self.current == Some(index) && matches!(row_, Row::Head(_));
        row()
            .w_full()
            .h(height)
            .items_stretch()
            .when(matches!(row_, Row::Head(_)), |line| {
                let color = if is_current { look.accent } else { look.line };
                line.border_t_1().border_color(c(color))
            })
            .children(cells)
            .into_any_element()
    }

    fn render_whole(&self, words: &str, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let take = |id: &'static str, words: &'static str, mine: bool| {
            quiet_button(id, "", words, cx).on_click(cx.listener(move |this, _, _, cx| {
                cx.emit(MergeEvent::Take(this.change.clone(), mine));
            }))
        };
        column()
            .p(u(28.))
            .gap(u(16.))
            .child(paragraph(words.to_owned(), 13.5, look.fg))
            .child(paragraph(
                t("Take one side as a whole. If that side deleted the file, it goes."),
                13.,
                look.muted,
            ))
            .child(
                row()
                    .gap(u(8.))
                    .child(take("mine", t("Take my version"), true))
                    .child(take("theirs", t("Take the version that comes in"), false)),
            )
            .into_any_element()
    }
}

impl Render for MergePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        // Another theme has other colors for code.
        let theme = cx.theme().highlight_theme.clone();
        if let (Shown::Drawn(drawn), Some(colors)) = (&mut self.shown, &mut self.colors)
            && !Arc::ptr_eq(&colors.theme, &theme)
        {
            colors.theme = theme;
            **drawn = Drawn::new(drawn.merge.clone(), drawn.is_first_mine, colors);
        }
        let size = f32::from(settings(cx).editor.font_size);
        // Whole pixels, or lines of the background shine through between the rows.
        let height = px(((size * 1.6).max(LOWEST) * zoom(cx)).round());
        let content = match &self.shown {
            Shown::Looking => div().into_any_element(),
            Shown::Whole(words) => self.render_whole(&words.clone(), cx),
            Shown::Drawn(drawn) => column()
                .size_full()
                .child(self.render_bar(drawn, cx))
                .child(Self::render_titles(&look))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                            let delta = event.delta.pixel_delta(px(20.));
                            this.move_sideways(-f32::from(delta.x), window, cx);
                        }))
                        .child(
                            uniform_list(
                                "both-sides",
                                drawn.rows.len(),
                                cx.processor(move |this, range: Range<usize>, _, cx| {
                                    range.map(|at| this.render_row(at, height, cx)).collect()
                                }),
                            )
                            .track_scroll(&self.scroll)
                            .size_full(),
                        )
                        .vertical_scrollbar(&self.scroll),
                )
                .into_any_element(),
        };
        div()
            .id("merge-page")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn colors() -> Colors {
        Colors {
            language: "c",
            theme: HighlightTheme::default_dark(),
            tab: 4,
        }
    }

    #[test]
    fn colors_lines_that_belong_together() {
        let lines = colored("int a; /* one\n\ttwo é */\n\nreturn", &colors());
        let words: Vec<_> = lines.iter().map(|(words, _)| words.as_ref()).collect();
        assert_eq!(words, ["int a; /* one", "    two é */", "", "return"]);
        for (words, styles) in &lines {
            for (range, _) in styles {
                assert!(words.get(range.clone()).is_some(), "{words} {range:?}");
            }
        }
        // The comment has its color in both lines.
        let last = |line: usize| {
            lines[line]
                .1
                .last()
                .map(|(range, style)| (range.end, style.color))
        };
        assert_eq!(last(0).map(|it| it.1), last(1).map(|it| it.1));
        assert_eq!(last(1).map(|it| it.0), Some(lines[1].0.len()));
    }

    #[test]
    fn lines_stand_beside_each_other() {
        let merged = "a\n<<<<<<< x\nb\n=======\nc\nd\n>>>>>>> y\ne\n";
        let new = |is_first_mine| {
            let merge = Merge::new(
                "a\nb\ne\n".into(),
                "a\nc\nd\ne\n".into(),
                merged.into(),
                merged.into(),
            );
            Drawn::new(merge, is_first_mine, &colors())
        };
        let mut drawn = new(true);
        let conflict = drawn.conflicts()[0];
        let of_conflict = |drawn: &Drawn| {
            let is_in = |row: &&Row| matches!(row, Row::Line(at, _) if *at == conflict);
            drawn.rows.iter().filter(is_in).count()
        };
        // The marks don't count.
        assert_eq!(of_conflict(&drawn), 2);
        drawn.merge.decide(|_| true, drawn.both(true));
        drawn.redraw(&colors());
        assert_eq!(of_conflict(&drawn), 3);
        assert_eq!(drawn.merge.now, "a\nb\nc\nd\ne\n");
        assert_eq!(
            drawn.words(&drawn.merge.sections[conflict]),
            "Both, mine first"
        );
        // In a rebase, mine is what Git has second.
        let mut drawn = new(false);
        assert_eq!(drawn.lines[0][1].0.as_ref(), "c");
        assert_eq!(
            drawn.merge.decide(|_| true, drawn.side(true)),
            "a\nc\nd\ne\n"
        );
        let section = &drawn.merge.sections[conflict];
        assert_eq!(drawn.words(section), "Mine");
        assert!(drawn.uses(section, true) && !drawn.uses(section, false));
    }
}
