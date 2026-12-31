//! An open notebook: its cells, and everything that changes them. `running.rs` has
//! what happens while cells run, and `render.rs` how it all looks.

mod chart_view;
mod finding;
mod map;
mod media_view;
mod render;
mod running;
mod shared;
mod steps;
mod texts;

use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_cells::chapters;
use clover_cells::file::{self, Kind, MOST_CELLS, Mode, Notebook, Output};
use clover_cells::plan::{Step, Which};
use clover_cells::reading::Reading;
use clover_cells::session::Session;
use clover_page::Part;
use clover_project::todos::Comments;
use clover_toolchain::diagnostics::Diagnostic;
use clover_values::colors::About;
use clover_values::hidden::Text;
use clover_words::{msg, t};
use gpui_kit::component::input::{
    EditorState, InputEvent, InputState, RangeDecorationCollection, Rope,
};
use gpui_kit::{prelude::*, *};

use crate::code_colors;
use crate::document;
use crate::hidden_letters;
use crate::preferences::settings;
use crate::spelling::{self, Words};
use crate::todo_panel::color_tags;
pub use chart_view::ChartView;
use finding::Finder;
pub use media_view::{PictureView, SoundView};
use running::Run;
pub use running::{cell_name, cell_number, cell_of};
pub use shared::{CellText, Wanted};
use steps::{Change, Steps};
pub use texts::{change, file_of, place_name, text_name, with_cells};

/// What is drawn beyond the visible part, so that scrolling is smooth.
const BEYOND: Pixels = px(600.);

pub enum NotebookEvent {
    /// The file has another text now.
    Changed,
    /// The keyboard went elsewhere.
    Left,
    Run(Which),
    Debug(Which),
    Say(String),
    /// This cell with code has an editor now.
    Editor(u64, Entity<EditorState>),
}

/// What an output shows beside its text.
#[derive(Clone, Default)]
struct Drawings {
    charts: Vec<Entity<ChartView>>,
    pictures: Vec<Entity<PictureView>>,
}

/// Above the cells whose code stands outside of `main`.
const OUTSIDE: &str = msg("Declarations, outside of main");

pub struct Cell {
    /// Stays when the cell moves.
    pub id: u64,
    pub kind: Kind,
    /// Its text until it has an editor, which it gets when it is seen.
    text: String,
    editor: Option<Entity<EditorState>>,
    _changes: Option<Subscription>,
    output: Option<Output>,
    /// The output as text that people can select.
    shown: Option<Entity<EditorState>>,
    /// Its charts and pictures, made when they are seen first.
    drawings: Option<Drawings>,
    /// No file keeps them.
    sounds: Vec<Entity<SoundView>>,
    /// The output is from this session, not from the file.
    is_fresh: bool,
    /// Markdown shows as text while it is changed.
    is_edited: bool,
    is_folded: bool,
    hides_output: bool,
    /// The cells of its chapter are hidden.
    is_closed: bool,
    problems: Vec<Diagnostic>,
    /// Colors what was searched for.
    marks: Option<RangeDecorationCollection>,
    /// Where its cursor was, to notice when it moves.
    cursor: usize,
    /// Around its editor. The list keeps drawing the cell with the keyboard, because
    /// no key arrives at something that isn't drawn.
    focus: FocusHandle,
}

impl Cell {
    fn new(id: u64, cell: file::Cell, cx: &App) -> Self {
        Self {
            id,
            kind: cell.kind,
            text: cell.source,
            editor: None,
            _changes: None,
            output: cell.output,
            shown: None,
            drawings: None,
            sounds: Vec::new(),
            is_fresh: false,
            is_edited: false,
            is_folded: false,
            hides_output: false,
            is_closed: false,
            problems: Vec::new(),
            marks: None,
            cursor: 0,
            focus: cx.focus_handle(),
        }
    }

    pub fn source(&self, cx: &App) -> String {
        match &self.editor {
            Some(editor) => editor.read(cx).text().to_string(),
            None => self.text.clone(),
        }
    }

    fn step(&self, cx: &App) -> Step {
        Step {
            cell: self.id,
            kind: self.kind,
            source: self.source(cx),
        }
    }

    /// Shows another output, or none.
    fn set_output(&mut self, output: Option<Output>) {
        self.output = output;
        self.shown = None;
        self.drawings = None;
        self.sounds.clear();
    }

