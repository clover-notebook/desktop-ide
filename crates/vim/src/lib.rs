//! The keys of Vim, without a window: modes, motions, operators, registers, macros and
//! the command line.
//!
//! An editor passes every key to [`Vim::key`] together with a [`Look`] at its text, and
//! applies the [`Outcome`]. While people type in Insert mode the editor writes by
//! itself, so that completion and closing brackets work as always. What they typed is
//! found when they leave the mode, and can then be repeated.

mod around;
mod command;
mod ex;
mod insert;
mod key;
mod motion;
mod objects;
mod operator;
mod put;
mod registers;
mod search;
mod session;
mod text;
mod visual;
mod words;

use std::collections::{HashMap, VecDeque};
use std::ops::Range;

use command::Command;
pub use key::{Key, read, write};
use registers::Registers;
use session::Session;

/// How a selection, a motion or the text in a register is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Char,
    Line,
    Block,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Replace,
    Visual(Shape),
}

/// What the editor shows and how it writes.
pub struct Look<'a> {
    pub text: &'a str,
    pub selection: Range<usize>,
    /// The cursor is at the start of the selection.
    pub is_reversed: bool,
    /// The first row on the screen and the one after the last.
    pub screen: Range<usize>,
    pub tab: usize,
    /// What one step of indentation is, such as four spaces.
    pub indent: &'a str,
    /// What starts a comment, such as `//`.
    pub comment: &'a str,
    pub clipboard: &'a dyn Fn() -> Option<String>,
}

/// Replaces a part of the text. Each edit counts on those before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// Where the line of the cursor should be on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    Top,
    Middle,
    Bottom,
    /// By a number of lines, down if positive.
    By(isize),
}

/// What only the program around the editor can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Undo(usize),
    Redo(usize),
    Save,
    SaveAll,
    /// Closes the file, also with unsaved changes if forced.
    Close {
        is_forced: bool,
    },
    CloseAll {
        is_forced: bool,
    },
    SaveAndClose,
    SaveAndCloseAll,
    /// A file by its path, from the folder of the project.
    Open(String),
    /// The file that is named under the cursor.
    OpenNamed,
    NextTab,
    PreviousTab,
    Tab(usize),
    SplitRight,
    SplitDown,
    /// To the editor on one side: `h`, `j`, `k`, `l`, or `w` for the next.
    Side(char),
    Definition,
    Declaration,
    References,
    Rename,
    Explain,
    /// Formats these rows, both included.
    Format(usize, usize),
    /// Folds as after `z`: `a`, `o`, `c`, `R` or `M`.
    Fold(char),
    Complete,
    Back,
    Forward,
    NextProblem {
        is_back: bool,
    },
    NextChange {
        is_back: bool,
    },
    /// `:set` with an option that belongs to the editor, such as `nowrap`.
    Set(String),
    ClearHighlight,
}

#[derive(Debug, Default)]
pub struct Outcome {
    /// Otherwise the key is for the editor or for the program around it.
    pub is_taken: bool,
    /// One step for Undo.
    pub edits: Vec<Edit>,
    pub ask: Option<Ask>,
    pub scroll: Option<Scroll>,
    /// For the clipboard.
    pub copied: Option<String>,
    pub message: Option<String>,
    /// More keys of a macro wait until this is applied. Then call [`Vim::go_on`].
    pub has_more: bool,
}

/// What all editors share, such as the registers.
#[derive(Default)]
pub struct Vim {
    registers: Registers,
    queue: VecDeque<Next>,
    /// Which register the keys go to, and the keys so far.
    recording: Option<(char, Vec<Key>)>,
    last_macro: Option<char>,
    last_find: Option<Find>,
    pattern: Option<Pattern>,
    last_change: Option<Change>,
    last_substitution: Option<ex::Substitution>,
    history: [Vec<String>; 2],
    /// Copies and cuts also go to the clipboard, and `p` takes from it.
    pub uses_clipboard: bool,
    ignores_case: bool,
    is_smart: bool,
}

struct Next {
    key: Key,
    /// Someone pressed it now, it doesn't come from a macro.
    is_live: bool,
}

/// `f`, `F`, `t` or `T`
#[derive(Clone, Copy)]
struct Find {
    letter: char,
    is_back: bool,
    is_before: bool,
}

struct Pattern {
    text: String,
    is_back: bool,
    is_shown: bool,
}

/// What `.` does again.
#[derive(Clone)]
struct Change {
    command: Command,
    inserted: String,
    extent: Option<visual::Extent>,
}

