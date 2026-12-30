//! Search and replace in all files of the folder, in a small panel over the code.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clover_words::{plural, t};
use clover_workspace::search::{FileMatches, Query, find_in_files};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u};
use crate::notebook::{cell_of, file_of, with_cells};
use crate::sides::Sides;
use crate::spoken::{announced, spoken};
use crate::walk::Walk;
use crate::widgets::{
    Reachable, column, file_icon, hint, icon, icon_button, paragraph, quiet_button, row, text,
};
use crate::workbench::MOST_FILES;

/// More results help nobody, and drawing the count of them is honest.
const MOST: usize = 5000;
/// Of a line of the list, and of all of them at most, in units.
const LINE: f32 = 24.;
const MOST_HEIGHT: f32 = 312.;
const WAIT: Duration = Duration::from_millis(180);

pub enum SearchEvent {
    /// The text and files may have changed, so a search asks for them.
    Prepare,
    Open(PathBuf, Range<usize>),
    Close,
    /// The user wants to replace what was found in these files.
    Replace {
        query: Query,
        replacement: String,
        files: Vec<PathBuf>,
    },
}

pub struct SearchPanel {
    input: Entity<InputState>,
    replacement: Entity<InputState>,
    query: Query,
    pub files: Arc<Vec<PathBuf>>,
    /// The text of open files, which may not be saved.
    pub open: HashMap<PathBuf, String>,
    pub root: Option<PathBuf>,
    found: Vec<FileMatches>,
    folded: HashSet<PathBuf>,
    /// The line that Enter opens.
    chosen: usize,
    replaces: bool,
    walk: Walk,
    problem: Option<String>,
    running: Option<(Arc<AtomicBool>, Task<()>)>,
    /// Where it is in the window.
    place: Rc<Cell<Bounds<Pixels>>>,
    _events: [Subscription; 2],
}

impl EventEmitter<SearchEvent> for SearchPanel {}

/// A line of the list: a file, or a match in it.
#[derive(Clone, Copy)]
enum Line {
    File(usize),
    Match(usize, usize),
}

