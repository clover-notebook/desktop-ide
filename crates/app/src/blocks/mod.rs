//! Code as blocks, as a page beside the text. `crates/blocks` reads the blocks from the
//! text and turns each change into a new text, which `workbench/blocks.rs` puts into the
//! editor. So nothing here has a copy of the code that could be lost.

mod draw;
mod tools;

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use clover_blocks::{Change, Control, Home, Kind, Part, Program, Role, Row, Tool, What};
use clover_settings::commands::Command;
use clover_words::t;
use gpui_kit::component::input::{IndentInline, InputEvent, InputState, OutdentInline};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{VirtualListScrollHandle, v_virtual_list};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::widgets::{column, icon, icon_button, paragraph, row, text};

/// So many steps back.
const STEPS: usize = 200;
/// Without this much room, the blocks to choose from are hidden.
const WIDE: f32 = 560.;

pub enum BlocksEvent {
    /// The text as it was, and as it has to be now.
    Change(String, String),
    /// The name at this place gets another one, wherever it is used.
    Rename(usize, String),
    /// Shows a part of the text.
    Open(Range<usize>),
    /// The parameters of the function whose name is there.
    Parameters(usize),
}

/// A text to show.
pub struct Source {
    /// Changes when another file or cell is shown.
    pub key: String,
    pub title: String,
    pub text: String,
    pub is_cpp: bool,
    /// A cell that runs has steps, everything else has functions and types.
    pub has_steps: bool,
    /// One step of indentation.
    pub unit: String,
}

/// What someone moves with the pointer.
#[derive(Clone)]
enum Carried {
    New(Tool),
    Name(String),
    /// Only counts for the program with this number.
    Block(usize, usize),
}

#[derive(Clone)]
struct Moving {
    what: Carried,
    title: SharedString,
}

impl Render for Moving {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::widgets::carried(self.title.clone(), cx)
    }
}

/// A field that someone writes in.
struct Writing {
    block: usize,
    part: usize,
    input: Entity<InputState>,
    before: String,
    _events: Subscription,
}

pub struct BlocksPage {
    source: Option<Source>,
    program: Option<Rc<Program>>,
    /// Counts the programs, because the numbers of blocks change with each.
    turn: usize,
    /// Too long to show.
    is_too_large: bool,
    rows: Rc<Vec<Row>>,
    sizes: Rc<Vec<Size<Pixels>>>,
    size_zoom: f32,
    /// Where closed groups start in the text.
    closed: HashSet<usize>,
    selected: Option<usize>,
    /// New blocks go after this row.
    row: usize,
    writing: Option<Writing>,
    /// Lines with something wrong, and what it is.
    problems: Vec<(usize, bool, String)>,
    message: Option<String>,
    back: Vec<(String, String)>,
    forward: Vec<(String, String)>,
    shows_tools: bool,
    width: f32,
    scroll: VirtualListScrollHandle,
    /// Long lines go beyond the right edge.
    sideways: ScrollHandle,
    /// The widest line that was drawn so far.
    widest: f32,
    /// The field that someone starts to write in has to be seen.
    reveals_field: bool,
    focus: FocusHandle,
}

impl EventEmitter<BlocksEvent> for BlocksPage {}

impl Focusable for BlocksPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Where a place is after a change of the text, or nothing if it was in the change.
fn follow(place: usize, before: &str, after: &str) -> Option<usize> {
    let same = |a: u8, b: u8| a == b;
    let (old, new) = (before.as_bytes(), after.as_bytes());
    let pairs = old.iter().zip(new);
    let start = pairs.take_while(|(a, b)| same(**a, **b)).count();
    if place < start {
        return Some(place);
    }
    let most = old.len().min(new.len()) - start;
    let pairs = old.iter().rev().zip(new.iter().rev());
    let end = pairs.take(most).take_while(|(a, b)| same(**a, **b)).count();
    (place >= old.len() - end).then(|| place + new.len() - old.len())
}