/// What each editor has for itself.
#[derive(Default)]
pub struct Local {
    pub mode: Mode,
    cursor: usize,
    anchor: usize,
    /// A block reaches to the end of each of its lines.
    to_ends: bool,
    /// The last column of a block that `.` selects, where no line may reach.
    right: Option<usize>,
    want: Option<Want>,
    pending: Vec<Key>,
    prompt: Option<Prompt>,
    confirm: Option<ex::Confirm>,
    insertion: Option<insert::Insertion>,
    /// Back to this mode after one command, as with `<C-o>`.
    once: Option<Mode>,
    marks: HashMap<char, usize>,
    jumps: Vec<usize>,
    jump: usize,
    changes: Vec<usize>,
    change: usize,
    last_visual: Option<(Shape, usize, usize, bool)>,
    /// The selection that the editor got from us. Another one comes from the mouse.
    shown: Option<Range<usize>>,
}

/// The column that `j` and `k` try to keep.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Column(usize),
    End,
}

/// The line at the bottom, for `:`, `/` and `?`.
#[derive(Clone)]
struct Prompt {
    sign: char,
    text: String,
    /// The keys before it, such as `d` in `d/word`.
    keys: Vec<Key>,
    /// Where in the history it is, counted from the end.
    past: usize,
}

impl Vim {
    /// Takes one key that someone pressed.
    pub fn key(&mut self, key: Key, me: &mut Local, look: &Look) -> Outcome {
        self.queue.clear();
        self.queue.push_back(Next { key, is_live: true });
        self.go_on(me, look)
    }

    /// Goes on with the keys that wait, or only notices a selection from the mouse.
    pub fn go_on(&mut self, me: &mut Local, look: &Look) -> Outcome {
        Session::new(self, me, look).run()
    }

    /// The register of the macro that is being recorded.
    pub fn recording(&self) -> Option<char> {
        self.recording.as_ref().map(|(name, _)| *name)
    }

    /// What is in a register.
    pub fn text_of(&self, register: char) -> Option<&str> {
        self.registers
            .get(register)
            .map(|found| found.text.as_str())
    }

    /// The pattern whose places should be marked in the text.
    pub fn shown_pattern(&self) -> Option<regex::Regex> {
        let pattern = self.pattern.as_ref().filter(|pattern| pattern.is_shown)?;
        self.compile(&pattern.text).ok()
    }

    fn compile(&self, pattern: &str) -> Result<regex::Regex, String> {
        let has_upper = pattern.chars().any(char::is_uppercase);
        let ignores = self.ignores_case && !(self.is_smart && has_upper);
        search::compile(&format!("{}{pattern}", if ignores { r"\c" } else { "" }))
    }
}

impl Local {
    /// Where the cursor is drawn.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Whether keys go to the text as they are typed.
    pub fn is_typing(&self) -> bool {
        self.mode == Mode::Insert && self.prompt.is_none() && self.confirm.is_none()
    }

    /// What is being typed: a command such as `2d`, the line after `:`, or a question.
    pub fn typed(&self) -> String {
        match &self.prompt {
            Some(prompt) => format!("{}{}", prompt.sign, prompt.text),
            None => match &self.confirm {
                Some(confirm) => confirm.question(),
                None => write(&self.pending),
            },
        }
    }

    /// The place that `:s` with `c` asks about.
    pub fn asked(&self) -> Option<Range<usize>> {
        self.confirm.as_ref().map(ex::Confirm::place)
    }

    pub fn is_asking(&self) -> bool {
        self.prompt.is_some() || self.confirm.is_some()
    }

    /// The selections to show, and whether the cursor is at their start.
    pub fn selections(&self, text: &str, tab: usize) -> (Vec<Range<usize>>, bool) {
        let is_back = self.cursor < self.anchor;
        let (first, last) = (self.cursor.min(self.anchor), self.cursor.max(self.anchor));
        let range = match self.mode {
            Mode::Visual(Shape::Char) => first..text::after(text, last),
            Mode::Visual(Shape::Line) => text::line_start(text, first)..text::line_end(text, last),
            Mode::Visual(Shape::Block) => {
                let block = visual::Block::of(text, self.anchor, self.cursor, self.to_ends, tab);
                return (block.ranges(text, tab), is_back);
            }
            _ => self.cursor..self.cursor,
        };
        let ranges = std::iter::once(range).collect();
        (ranges, is_back)
    }
}