impl SearchPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("Search in all files")));
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder(t("Replace with")));
        let events = [
            cx.subscribe(&input, |this, _, event, cx| match event {
                InputEvent::Change => this.search(cx),
                InputEvent::PressEnter { .. } if this.found.is_empty() => this.search(cx),
                InputEvent::PressEnter { .. } => this.open_chosen(cx),
                _ => {}
            }),
            cx.subscribe(&replacement, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        Self {
            input,
            replacement,
            query: Query {
                text: String::new(),
                match_case: false,
                whole_word: false,
                pattern: false,
            },
            files: Arc::default(),
            open: HashMap::new(),
            root: None,
            found: Vec::new(),
            folded: HashSet::new(),
            chosen: 0,
            replaces: false,
            walk: Walk::default(),
            problem: None,
            running: None,
            place: Rc::default(),
            _events: events,
        }
    }

    pub fn focus(&self, text: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            if let Some(text) = text {
                input.set_value(text, window, cx);
            }
            input.focus(window, cx);
            let length = input.value().len();
            input.set_selected_range(0..length, cx);
        });
    }

    pub fn search(&mut self, cx: &mut Context<Self>) {
        if let Some((stop, _)) = self.running.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.query.text = self.input.read(cx).value().to_string();
        self.problem = None;
        if self.query.text.is_empty() {
            self.found.clear();
            return cx.notify();
        }
        let expression = match self.query.compile() {
            Ok(expression) => expression,
            Err(problem) => {
                self.problem = Some(problem);
                return cx.notify();
            }
        };
        cx.emit(SearchEvent::Prepare);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WAIT).await;
            let Ok((files, open)) =
                this.update(cx, |this, _| (this.files.clone(), this.open.clone()))
            else {
                return;
            };
            let work = cx.background_executor().spawn(async move {
                let mut open = open;
                let files = with_cells(&files, &mut open);
                find_in_files(&expression, &files, &open, MOST, &stopped)
            });
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                // The first line is a file, and the one after it the first place.
                this.chosen = usize::from(!found.is_empty());
                this.walk.scroll.scroll_to_item(0, ScrollStrategy::Top);
                this.found = found;
                this.running = None;
                cx.notify();
            });
        });
        self.running = Some((stop, task));
        cx.notify();
    }

    /// How far the code has to go down to show this place of it, if the panel covers it.
    pub fn way_out(&self, found: Bounds<Pixels>, code: Bounds<Pixels>) -> Option<Pixels> {
        way_out(found, self.place.get(), code)
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            // Walking through the results only looks at them.
            "down" | "up" if self.walk.has_keyboard(window, cx) => return,
            "escape" => cx.emit(SearchEvent::Close),
            "down" => self.go(true, cx),
            "up" => self.go(false, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Goes to the next place that was found, past the names of the files.
    fn go(&mut self, forward: bool, cx: &mut Context<Self>) {
        let lines = self.lines();
        let is_place = |&at: &usize| matches!(lines[at], Line::Match(..));
        let next = match forward {
            true => (self.chosen + 1..lines.len()).find(is_place),
            false => (0..self.chosen.min(lines.len())).rev().find(is_place),
        };
        if let Some(next) = next {
            self.chosen = next;
            self.walk
                .scroll
                .scroll_to_item(next, ScrollStrategy::Center);
            cx.notify();
        }
    }

    fn open_chosen(&mut self, cx: &mut Context<Self>) {
        if let Some(&Line::Match(file, at)) = self.lines().get(self.chosen) {
            let file = &self.found[file];
            cx.emit(SearchEvent::Open(
                file.path.clone(),
                file.matches[at].range.clone(),
            ));
        }
    }

    fn lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for (index, file) in self.found.iter().enumerate() {
            lines.push(Line::File(index));
            if !self.folded.contains(&file.path) {
                lines.extend((0..file.matches.len()).map(|at| Line::Match(index, at)));
            }
        }
        lines
    }

    fn toggle_button(
        &self,
        id: &'static str,
        sign: &'static str,
        words: &'static str,
        on: bool,
        change: fn(&mut Query),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let look = look(cx).clone();
        let hover = c(look.hover);
        row()
            .id(id)
            .justify_center()
            .min_w(u(24.))
            .h(u(22.))
            .rounded(u(5.))
            .role(Role::CheckBox)
            .reachable(cx)
            .aria_label(words)
            .tooltip(hint(words))
            .hover(move |style| style.bg(hover))
            .when(on, |button| button.bg(c(look.accent).opacity(0.18)))
            .child(
                text(sign, 12., if on { look.accent } else { look.muted })
                    .font(look.code_font.clone()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                change(&mut this.query);
                this.search(cx);
            }))
    }

    fn render_line(&self, line: Line, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let base = row()
            .id(("found", index))
            .h(u(LINE))
            .w_full()
            .px(u(12.))
            .when(index == self.chosen, |line| {
                line.bg(c(look.accent).opacity(0.12))
            })
            .gap(u(6.))
            .overflow_hidden()
            .hover(move |style| style.bg(hover));
        let line = match line {
            Line::File(at) => {
                let file = &self.found[at];
                let path = file.path.clone();
                let on_disk = file_of(&path);
                let name = on_disk
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let shown = match cell_of(&path) {
                    Some((_, cell)) => t!("{name}, cell {cell}", name, cell = cell + 1),
                    None => name.clone(),
                };
                let folder = on_disk
                    .parent()
                    .and_then(|folder| folder.strip_prefix(self.root.as_ref()?).ok())
                    .map(|folder| folder.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let arrow = if self.folded.contains(&path) {
                    "chevron-right"
                } else {
                    "chevron-down"
                };
                base.child(icon(arrow, 13., look.hint))
                    .child(file_icon(&name, 14., cx))
                    .child(text(shown, 13., look.fg))
                    .child(text(folder, 12., look.hint).flex_1().min_w_0().truncate())
                    .child(text(file.matches.len().to_string(), 11.5, look.muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.folded.remove(&path) {
                            this.folded.insert(path.clone());
                        }
                        cx.notify();
                    }))
            }
            Line::Match(at, number) => {
                let file = &self.found[at];
                let found = &file.matches[number];
                let (path, range) = (file.path.clone(), found.range.clone());
                let (shown, marked) = shorten(&found.preview, found.in_preview.clone());
                let style = HighlightStyle {
                    color: Some(c(look.accent)),
                    background_color: Some(c(look.accent).opacity(0.14)),
                    ..Default::default()
                };
                base.ps(u(32.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_left()
                            .font(look.code_font.clone())
                            .text_size(u(12.))
                            .text_color(c(look.soft))
                            .whitespace_nowrap()
                            .child(spoken(
                                &shown.clone().into(),
                                StyledText::new(shown).with_highlights([(marked, style)]),
                            )),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chosen = index;
                        cx.notify();
                        cx.emit(SearchEvent::Open(path.clone(), range.clone()));
                    }))
            }
        };
        self.walk.line(index, line, cx).into_any_element()
    }
}