impl BlocksPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            source: None,
            program: None,
            turn: 0,
            is_too_large: false,
            rows: Rc::default(),
            sizes: Rc::default(),
            size_zoom: 0.,
            closed: HashSet::new(),
            selected: None,
            row: 0,
            writing: None,
            problems: Vec::new(),
            message: None,
            back: Vec::new(),
            forward: Vec::new(),
            shows_tools: true,
            width: 1000.,
            scroll: VirtualListScrollHandle::new(),
            sideways: ScrollHandle::new(),
            widest: 0.,
            reveals_field: false,
            focus: cx.focus_handle(),
        }
    }

    pub fn title(&self) -> String {
        match &self.source {
            Some(source) => t!("{title} as blocks", title = source.title),
            None => t("Blocks").to_owned(),
        }
    }

    /// Shows a text, at a place in it if someone asked for the blocks there.
    pub fn show(
        &mut self,
        source: Source,
        at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = self.source.take();
        let is_other = old.as_ref().is_none_or(|old| old.key != source.key);
        let is_same_text = old.as_ref().is_some_and(|old| old.text == source.text);
        if !is_other && is_same_text && at.is_none() && self.program.is_some() {
            self.source = Some(source);
            return cx.notify();
        }
        let place = at.or_else(|| {
            let old = old.as_ref().filter(|_| !is_other)?;
            let program = self.program.as_ref()?;
            let place = program.blocks.get(self.selected?)?.range.start;
            follow(place, &old.text, &source.text).or(Some(place))
        });
        let kind = self.program.as_ref().zip(self.selected);
        let kind = kind.map(|(program, block)| program.blocks[block].kind);
        self.closed = match &old {
            Some(old) if !is_other => {
                let places = self.closed.iter();
                places
                    .filter_map(|&place| follow(place, &old.text, &source.text))
                    .collect()
            }
            _ => HashSet::new(),
        };
        if is_other {
            self.back.clear();
            self.forward.clear();
            self.message = None;
            self.widest = 0.;
        }
        // A program that stands still keeps what someone writes just now.
        if !is_same_text || is_other {
            self.stop_writing(window, cx);
        }
        let role = match source.has_steps {
            true => Role::Steps,
            false => Role::File,
        };
        let program = Program::read(&source.text, source.is_cpp, role);
        self.is_too_large = program.is_err();
        self.program = program.ok().map(Rc::new);
        self.source = Some(source);
        self.turn += 1;
        self.selected = None;
        let Some(program) = self.program.clone() else {
            self.rows = Rc::default();
            return cx.notify();
        };
        if is_other {
            self.close_others(&program, place);
        }
        let exact = place.filter(|_| at.is_none()).and_then(|place| {
            let mut blocks = program.blocks.iter();
            blocks.position(|block| Some(block.kind) == kind && block.range.start == place)
        });
        let selected = exact.or_else(|| program.at(place?));
        self.arrange(cx);
        if let Some(block) = selected {
            self.select(block, cx);
        }
    }

    /// With many functions, only the one that someone came from is open.
    fn close_others(&mut self, program: &Program, place: Option<usize>) {
        const FEW: usize = 40;
        if program.rows(&HashSet::new()).len() <= FEW {
            return;
        }
        let wanted = place.and_then(|place| program.at(place));
        for block in 0..program.blocks.len() {
            let is_wanted = wanted.is_some_and(|wanted| program.is_inside(wanted, block));
            if program.blocks[block].kind == Kind::Function && !is_wanted {
                self.closed.insert(program.blocks[block].range.start);
            }
        }
    }

    /// Runs while a line is drawn.
    fn note_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if width > self.widest + 1. {
            self.widest = width;
            cx.notify();
        }
    }

    /// Runs while the field is drawn.
    fn reveal(&mut self, field: Bounds<Pixels>, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.reveals_field) {
            return;
        }
        let seen = self.sideways.bounds();
        let mut offset = self.sideways.offset();
        let space = px(16.);
        if field.right() + space > seen.right() {
            offset.x -= field.right() + space - seen.right();
        } else if field.left() - space < seen.left() {
            offset.x = (offset.x + seen.left() + space - field.left()).min(px(0.));
        } else {
            return;
        }
        self.sideways.set_offset(offset);
        cx.notify();
    }

    /// The text isn't open anymore.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.source = None;
        self.program = None;
        self.is_too_large = false;
        self.writing = None;
        self.selected = None;
        self.back.clear();
        self.forward.clear();
        self.rows = Rc::default();
        self.sizes = Rc::default();
        cx.notify();
    }

    pub fn set_problems(&mut self, problems: Vec<(usize, bool, String)>, cx: &mut Context<Self>) {
        if self.problems != problems {
            self.problems = problems;
            cx.notify();
        }
    }

    pub fn tell(&mut self, message: String, cx: &mut Context<Self>) {
        self.message = Some(message);
        cx.notify();
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let Some(program) = &self.program else { return };
        self.rows = Rc::new(program.rows(&self.closed));
        self.measure(cx);
        self.row = self.row.min(self.rows.len().saturating_sub(1));
        cx.notify();
    }

    fn measure(&mut self, cx: &App) {
        self.size_zoom = zoom(cx);
        let heights = self.rows.iter().map(|row| {
            let height = draw::height(row.what) * self.size_zoom;
            size(px(100.), px(height))
        });
        self.sizes = Rc::new(heights.collect());
    }

    /// The row that shows a block or what it is in.
    fn row_of(&self, block: usize) -> Option<usize> {
        let program = self.program.as_ref()?;
        let mut statement = program.statement(block);
        loop {
            let found = self.rows.iter().position(
                |row| matches!(row.what, What::Block(it) | What::ElseIf(it) if it == statement),
            );
            if found.is_some() {
                return found;
            }
            statement = program.statement(program.owner(statement)?);
        }
    }

    fn select(&mut self, block: usize, cx: &mut Context<Self>) {
        self.selected = Some(block);
        if let Some(row) = self.row_of(block) {
            self.row = row;
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn select_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.row = row.min(self.rows.len().saturating_sub(1));
        self.selected = match self.rows.get(self.row).map(|row| row.what) {
            Some(What::Block(block) | What::ElseIf(block) | What::Until(block)) => Some(block),
            _ => None,
        };
        self.scroll
            .scroll_to_item(self.row, ScrollStrategy::Nearest);
        self.sideways.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn set_open(&mut self, block: usize, is_open: bool, cx: &mut Context<Self>) {
        let Some(program) = &self.program else { return };
        let place = program.blocks[block].range.start;
        match is_open {
            true => self.closed.remove(&place),
            false => self.closed.insert(place),
        };
        self.arrange(cx);
    }

    /// Whether the selected block is one that another value can replace.
    fn selected_value(&self) -> Option<usize> {
        let program = self.program.as_ref()?;
        self.selected.filter(|&block| program.can_replace(block))
    }

    fn unit(&self) -> String {
        let unit = self.source.as_ref().map(|source| source.unit.clone());
        unit.unwrap_or_else(|| "    ".to_owned())
    }

    /// Shows the new text at once. The editor gets it too.
    fn finish(
        &mut self,
        answer: Result<Change, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let change = match answer {
            Ok(change) => change,
            Err(message) => {
                self.tell(message, cx);
                return false;
            }
        };
        let Some(source) = &self.source else {
            return false;
        };
        self.message = None;
        if change.text == source.text {
            self.stop_writing(window, cx);
            return true;
        }
        self.back.push((source.text.clone(), change.text.clone()));
        if self.back.len() > STEPS {
            self.back.remove(0);
        }
        self.forward.clear();
        self.put(change.text, Some(change.place), window, cx);
        true
    }

    fn put(
        &mut self,
        new: String,
        place: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = &self.source else { return };
        let before = source.text.clone();
        let source = Source {
            key: source.key.clone(),
            title: source.title.clone(),
            text: new.clone(),
            unit: source.unit.clone(),
            ..*source
        };
        self.show(source, None, window, cx);
        let program = self.program.clone();
        if let Some((program, place)) = program.zip(place) {
            let mut values = program.blocks.iter();
            // A changed value stays selected, a changed line too.
            let value =
                values.position(|block| block.kind.is_value() && block.range.start == place);
            let line = program.at(place);
            let is_line = line.is_some_and(|line| program.blocks[line].range.start == place);
            if let Some(block) = if is_line { line } else { value.or(line) } {
                self.select(block, cx);
            }
        }
        cx.emit(BlocksEvent::Change(before, new));
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_writing(window, cx);
        let from = match forward {
            true => &mut self.forward,
            false => &mut self.back,
        };
        let Some((before, after)) = from.pop() else {
            return;
        };
        let (now, new) = match forward {
            true => (&before, &after),
            false => (&after, &before),
        };
        let text = self.source.as_ref().map(|source| &source.text);
        if text != Some(now) {
            self.back.clear();
            self.forward.clear();
            self.tell(
                t("The text was changed elsewhere meanwhile. Undo it in the text.").to_owned(),
                cx,
            );
            return;
        }
        let new = new.clone();
        // Where both begin to differ is what someone wants to see.
        let place = before.bytes().zip(after.bytes());
        let mut place = place.take_while(|(a, b)| a == b).count();
        while !new.is_char_boundary(place.min(new.len())) {
            place -= 1;
        }
        match forward {
            true => self.back.push((before, after)),
            false => self.forward.push((before, after)),
        }
        self.message = None;
        self.put(new, None, window, cx);
        if let Some(block) = self.program.as_ref().and_then(|program| program.at(place)) {
            self.select(block, cx);
        }
    }

    fn add(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(program) = self.program.clone() else {
            return;
        };
        if tool.group() == clover_blocks::Group::Values {
            let Some(value) = self.selected_value() else {
                return self.tell(t("Choose a value in a block first.").to_owned(), cx);
            };
            let start = program.start_of(tool, &program.names_at(value), Role::Steps);
            let answer = program.set_value(value, &start.text);
            self.finish(answer, window, cx);
            return;
        }
        let Some(row) = self.rows.get(self.row) else {
            return;
        };
        let Some((list, mut at)) = program.after(row.what, &self.closed) else {
            return;
        };
        let to = &program.lists[list];
        // What comes after `return` never runs.
        if at == to.items.len()
            && at > 0
            && program.blocks[to.items[at - 1]].kind == Kind::Return
            && tool != Tool::Case
        {
            at -= 1;
        }
        self.put_block(&Carried::New(tool), list, at, window, cx);
    }

    fn put_block(
        &mut self,
        what: &Carried,
        list: usize,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(program) = self.program.clone() else {
            return;
        };
        let unit = self.unit();
        let answer = match *what {
            Carried::New(tool) => {
                let role = program.lists[list].role;
                match clover_blocks::tools(role, program.is_cpp).any(|it| it == tool) {
                    true => program.add(tool, list, at, &unit),
                    false => Err(t!("“{title}” can't be there.", title = tool.title())),
                }
            }
            Carried::Block(block, turn) if turn == self.turn => {
                match program.can_move(block, list, at) {
                    true => program.move_to(block, list, at, &unit),
                    // Someone put it back where it was.
                    false => return,
                }
            }
            Carried::Block(..) => return,
            Carried::Name(_) => Err(t("A name goes into a value of a block.").to_owned()),
        };
        let is_new = matches!(what, Carried::New(tool) if *tool != Tool::Main);
        if self.finish(answer, window, cx) && is_new {
            self.write_first(window, cx);
        }
    }

    fn drop_on_row(
        &mut self,
        moving: &Moving,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.program.as_ref().zip(self.rows.get(row));
        let place = place.and_then(|(program, row)| program.after(row.what, &self.closed));
        if let Some((list, at)) = place {
            self.put_block(&moving.what, list, at, window, cx);
        }
    }

    fn drop_on_value(
        &mut self,
        moving: &Moving,
        value: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(program) = self.program.clone() else {
            return;
        };
        let words = match &moving.what {
            Carried::Name(name) => name.clone(),
            Carried::New(tool) if tool.group() == clover_blocks::Group::Values => {
                let names = program.names_at(value);
                program.start_of(*tool, &names, Role::Steps).text
            }
            _ => return self.tell(t("Only a value fits there.").to_owned(), cx),
        };
        let answer = program.set_value(value, &words);
        self.finish(answer, window, cx);
    }

    fn use_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((program, value)) = self.program.clone().zip(self.selected_value()) else {
            return self.tell(t("Choose a value in a block first.").to_owned(), cx);
        };
        self.finish(program.set_value(value, name), window, cx);
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((program, block)) = self.program.clone().zip(self.selected) {
            self.finish(program.remove(block), window, cx);
        }
    }

    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((program, block)) = self.program.clone().zip(self.selected) {
            let answer = program.duplicate(block, &self.unit());
            self.finish(answer, window, cx);
        }
    }

    fn shift(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((program, block)) = self.program.clone().zip(self.selected) else {
            return;
        };
        let block = program.statement(block);
        if let Some((list, at)) = program.neighbor(block, down)
            && program.can_move(block, list, at)
        {
            let answer = program.move_to(block, list, at, &self.unit());
            self.finish(answer, window, cx);
        }
    }

    fn open_text(&self, block: usize, cx: &mut Context<Self>) {
        if let Some(program) = &self.program {
            cx.emit(BlocksEvent::Open(program.blocks[block].range.clone()));
        }
    }

    // Writing

    fn write(&mut self, block: usize, part: usize, window: &mut Window, cx: &mut Context<Self>) {
        // What was written elsewhere comes first, and can change the numbers.
        let turn = self.turn;
        if !self.finish_writing(window, cx) || turn != self.turn {
            return;
        }
        let Some(program) = self.program.clone() else {
            return;
        };
        let Some(Part::Field(field)) = program.blocks[block].parts.get(part) else {
            return;
        };
        let before = program.words(&field.range).to_owned();
        // Comments and code of many lines are better in the text.
        if before.contains('\n') {
            return self.open_text(block, cx);
        }
        self.select(block, cx);
        let words = before.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(words));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                if this.finish_writing(window, cx) {
                    window.focus(&this.focus, cx);
                    // The next block can follow at once.
                    let line = this.program.as_ref().zip(this.selected);
                    if let Some(line) = line.map(|(program, block)| program.statement(block)) {
                        this.select(line, cx);
                    }
                }
            }
            InputEvent::Blur => {
                if !this.finish_writing(window, cx) {
                    this.stop_writing(window, cx);
                }
            }
            InputEvent::Change => cx.notify(),
            InputEvent::Focus => {}
        });
        self.reveals_field = true;
        self.writing = Some(Writing {
            block,
            part,
            input,
            before,
            _events: events,
        });
        cx.notify();
    }

    fn stop_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(writing) = self.writing.take() {
            let is_inside = writing.input.read(cx).focus_handle(cx).is_focused(window);
            if is_inside {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    /// Takes what someone wrote. Without a right answer the field stays open.
    fn finish_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(writing) = &self.writing else {
            return true;
        };
        let (block, part) = (writing.block, writing.part);
        let words = writing.input.read(cx).value().to_string();
        if words == writing.before {
            self.message = None;
            self.stop_writing(window, cx);
            return true;
        }
        let Some(program) = self.program.clone() else {
            return true;
        };
        let Some(Part::Field(field)) = program.blocks[block].parts.get(part) else {
            return true;
        };
        if field.control == Control::Name {
            let name = words.trim().to_owned();
            let is_name = name.chars().enumerate().all(|(at, it)| {
                it == '_' || it.is_alphabetic() || (at > 0 && it.is_alphanumeric())
            });
            if name.is_empty() || !is_name {
                self.tell(
                    t("A name has letters, digits and _, and starts with a letter.").to_owned(),
                    cx,
                );
                return false;
            }
            if program.is_unused(block) {
                return self.finish(program.set_field(block, part, &name), window, cx);
            }
            let place = field.range.start;
            self.message = None;
            self.stop_writing(window, cx);
            cx.emit(BlocksEvent::Rename(place, name));
            return true;
        }
        self.finish(program.set_field(block, part, &words), window, cx)
    }

    /// Starts with the field that most people change: the name of a variable, the words
    /// of a `printf`. Tab leads to the others.
    fn write_first(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((program, chosen)) = self.program.clone().zip(self.selected) else {
            return false;
        };
        let fields = self.fields_of(chosen);
        let is_liked = |&&(block, part): &&(usize, usize)| {
            let own = &program.blocks[block];
            let Part::Field(field) = &own.parts[part] else {
                return false;
            };
            field.control != Control::Type && (own.kind != Kind::Print || block != chosen)
        };
        let first = fields.iter().find(is_liked).or(fields.first());
        let Some(&(block, part)) = first else {
            return false;
        };
        self.write(block, part, window, cx);
        true
    }

    /// Does what a command of the window means here.
    pub fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match command {
            Command::Undo => self.step(false, window, cx),
            Command::Redo => self.step(true, window, cx),
            Command::DuplicateLine => self.duplicate(window, cx),
            Command::MoveLineUp => self.shift(false, window, cx),
            Command::MoveLineDown => self.shift(true, window, cx),
            Command::Rename => return self.write_first(window, cx),
            _ => return false,
        }
        true
    }

    /// Goes to the next field of the same row, or of the one below.
    fn write_next(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.writing.as_ref().and_then(|writing| {
            let program = self.program.as_ref()?;
            let statement = program.statement(writing.block);
            let fields = self.fields_of(statement);
            let now = fields
                .iter()
                .position(|it| *it == (writing.block, writing.part))?;
            Some((self.row, now))
        });
        if !self.finish_writing(window, cx) {
            return;
        }
        let Some((row, now)) = place else { return };
        let statement = match self.rows.get(row).map(|row| row.what) {
            Some(What::Block(block) | What::ElseIf(block)) => block,
            _ => return,
        };
        let fields = self.fields_of(statement);
        let next = match back {
            true => now.checked_sub(1),
            false => Some(now + 1),
        };
        match next.and_then(|next| fields.get(next)) {
            Some(&(block, part)) => self.write(block, part, window, cx),
            None => window.focus(&self.focus, cx),
        }
    }

    /// The fields of one line that take words, in the order of the text.
    fn fields_of(&self, block: usize) -> Vec<(usize, usize)> {
        fn visit(program: &Program, block: usize, found: &mut Vec<(usize, usize)>) {
            for (index, part) in program.blocks[block].parts.iter().enumerate() {
                match part {
                    Part::Field(field) if field.control != Control::Operator => {
                        found.push((block, index));
                    }
                    Part::Field(_) => {}
                    Part::Input { value, .. } => visit(program, *value, found),
                    Part::List(list) if !program.lists[*list].role.has_lines() => {
                        for &item in &program.lists[*list].items {
                            visit(program, item, found);
                        }
                    }
                    Part::List(_) => {}
                }
            }
        }
        let mut found = Vec::new();
        if let Some(program) = &self.program {
            visit(program, block, &mut found);
        }
        found
    }

    // Keys

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let is_command = modifiers.secondary(cx);
        if !self.focus.is_focused(window) {
            match key {
                "escape" => {
                    self.message = None;
                    self.stop_writing(window, cx);
                }
                _ => return,
            }
            return cx.stop_propagation();
        }
        let group = self.selected.filter(|&block| {
            let program = self.program.as_ref();
            program.is_some_and(|program| program.is_group(block))
        });
        match key {
            "z" if is_command => self.step(modifiers.shift, window, cx),
            "y" if is_command => self.step(true, window, cx),
            _ if is_command => return,
            _ if modifiers.alt => return,
            "up" => {
                let rows = (0..self.row).rev();
                let row = self.next_row(rows);
                self.select_row(row.unwrap_or(0), cx);
            }
            "down" => {
                let row = self.next_row(self.row + 1..self.rows.len());
                self.select_row(row.unwrap_or(self.row), cx);
            }
            "home" => self.select_row(0, cx),
            "end" => self.select_row(self.rows.len(), cx),
            "left" | "right" if group.is_some() => {
                let is_open = key == "right";
                if let Some(block) = group {
                    self.set_open(block, is_open, cx);
                    self.select(block, cx);
                }
            }
            "enter" => {
                if !self.write_first(window, cx) {
                    return;
                }
            }
            "delete" | "backspace" => self.remove(window, cx),
            "escape" => {
                self.message = None;
                let program = self.program.as_ref();
                let outer = program.zip(self.selected).and_then(|(program, block)| {
                    program.blocks[block]
                        .kind
                        .is_value()
                        .then(|| program.owner(block))?
                });
                self.selected = outer;
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Lines that only close something are skipped.
    fn next_row(&self, mut rows: impl Iterator<Item = usize>) -> Option<usize> {
        rows.find(|&row| !matches!(self.rows[row].what, What::End(_)))
    }

    // Drawing

    fn render_bar(&self, is_wide: bool, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let can_change = self.selected.is_some();
        let line = |on: bool, button: Stateful<Div>| match on {
            true => button,
            false => button.opacity(0.4),
        };
        let gap = || div().w(u(1.)).h(u(16.)).mx(u(4.)).bg(c(look.line));
        let title = self.source.as_ref().map(|source| source.title.clone());
        crate::pages::bar(cx)
            .gap(u(2.))
            .when(is_wide, |bar| {
                bar.child(
                    icon_button(
                        "show-tools",
                        "blocks",
                        t("Show or hide the blocks to add"),
                        cx,
                    )
                    .when(self.shows_tools, |button| button.bg(c(look.pick)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shows_tools = !this.shows_tools;
                        cx.notify();
                    })),
                )
                .child(gap())
            })
            .child(
                text(title.unwrap_or_default(), 13., look.soft)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(
                line(
                    !self.back.is_empty(),
                    icon_button(
                        "undo-block",
                        "undo-2",
                        t("Undo the last change of a block"),
                        cx,
                    ),
                )
                .on_click(cx.listener(|this, _, window, cx| this.step(false, window, cx))),
            )
            .child(
                line(
                    !self.forward.is_empty(),
                    icon_button("redo-block", "redo-2", t("Do it again"), cx),
                )
                .on_click(cx.listener(|this, _, window, cx| this.step(true, window, cx))),
            )
            .child(gap())
            .child(
                line(
                    can_change,
                    icon_button("block-up", "arrow-up", t("Move the block up (Alt+Up)"), cx),
                )
                .on_click(cx.listener(|this, _, window, cx| this.shift(false, window, cx))),
            )
            .child(
                line(
                    can_change,
                    icon_button(
                        "block-down",
                        "arrow-down",
                        t("Move the block down (Alt+Down)"),
                        cx,
                    ),
                )
                .on_click(cx.listener(|this, _, window, cx| this.shift(true, window, cx))),
            )
            .child(
                line(
                    can_change,
                    icon_button("copy-block", "copy", t("Add the block once more"), cx),
                )
                .on_click(cx.listener(|this, _, window, cx| this.duplicate(window, cx))),
            )
            .child(
                line(
                    can_change,
                    icon_button("remove-block", "trash", t("Delete the block (Delete)"), cx),
                )
                .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx))),
            )
            .child(gap())
            .child(
                icon_button("block-text", "file-text", t("Show it in the text"), cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        let block = this.selected.or(match this.program {
                            Some(ref program) if !program.blocks.is_empty() => Some(0),
                            _ => None,
                        });
                        if let Some(block) = block {
                            this.open_text(block, cx);
                        }
                    }),
                ),
            )
    }

    fn render_foot(&self, cx: &App) -> Div {
        let look = look(cx).clone();
        let is_wrong = self.message.is_some();
        let words = match (&self.message, self.selected_value(), &self.program) {
            (Some(message), ..) => message.clone(),
            (_, Some(_), _) => t(
                "Write a value, or choose one from the list. Any expression works, such as a * 2.",
            )
            .to_owned(),
            (.., Some(program)) if program.blocks.is_empty() => {
                t("Choose a block to begin. Main is where a program starts.").to_owned()
            }
            _ => t("New blocks go below the chosen line. Drag blocks to move them.").to_owned(),
        };
        let color = if is_wrong { look.warn } else { look.muted };
        row()
            .flex_none()
            .min_h(u(30.))
            .px(u(12.))
            .py(u(5.))
            .gap(u(8.))
            .border_t_1()
            .border_color(c(look.edge))
            .when(is_wrong, |foot| {
                foot.child(icon("triangle-alert", 13., look.warn))
            })
            .child(paragraph(words, 12., color).flex_1().min_w_0())
    }
}