    fn mark_stale(&mut self) {
        if let Some(output) = &mut self.output {
            output.stale = true;
        }
    }
}

pub struct NotebookView {
    path: PathBuf,
    /// What the file has beside its cells.
    file: Notebook,
    is_cpp: bool,
    cells: Vec<Cell>,
    next: u64,
    /// The cell that commands work on.
    active: u64,
    /// How to take back what happened to the cells.
    steps: Steps,
    /// What the cells ran so far, for Free mode.
    session: Session,
    /// What the last run of the other mode consisted of.
    last_run: Vec<Step>,
    run: Option<Run>,
    /// Where people type for the program.
    input: Entity<InputState>,
    /// The cells that aren't inside a closed chapter, and the list that draws them.
    visible: Vec<u64>,
    list: ListState,
    /// The cell that gets the keyboard once it is drawn.
    wants_focus: Option<u64>,
    /// The same for the field of the running program.
    wants_input: bool,
    /// Where a run went wrong: a cell and, if it is known, a line and a column. The
    /// notebook goes there when it is drawn next.
    mistake: Option<(u64, Option<(u32, u32)>)>,
    focus: FocusHandle,
    finder: Finder,
    /// The code is another than the one that was built last.
    is_code_changed: bool,
    /// It is someone else's, who only lets this person look. Cells still run.
    only_looks: bool,
}

impl EventEmitter<NotebookEvent> for NotebookView {}