/// Leaves out the indentation and, before a match far to the right, the start.
fn way_out(found: Bounds<Pixels>, panel: Bounds<Pixels>, code: Bounds<Pixels>) -> Option<Pixels> {
    // A line above it stays in sight too.
    let below = panel.bottom() + found.size.height;
    let has_room = below + found.size.height * 2. <= code.bottom();
    (panel.intersects(&found) && has_room).then(|| below - found.top())
}

fn shorten(line: &str, found: Range<usize>) -> (String, Range<usize>) {
    let mut start = line.len() - line.trim_start().len();
    let mut dots = "";
    if found.start > start + 40 {
        start = found.start - 24;
        while !line.is_char_boundary(start) {
            start += 1;
        }
        dots = "…";
    }
    let start = start.min(found.start);
    let mut end = line.len().min(found.end.max(start) + 200);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    let shift = |at: usize| at - start + dots.len();
    let text = format!("{dots}{}", &line[start..end]);
    (text, shift(found.start)..shift(found.end))
}

impl Render for SearchPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let field = |input: &Entity<InputState>| {
            row()
                .h(u(30.))
                .pe(u(4.))
                .gap(u(2.))
                .rounded(u(7.))
                .bg(c(look.field))
                .border_1()
                .border_color(c(look.line))
                .child(
                    Input::new(input)
                        .appearance(false)
                        .flex_1()
                        .text_size(u(13.)),
                )
        };
        let toggles = [
            self.toggle_button(
                "case",
                "Aa",
                t("Match upper and lower case"),
                self.query.match_case,
                |query| query.match_case ^= true,
                cx,
            ),
            self.toggle_button(
                "word",
                "ab|",
                t("Whole words"),
                self.query.whole_word,
                |query| query.whole_word ^= true,
                cx,
            ),
            self.toggle_button(
                "pattern",
                ".*",
                t("Regular expression"),
                self.query.pattern,
                |query| query.pattern ^= true,
                cx,
            ),
        ];
        let lines = self.lines();
        let total: usize = self.found.iter().map(|file| file.matches.len()).sum();
        let status = match (&self.problem, self.running.is_some(), total) {
            (Some(problem), ..) => problem.clone(),
            _ if self.query.text.is_empty() => String::new(),
            (_, true, 0) => t("Searching…").into(),
            (_, _, 0) => t("Nothing found").into(),
            (_, _, 1) => plural(1, "{count} result", "{count} results", &[]),
            (_, _, MOST..) => t!("The first {total} results", total),
            _ => {
                let files = self.found.iter().map(|file| file_of(&file.path));
                let files = files.collect::<HashSet<_>>().len();
                plural(
                    files,
                    "{total} results in {count} file",
                    "{total} results in {count} files",
                    &[("total", &total)],
                )
            }
        };
        let is_cut = !self.query.text.is_empty() && self.files.len() >= MOST_FILES;
        let color = if self.problem.is_some() {
            look.bad
        } else {
            look.muted
        };
        let count = lines.len();
        let chosen = match lines.get(self.chosen) {
            Some(&Line::Match(file, at)) => self.found[file].matches[at].preview.trim(),
            _ => "",
        };
        let chosen = announced("search-chosen", chosen.to_owned());
        let list = uniform_list(
            "results",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .map(|index| this.render_line(lines[index], index, cx))
                    .collect()
            }),
        )
        .track_scroll(&self.walk.scroll)
        .size_full();
        let height = (count as f32 * LINE).min(MOST_HEIGHT);
        let list = self.walk.around(list, count, |_| true, window, cx);
        let list = list.flex_initial().h(u(height)).mb(u(6.));
        let list = (count > 0).then_some(list);
        let replace = quiet_button("replace", "", t("Replace all"), cx).on_click(cx.listener(
            |this, _, _, cx| {
                cx.emit(SearchEvent::Replace {
                    query: this.query.clone(),
                    replacement: this.replacement.read(cx).value().to_string(),
                    files: this.found.iter().map(|file| file.path.clone()).collect(),
                });
            },
        ));
        let (arrow, words) = match self.replaces {
            true => ("chevron-down", t("Hide Replace")),
            false => ("chevron-right", t("Replace what is found")),
        };
        let arrow =
            icon_button("replaces", arrow, words, cx).on_click(cx.listener(|this, _, _, cx| {
                this.replaces ^= true;
                cx.notify();
            }));
        let close = icon_button("close-search", "x", t("Close"), cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SearchEvent::Close)));
        let replacement = self.replaces.then(|| {
            row()
                .ps(u(32.))
                .pe(u(32.))
                .gap(u(7.))
                .child(field(&self.replacement).flex_1())
                .when(total > 0, |line| line.child(replace))
        });
        let has_words = !status.is_empty();
        let said = announced("search-status", status.clone());
        let place = self.place.clone();
        column()
            .id("search-panel")
            .occlude()
            .child(
                canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .w_full()
            .rounded(u(12.))
            .bg(look.floating())
            .border_1()
            .border_color(c(look.line))
            .shadow_lg()
            .overflow_hidden()
            .capture_key_down(cx.listener(|this, event, window, cx| this.on_key(event, window, cx)))
            .child(
                column()
                    .flex_none()
                    .p(u(8.))
                    .gap(u(7.))
                    .child(
                        row()
                            .gap(u(4.))
                            .child(arrow)
                            .child(field(&self.input).flex_1().children(toggles))
                            .child(close),
                    )
                    .children(replacement)
                    .children(has_words.then(|| {
                        text(status, 12., color).px(u(6.)).truncate()
                    }))
                    .children(is_cut.then(|| {
                        let words = t!(
                            "This folder has more files than fit. Only {MOST_FILES} are searched, those near its top first.",
                            MOST_FILES
                        );
                        paragraph(words, 12., look.warn).px(u(6.))
                    })),
            )
            .children(list)
            .children(said)
            .children(chosen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn moves_only_what_the_panel_covers() {
        let area = |x: f32, y: f32, width: f32, height: f32| {
            Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
        };
        let panel = area(500., 50., 400., 300.);
        let code = area(0., 40., 920., 600.);
        let covered = area(600., 100., 40., 20.);
        assert_eq!(way_out(covered, panel, code), Some(px(270.)));
        assert_eq!(way_out(area(100., 100., 40., 20.), panel, code), None);
        assert_eq!(way_out(area(600., 400., 40., 20.), panel, code), None);
        // Nothing is gained in a window that is too low.
        assert_eq!(way_out(covered, panel, area(0., 40., 920., 330.)), None);
    }

    #[test]
    fn shortens_long_lines() {
        assert_eq!(
            shorten("    int é = 1;", 8..10),
            ("int é = 1;".into(), 4..6)
        );
        let line = format!("{}é = find;", "é".repeat(60));
        let at = line.find("find").unwrap();
        let (text, found) = shorten(&line, at..at + 4);
        assert_eq!(&text[found], "find");
        assert!(text.starts_with('…'));
        let (text, found) = shorten("   ", 1..2);
        assert_eq!((text.as_str(), found), ("  ", 0..1));
    }
}