impl Render for BlocksPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.size_zoom != zoom(cx) {
            self.measure(cx);
        }
        let look = look(cx).clone();
        let is_wide = self.width >= WIDE;
        let this = cx.entity();
        let known = self.width;
        let measure = canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width) / zoom(cx);
                if (width - known).abs() > 1. {
                    this.update(cx, |this, cx| {
                        this.width = width;
                        cx.notify();
                    });
                }
            },
            |_, (), _, _| {},
        );
        let rows = self.program.is_some().then(|| {
            v_virtual_list(
                cx.entity(),
                "block-rows",
                self.sizes.clone(),
                |this, range, _, cx| range.map(|row| this.render_row(row, cx)).collect(),
            )
            .track_scroll(&self.scroll)
            .size_full()
        });
        let rows = rows.map(|rows| {
            let wide = div().h_full().min_w_full().w(u(self.widest)).child(rows);
            div()
                .id("block-lines")
                .size_full()
                .overflow_x_scroll()
                .track_scroll(&self.sideways)
                .child(wide)
        });
        let missing = self.is_too_large.then(|| {
            row().size_full().justify_center().child(text(
                t("This text is too long for blocks. You can still edit it as text."),
                13.,
                look.muted,
            ))
        });
        let tools = (is_wide && self.shows_tools).then(|| self.render_tools(cx));
        column()
            .id("blocks")
            .size_full()
            .bg(c(look.bg))
            .relative()
            .on_key_down(cx.listener(Self::on_key))
            // A field would write a tab.
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                this.write_next(false, window, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                cx.stop_propagation();
                this.write_next(true, window, cx);
            }))
            .child(measure.absolute().size_full())
            .child(self.render_bar(is_wide, cx))
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .children(tools)
                    .child(
                        div()
                            .id("block-list")
                            .track_focus(&self.focus)
                            .role(gpui_kit::Role::Tree)
                            .aria_label(t("The program as blocks"))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .relative()
                            .overflow_hidden()
                            .children(rows)
                            .children(missing)
                            .vertical_scrollbar(&self.scroll)
                            .horizontal_scrollbar(&self.sideways),
                    ),
            )
            .child(self.render_foot(cx))
    }
}

/// Whether a block belongs to a list where its place can change.
fn has_line(program: &Program, block: usize) -> bool {
    matches!(program.blocks[block].home, Home::List(list, _) if program.lists[list].role.has_lines())
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::follow;

    #[test]
    fn follows_a_place_through_a_change() {
        assert_eq!(follow(1, "abcdef", "abXcdef"), Some(1));
        assert_eq!(follow(4, "abcdef", "abXcdef"), Some(5));
        assert_eq!(follow(3, "abcdef", "abf"), None);
        assert_eq!(follow(5, "abcdef", "abf"), Some(2));
        assert_eq!(follow(2, "aaa", "aaaa"), Some(2));
    }
}