impl Focusable for NotebookView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl NotebookView {
    pub fn new(path: &Path, file: Notebook, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("Type for the program, then press Enter"))
        });
        cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.send_line(window, cx);
            }
        })
        .detach();
        let mut this = Self {
            path: path.to_owned(),
            is_cpp: file.is_cpp(path),
            file: Notebook::default(),
            cells: Vec::new(),
            next: 1,
            active: 0,
            steps: Steps::default(),
            session: Session::default(),
            last_run: Vec::new(),
            run: None,
            input,
            visible: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, BEYOND),
            wants_focus: None,
            wants_input: false,
            mistake: None,
            focus: cx.focus_handle(),
            finder: Finder::new(window, cx),
            is_code_changed: false,
            only_looks: false,
        };
        this.load(file, cx);
        this
    }

    /// Takes the cells of another text of the file. Cells that stay the same keep
    /// their editor, and so their cursor and what can be undone.
    pub fn load(&mut self, mut file: Notebook, cx: &mut Context<Self>) {
        let place = self.index_of(self.active);
        let old = std::mem::take(&mut self.cells).into_iter();
        let mut old: VecDeque<_> = old.map(|cell| (cell.source(cx), cell)).collect();
        let mut cells = Vec::new();
        for cell in std::mem::take(&mut file.cells) {
            let known = old
                .iter()
                .position(|(source, old)| old.kind == cell.kind && *source == cell.source);
            let known = known.and_then(|at| old.drain(..=at).next_back());
            cells.push(match known {
                Some((_, mut known)) => {
                    known.set_output(cell.output);
                    known.is_fresh = false;
                    known
                }
                None => {
                    self.next += 1;
                    Cell::new(self.next, cell, cx)
                }
            });
        }
        self.cells = cells;
        self.is_code_changed = true;
        self.file = file;
        self.is_cpp = self.file.is_cpp(&self.path);
        let place = self.index_of(self.active).or(place).unwrap_or(0);
        self.active = self
            .cells
            .get(place)
            .or(self.cells.last())
            .map_or(0, |cell| cell.id);
        self.arrange(cx);
        cx.notify();
    }

    /// What the file consists of now.
    pub fn text(&self, cx: &App) -> String {
        let mut file = self.file.clone();
        file.cells = self
            .cells
            .iter()
            .map(|cell| file::Cell {
                kind: cell.kind,
                source: cell.source(cx),
                output: cell.output.clone(),
            })
            .collect();
        file.write()
    }

    /// The kind and the text of every cell.
    pub fn sources(&self, cx: &App) -> Vec<(Kind, String)> {
        let cells = self.cells.iter();
        cells.map(|cell| (cell.kind, cell.source(cx))).collect()
    }

    /// The notebook for a page. What people hid stays hidden there.
    pub fn parts(&self, cx: &App) -> Vec<Part> {
        let mut parts = Vec::new();
        for cell in &self.cells {
            let text = cell.source(cx);
            if cell.kind == Kind::Markdown {
                parts.push(Part::Note(text));
                continue;
            }
            parts.push(Part::Code {
                text,
                language: if self.is_cpp { "cpp" } else { "c" }.to_owned(),
                label: (cell.kind == Kind::Declarations).then(|| t(OUTSIDE).to_owned()),
            });
            if let Some(output) = cell.output.clone().filter(|_| !cell.hides_output) {
                parts.push(Part::Output(output));
            }
        }
        parts
    }

    /// Whether this is the editor of a cell with code.
    pub fn is_in_code(&self, editor: &Entity<EditorState>) -> bool {
        let mut cells = self.cells.iter();
        cells.any(|cell| cell.kind != Kind::Markdown && cell.editor.as_ref() == Some(editor))
    }

    /// Whether the code of this cell is inside of `main`.
    pub fn is_in_main(&self, editor: &Entity<EditorState>) -> bool {
        let mut cells = self.cells.iter();
        cells.any(|cell| cell.kind == Kind::Code && cell.editor.as_ref() == Some(editor))
    }

    pub fn is_cpp(&self) -> bool {
        self.is_cpp
    }

    /// Any cell can include raylib for all others.
    pub fn about_colors(&self, cx: &App) -> About {
        let mut cells = self.cells.iter();
        About {
            has_raylib: cells.any(|cell| cell.source(cx).contains("raylib.h")),
            is_cpp: self.is_cpp,
        }
    }

    /// The file has another name, which can make it a notebook of the other language.
    pub fn moved(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.path = path.to_owned();
        let is_cpp = self.file.is_cpp(path);
        if is_cpp != self.is_cpp {
            self.is_cpp = is_cpp;
            for cell in &mut self.cells {
                cell.text = cell.source(cx);
                cell.editor = None;
                cell.mark_stale();
            }
            self.forget_session(cx);
        }
        cx.notify();
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.cells.iter().position(|cell| cell.id == id)
    }

    /// The place of the cell that commands work on.
    fn at(&self) -> usize {
        self.index_of(self.active).unwrap_or(0)
    }

    /// The editors of the cells with code that were seen so far, with their place.
    pub fn code_editors(&self) -> impl Iterator<Item = (usize, &Entity<EditorState>)> {
        let cells = self.cells.iter().enumerate();
        let code = cells.filter(|(_, cell)| cell.kind != Kind::Markdown);
        code.filter_map(|(place, cell)| Some((place, cell.editor.as_ref()?)))
    }

    /// Where the cursor is, for commands that work on text.
    pub fn editor(&self, cx: &App) -> Option<Entity<EditorState>> {
        let cell = self.cells.get(self.index_of(self.active)?)?;
        let is_seen = !self.is_rendered(cell) && !cell.is_folded;
        let editor = cell.editor.clone().filter(|_| is_seen)?;
        // Reading it here also makes sure that it still exists.
        let _ = editor.read(cx);
        Some(editor)
    }

    /// Such as "Cell 3", for the status bar.
    pub fn place(&self) -> String {
        t!(
            "Cell {at} of {cells}",
            at = self.at() + 1,
            cells = self.cells.len()
        )
    }

    fn language(&self, kind: Kind) -> &'static str {
        match kind {
            Kind::Markdown => "markdown",
            _ if self.is_cpp => "cpp",
            _ => "c",
        }
    }

    /// Markdown shows as a page unless someone changes it. An empty cell would show
    /// nothing.
    fn is_rendered(&self, cell: &Cell) -> bool {
        cell.kind == Kind::Markdown && !cell.is_edited
    }

    fn make_editor(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        if let Some(editor) = &self.cells[index].editor {
            return editor.clone();
        }
        let (kind, id) = (self.cells[index].kind, self.cells[index].id);
        let text = std::mem::take(&mut self.cells[index].text);
        let language = self.language(kind);
        let options = settings(cx).editor.clone();
        let tabs = document::tabs(&text, &self.path, cx);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(options.line_numbers && kind != Kind::Markdown)
                .soft_wrap(options.wrap || kind == Kind::Markdown)
                .indent_guides(options.indent_guides)
                .show_whitespaces(options.show_spaces)
                .folding(false)
                // `finding.rs` looks through all cells.
                .searchable(false)
                .active_line_only_when_focused(true)
                .scroll_beyond_last_line(Some(0))
                .tab_size(tabs)
                .default_value(text)
        });
        if kind == Kind::Markdown {
            hidden_letters::follow(&editor, Text::Prose, cx);
            spelling::follow(&editor, Words::Markdown, cx);
        } else {
            hidden_letters::follow(&editor, Text::C, cx);
            color_tags(&editor, Comments::C, cx);
            let view = cx.weak_entity();
            let ask = move |cx: &App| {
                view.read_with(cx, |view, cx| view.about_colors(cx))
                    .unwrap_or_default()
            };
            code_colors::follow(&editor, Rc::new(ask), cx);
            spelling::follow(&editor, Words::Comments(Comments::C), cx);
        }
        let changes = cx.subscribe_in(&editor, window, move |this, _, event, _, cx| match event {
            InputEvent::Change => this.typed(id, cx),
            InputEvent::Focus => this.choose(id, cx),
            InputEvent::Blur => cx.emit(NotebookEvent::Left),
            InputEvent::PressEnter { .. } => {}
        });
        let marks = editor.update(cx, |editor, cx| {
            editor.create_range_decorations_collection(Vec::new(), cx)
        });
        cx.observe_in(&editor, window, move |this, editor, window, cx| {
            let cursor = editor.read(cx).cursor();
            let cell = this.index_of(id).map(|index| &mut this.cells[index]);
            if let Some(cell) = cell.filter(|cell| cell.cursor != cursor) {
                cell.cursor = cursor;
                if editor.focus_handle(cx).is_focused(window) {
                    this.show_cursor(id, window, cx);
                }
            }
            // The position of the cursor is shown elsewhere in the window.
            cx.notify();
        })
        .detach();
        let cell = &mut self.cells[index];
        cell.editor = Some(editor.clone());
        cell._changes = Some(changes);
        cell.marks = Some(marks);
        if self.finder.is_open() {
            self.mark_matches(cx);
        }
        self.show_marks(index, cx);
        if kind.runs() {
            cx.emit(NotebookEvent::Editor(id, editor.clone()));
        }
        editor
    }

    /// All cells as one program for clangd. An editor can't be read while someone
    /// writes in it, so `now` has the text of that cell.
    pub fn reading(&self, now: Option<(u64, &Rope)>, cx: &App) -> Reading {
        let step = |cell: &Cell| match now.filter(|(id, _)| *id == cell.id) {
            Some((_, text)) => Step {
                cell: cell.id,
                kind: cell.kind,
                source: text.to_string(),
            },
            None => cell.step(cx),
        };
        let cells: Vec<_> = self.cells.iter().map(step).collect();
        Reading::new(&cells, &self.session.steps, self.mode(), self.is_cpp)
    }

    /// The name of a cell with code, as if it was a file in the notebook.
    pub fn path_of_code(&self, id: u64) -> Option<PathBuf> {
        let index = self.index_of(id)?;
        let runs = self.cells[index].kind.runs();
        runs.then(|| self.path.join(cell_name(index, self.is_cpp)))
    }

    /// The number of the cell that commands work on, if it has code.
    pub fn chosen_code(&self) -> Option<u64> {
        self.code_cell().map(|index| self.cells[index].id)
    }

    /// Commands work on this cell from now on.
    pub fn choose_cell(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(id) = self.cells.get(index).map(|cell| cell.id) {
            self.choose(id, cx);
        }
    }

    pub fn path_of_chosen(&self) -> Option<PathBuf> {
        self.path_of_code(self.active)
    }

    /// The number of each cell, which it keeps, and its name.
    pub fn names(&self) -> Vec<(u64, String)> {
        let cells = self.cells.iter().enumerate();
        let named = cells.map(|(index, cell)| {
            let name = text_name(index, cell.kind, self.is_cpp);
            (cell.id, name)
        });
        named.collect()
    }

    pub fn name_of_chosen(&self) -> Option<String> {
        let index = self.index_of(self.active)?;
        Some(text_name(index, self.cells[index].kind, self.is_cpp))
    }

    /// The text of a cell.
    pub fn cell_text(&self, index: usize, cx: &App) -> Option<Rope> {
        let cell = self.cells.get(index)?;
        Some(match &cell.editor {
            Some(editor) => editor.read(cx).text().clone(),
            None => Rope::from(cell.text.as_str()),
        })
    }

    /// The place of the chosen cell, if it has code.
    pub fn code_cell(&self) -> Option<usize> {
        let index = self.index_of(self.active)?;
        self.cells[index].kind.runs().then_some(index)
    }

    /// The text of every cell, with the name that says which one it is.
    pub fn texts(&self, cx: &App) -> Vec<(String, String)> {
        let cells = self.cells.iter().enumerate();
        let named = cells.map(|(index, cell)| {
            let name = text_name(index, cell.kind, self.is_cpp);
            (name, cell.source(cx))
        });
        named.collect()
    }

    /// Goes to a part of a cell and selects it.
    pub fn select(
        &mut self,
        index: usize,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cell) = self.cells.get_mut(index) else {
            return;
        };
        let id = cell.id;
        cell.is_edited |= cell.kind == Kind::Markdown;
        self.go_to(index, cx);
        let editor = self.make_editor(index, window, cx);
        editor.update(cx, |editor, cx| {
            let most = editor.text().len();
            editor.set_selected_range(range.start.min(most)..range.end.min(most), cx);
        });
        self.show_cursor(id, window, cx);
    }

    /// Puts another text into a cell, as an edit that can be undone.
    pub fn set_text(
        &mut self,
        index: usize,
        text: String,
        place: fn(&str, &str, usize) -> usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < self.cells.len() && !self.only_looks {
            let editor = self.make_editor(index, window, cx);
            document::replace_text(&editor, text, place, window, cx);
        }
    }

    pub fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = settings(cx).editor.clone();
        for cell in &self.cells {
            let Some(editor) = &cell.editor else { continue };
            let tabs = document::tabs(&cell.source(cx), &self.path, cx);
            let is_markdown = cell.kind == Kind::Markdown;
            editor.update(cx, |editor, cx| {
                editor.set_line_number(options.line_numbers && !is_markdown, window, cx);
                editor.set_soft_wrap(options.wrap || is_markdown, window, cx);
                editor.set_indent_guides(options.indent_guides, window, cx);
                editor.set_show_whitespaces(options.show_spaces, window, cx);
                editor.set_tab_size(tabs, cx);
            });
        }
        cx.notify();
    }

    fn choose(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.active != id {
            self.active = id;
            cx.notify();
        }
    }

    /// Gives the keyboard to the chosen cell.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor(cx);
        let handle = editor.as_ref().map(|editor| editor.focus_handle(cx));
        if handle
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))
        {
            return;
        }
        // A cell that isn't drawn yet gets it later.
        self.wants_focus = Some(self.active);
        window.focus(handle.as_ref().unwrap_or(&self.focus), cx);
        cx.notify();
    }

    /// Something else takes the keyboard before the cell is drawn.
    pub fn leave_focus(&mut self) {
        self.wants_focus = None;
    }

    /// Where the selected text of the active cell is in the window, and all cells.
    pub fn place_of_selection(&self, cx: &App) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let cell = &self.cells[self.index_of(self.active)?];
        let editor = cell.editor.as_ref()?.read(cx);
        let selected = editor.range_to_bounds(&editor.selected_range())?;
        Some((selected, self.list.viewport_bounds()))
    }

    pub fn move_down(&mut self, way: Pixels, cx: &mut Context<Self>) {
        self.list.scroll_by(-way);
        cx.notify();
    }

    /// Chooses a cell and scrolls to it, out of closed chapters.
    pub fn go_to(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(id) = self.cells.get(index).map(|cell| cell.id) else {
            return;
        };
        for around in self.chapters(cx)[index].hidden_by.clone() {
            self.cells[around].is_closed = false;
        }
        self.cells[index].is_folded = false;
        self.active = id;
        self.wants_focus = Some(id);
        self.arrange(cx);
        self.reveal(id);
        cx.notify();
    }

    /// Scrolls until the line of the cursor is on the screen: a cell can be longer.
    fn show_cursor(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        // A cell that just got its editor must be drawn first.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.notify();
            cx.on_next_frame(window, move |this, _, cx| {
                let cell = this.index_of(id).map(|index| &this.cells[index]);
                let Some(editor) = cell.and_then(|cell| cell.editor.as_ref()) else {
                    return;
                };
                let editor = editor.read(cx);
                let Some(high) = editor.line_height() else {
                    return;
                };
                let map = editor.display_map();
                let row = map.offset_to_display_row(editor.cursor(), false);
                let top = editor.input_bounds().top() + high * row as f32;
                let seen = this.list.viewport_bounds();
                // A line stays in view above and below the cursor.
                let above = top - high - seen.top();
                let below = top + high * 3. - seen.bottom();
                if above < px(0.) {
                    this.list.scroll_by(above);
                } else if below > px(0.) {
                    this.list.scroll_by(below);
                } else {
                    return;
                }
                cx.notify();
            });
        });
    }

    /// Scrolls until the cell is on the screen.
    fn reveal(&self, id: u64) {
        let Some(row) = self.visible.iter().position(|&shown| shown == id) else {
            return;
        };
        if self.list.bounds_for_item(row).is_some() {
            self.list.scroll_to_reveal_item(row);
        } else {
            // It was never drawn, so nobody knows how far away it is.
            self.list.scroll_to(ListOffset {
                item_ix: row,
                offset_in_item: px(0.),
            });
        }
    }

    /// Goes to a line that a message is about. Both count from 1.
    pub fn go_to_line(
        &mut self,
        index: usize,
        line: u32,
        column: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.cells.len() {
            return;
        }
        self.cells[index].is_edited |= self.cells[index].kind == Kind::Markdown;
        self.go_to(index, cx);
        let editor = self.make_editor(index, window, cx);
        document::put_cursor(&editor, line, column, window, cx);
        self.show_cursor(self.active, window, cx);
        cx.notify();
    }

    /// Shows where a run went wrong. Someone who works outside of the notebook keeps the
    /// keyboard.
    fn go_to_mistake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, place)) = self.mistake.take() else {
            return;
        };
        let Some(index) = self.index_of(id) else {
            return;
        };
        let has_keyboard = self.focus.contains_focused(window, cx);
        match place {
            Some((line, column)) if has_keyboard => {
                self.go_to_line(index, line, column, window, cx);
            }
            Some((line, column)) => {
                self.go_to(index, cx);
                let editor = self.make_editor(index, window, cx);
                editor.update(cx, |editor, cx| {
                    let at = document::offset_of(editor.text(), line, column);
                    editor.set_selected_range(at..at, cx);
                });
            }
            None => self.go_to(index, cx),
        }
        self.bring_up(id, place.is_none(), window, cx);
        if !has_keyboard {
            self.wants_focus = None;
        }
    }

    /// Puts a cell near the top of the screen, so that its output below shows too. Of a
    /// longer one it shows the end, or the line of the cursor.
    fn bring_up(&mut self, id: u64, shows_end: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.visible.iter().position(|&shown| shown == id) else {
            return;
        };
        self.list.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
        // The cells must be drawn first, or nobody knows how high they are.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.notify();
            cx.on_next_frame(window, move |this, window, cx| {
                // The one above shows that there is more.
                this.list.scroll_by(px(-60. * crate::look::zoom(cx)));
                cx.notify();
                if !shows_end {
                    return this.show_cursor(id, window, cx);
                }
                cx.on_next_frame(window, move |this, _, cx| {
                    this.reveal(id);
                    cx.notify();
                });
            });
        });
    }

    fn chapters(&self, cx: &App) -> Vec<chapters::Place> {
        // Only text of Markdown matters here, and copying code would take time.
        let texts: Vec<_> = self
            .cells
            .iter()
            .map(|cell| match cell.kind {
                Kind::Markdown => cell.source(cx),
                _ => String::new(),
            })
            .collect();
        let cells = self.cells.iter().zip(&texts);
        chapters::places(cells.map(|(cell, text)| (cell.kind, text.as_str(), cell.is_closed)))
    }

    /// Brings the list up to date after cells came, went or moved, without losing the
    /// place where someone is reading.
    fn arrange(&mut self, cx: &App) {
        let places = self.chapters(cx);
        let cells = self.cells.iter().zip(places);
        let visible: Vec<_> = cells
            .filter(|(_, place)| place.hidden_by.is_empty())
            .map(|(cell, _)| cell.id)
            .collect();
        // The last row has the buttons for new cells.
        if self.list.item_count() == 0 {
            self.list.reset(1);
        }
        let old = &self.visible;
        let same = |(a, b): &(&u64, &u64)| a == b;
        let start = old.iter().zip(&visible).take_while(same).count();
        let most = old.len().min(visible.len()) - start;
        let ends = old.iter().rev().zip(visible.iter().rev());
        let end = ends.take(most).take_while(same).count();
        let new = &visible[start..visible.len() - end];
        let cells = new.iter().map(|&id| self.index_of(id));
        let handles = cells.map(|cell| Some(self.cells[cell?].focus.clone()));
        self.list.splice_focusable(start..old.len() - end, handles);
        self.visible = visible;
    }

    /// The text of a cell changed.
    fn typed(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        self.steps.typed();
        if let Some(run) = &mut self.run {
            run.is_busy_elsewhere = true;
        }
        if self.cells[index].kind.runs() {
            self.outdate(index);
        } else {
            self.arrange(cx);
        }
        self.changed(cx);
    }

    /// What a cell showed isn't what its code shows now. From top to bottom, the same
    /// is true for everything below it.
    fn outdate(&mut self, index: usize) {
        match self.file.execution_mode {
            Mode::Free => {
                if let Some(cell) = self.cells.get_mut(index) {
                    cell.mark_stale();
                }
            }
            Mode::TopToBottom => self.cells.iter_mut().skip(index).for_each(Cell::mark_stale),
        }
    }

    /// The same when the order of the cells changed, which only matters from top to
    /// bottom.
    fn outdate_order(&mut self, index: usize) {
        if self.file.execution_mode == Mode::TopToBottom {
            self.outdate(index);
        }
    }

    /// Someone changed the notebook.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.is_code_changed = true;
        self.find(cx);
        self.has_other_text(cx);
    }

    fn has_other_text(&mut self, cx: &mut Context<Self>) {
        cx.emit(NotebookEvent::Changed);
        cx.notify();
    }

    pub fn is_code_changed(&self) -> bool {
        self.is_code_changed
    }

    /// Adds a cell and goes there.
    fn insert(&mut self, at: usize, kind: Kind, source: String, cx: &mut Context<Self>) {
        if self.cells.len() >= MOST_CELLS {
            let words = t!("A notebook can have up to {MOST_CELLS} cells.", MOST_CELLS);
            return cx.emit(NotebookEvent::Say(words));
        }
        self.next += 1;
        let mut cell = Cell::new(self.next, file::Cell::new(kind, source), cx);
        cell.is_edited = kind == Kind::Markdown;
        let cell = Box::new(cell);
        self.change(
            Change::PutBack {
                at,
                cell,
                stand_in: None,
            },
            cx,
        );
    }

    /// Adds a cell below the chosen one.
    pub fn add(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.insert(self.at() + 1, kind, String::new(), cx);
    }

    /// Puts declarations in a cell of their own above another one, which stays chosen.
    pub fn declare(&mut self, above: usize, source: String, cx: &mut Context<Self>) {
        let count = self.cells.len();
        self.insert(above, Kind::Declarations, source, cx);
        if self.cells.len() > count {
            self.go_to(above + 1, cx);
        }
    }

    pub fn duplicate(&mut self, cx: &mut Context<Self>) {
        let at = self.at();
        if let Some(cell) = self.cells.get(at) {
            self.insert(at + 1, cell.kind, cell.source(cx), cx);
        }
    }

    pub fn move_cell(&mut self, down: bool, cx: &mut Context<Self>) {
        let from = self.at();
        let to = if down { from + 1 } else { from.wrapping_sub(1) };
        if to >= self.cells.len() || from >= self.cells.len() {
            return;
        }
        let id = self.active;
        self.change(Change::Move { id, to }, cx);
    }

    pub fn remove(&mut self, cx: &mut Context<Self>) {
        self.change(Change::TakeAway(self.active), cx);
    }

    fn convert(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let at = self.at();
        if self.cells.get(at).is_some_and(|cell| cell.kind != kind) {
            self.change(Change::Convert(self.cells[at].id, kind), cx);
        }
    }

    /// Changes the cells in a way that Undo takes back.
    fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.only_looks {
            return;
        }
        if let Some(inverse) = self.apply(change, cx) {
            self.steps.note(inverse);
        }
    }

    /// A notebook is never without a cell.
    fn push_empty(&mut self, cx: &App) -> u64 {
        self.next += 1;
        let empty = file::Cell::new(Kind::Code, "");
        self.cells.push(Cell::new(self.next, empty, cx));
        self.next
    }

    /// Shows a Markdown cell as a page, or its text.
    fn edit_markdown(&mut self, id: u64, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        self.cells[index].is_edited = on && !self.only_looks;
        self.active = id;
        if on {
            self.go_to(index, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn fold(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(index) = self.index_of(id) {
            self.cells[index].is_folded ^= true;
            self.active = id;
            cx.notify();
        }
    }

    fn close_chapter(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(index) = self.index_of(id) {
            self.cells[index].is_closed ^= true;
            self.active = id;
            self.arrange(cx);
            cx.notify();
        }
    }

    fn clear_output(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(index) = self.index_of(id) {
            self.cells[index].set_output(None);
            self.changed(cx);
        }
    }

    pub fn clear_outputs(&mut self, cx: &mut Context<Self>) {
        for cell in &mut self.cells {
            cell.set_output(None);
        }
        self.changed(cx);
    }

    pub fn mode(&self) -> Mode {
        self.file.execution_mode
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.is_busy() || self.only_looks || self.file.execution_mode == mode {
            return;
        }
        self.file.execution_mode = mode;
        self.restart(cx);
        self.changed(cx);
    }

    /// Forgets the variables. The outputs stay, marked as old.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.cells.iter_mut().for_each(Cell::mark_stale);
        self.forget_session(cx);
        self.changed(cx);
    }

    fn forget_session(&mut self, cx: &mut Context<Self>) {
        self.session = Session::default();
        self.last_run.clear();
        self.run = None;
        cx.notify();
    }

    /// Runs the chosen cell, or shows it as a page. With `goes_on`, the next cell is
    /// chosen after that.
    pub fn run_chosen(&mut self, goes_on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.at();
        let Some(cell) = self.cells.get(at) else {
            return;
        };
        if cell.kind == Kind::Markdown {
            self.edit_markdown(cell.id, false, window, cx);
        } else if self.is_busy() {
            return;
        } else {
            cx.emit(NotebookEvent::Run(Which::One(at)));
        }
        if !goes_on {
            return;
        }
        match self.cells.get(at + 1) {
            None if self.only_looks => {}
            None => self.insert(at + 1, Kind::Code, String::new(), cx),
            // A page has no cursor, but it can still be the chosen cell.
            Some(_) => self.go_to(at + 1, cx),
        }
    }

    /// Runs the chosen cell step by step.
    pub fn debug_chosen(&mut self, cx: &mut Context<Self>) {
        let at = self.at();
        let is_code = self
            .cells
            .get(at)
            .is_some_and(|cell| cell.kind == Kind::Code);
        if !is_code {
            // Functions and types alone do nothing.
            let words = t("Choose a cell with code that runs, then debug it.").to_owned();
            cx.emit(NotebookEvent::Say(words));
        } else if !self.is_busy() {
            cx.emit(NotebookEvent::Debug(Which::One(at)));
        }
    }

    pub fn run_through(&mut self, cx: &mut Context<Self>) {
        if !self.is_busy() {
            cx.emit(NotebookEvent::Run(Which::Through(self.at())));
        }
    }

    /// Goes to the cell above or below, for the arrow keys at the edge of a cell.
    fn step_out(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let row = self.visible.iter().position(|&id| id == self.active);
        let next = match (row, down) {
            (Some(row), true) => self.visible.get(row + 1),
            (Some(row), false) => row.checked_sub(1).and_then(|row| self.visible.get(row)),
            (None, _) => None,
        };
        let Some(index) = next.and_then(|&id| self.index_of(id)) else {
            return false;
        };
        let was_folded = self.cells[index].is_folded;
        self.go_to(index, cx);
        self.cells[index].is_folded = was_folded;
        if !self.is_rendered(&self.cells[index]) && !was_folded {
            let editor = self.make_editor(index, window, cx);
            editor.update(cx, |editor, cx| {
                let end = if down { 0 } else { editor.text().len() };
                editor.set_selected_range(end..end, cx);
            });
        }
        true
    }

    /// Marks what the compiler said in the cells.
    pub fn set_problems(&mut self, problems: &[Diagnostic], cx: &mut Context<Self>) {
        for index in 0..self.cells.len() {
            let name = PathBuf::from(running::cell_name(index, self.is_cpp));
            let of_cell = problems.iter().filter(|problem| {
                problem.file.file_name() == Some(name.as_os_str()) && problem.line > 0
            });
            let of_cell: Vec<_> = of_cell.cloned().collect();
            if of_cell != self.cells[index].problems {
                self.cells[index].problems = of_cell;
                self.show_marks(index, cx);
            }
        }
        cx.notify();
    }

    fn show_marks(&mut self, index: usize, cx: &mut Context<Self>) {
        let cell = &self.cells[index];
        if let Some(editor) = &cell.editor {
            document::show_marks(editor, &cell.problems, cx);
        }
    }
}
