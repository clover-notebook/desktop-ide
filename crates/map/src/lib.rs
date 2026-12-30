//! A map of the code: its functions, what calls what, and which variables they use. It
//! comes from the text alone, so it is also there for code that can't be compiled.

mod declarations;
pub mod drawing;
pub mod layout;
mod link;
pub mod names;
mod read;
mod steps;
pub mod unused;

use clover_words::t;
use std::path::PathBuf;
use std::sync::Arc;

/// A file of the project, or a cell of a notebook.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub text: Arc<str>,
    pub is_cpp: bool,
    /// Cells of one notebook are one program and follow each other.
    pub cell: Option<Cell>,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub notebook: PathBuf,
    /// Counted from 1.
    pub number: usize,
    /// It has only declarations, which come before all other cells.
    pub declares: bool,
}

/// A part of a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    /// Its number in `Map::sources`.
    pub source: usize,
    pub start: usize,
    pub end: usize,
    /// Counted from 1.
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Function,
    Lambda,
    /// Declared here, but nobody knows where its code is.
    Prototype,
    Cell,
    Global,
    Parameter,
    Local,
    Macro,
    /// Of a library.
    External,
    /// Several things have this name, and the text doesn't tell which is meant.
    Unclear,
    /// Called through a pointer, so only a run shows what.
    Pointer,
}

#[derive(Clone, Debug)]
pub struct Symbol {
    pub name: String,
    pub kind: Kind,
    /// Such as `int load(int crates)`.
    pub declaration: String,
    /// The comment beside it.
    pub documentation: Option<String>,
    pub place: Option<Place>,
    /// Where else it is declared, such as in a header.
    pub also_at: Vec<Place>,
    /// The function or cell of a parameter or a variable.
    pub owner: Option<usize>,
    pub steps: Vec<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    Declare,
    Test,
    Loop,
    Case,
    Else,
    Return,
    Jump,
    Call,
    Other,
}

/// A statement, in the order of the text. Nobody knows here whether it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub kind: StepKind,
    pub depth: usize,
    pub place: Place,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LinkKind {
    Call,
    /// Through a variable that holds a function.
    PointerCall,
    Use,
    Write,
    Address,
}

impl LinkKind {
    pub fn is_call(self) -> bool {
        matches!(self, Self::Call | Self::PointerCall)
    }
}

/// One place where something is called or used.
#[derive(Clone, Debug)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub kind: LinkKind,
    pub place: Place,
    /// Which parameter gets which expression.
    pub inputs: Vec<(usize, Place)>,
}

#[derive(Clone, Debug, Default)]
pub struct Map {
    pub sources: Vec<Source>,
    pub symbols: Vec<Symbol>,
    pub links: Vec<Link>,
    /// Some of the text couldn't be understood.
    pub is_incomplete: bool,
}

/// Shown parts of the code are never longer.
const LONGEST: usize = 240;

impl Map {
    /// Takes a moment for a large project.
    pub fn read(sources: Vec<Source>) -> Self {
        // Deep code needs a deep stack.
        std::thread::scope(|scope| {
            let read = || link::link(read::read(&sources));
            let thread = std::thread::Builder::new().stack_size(64 * 1024 * 1024);
            let found = thread.spawn_scoped(scope, read).map(|thread| thread.join());
            match found {
                Ok(Ok(found)) => Self {
                    symbols: found.symbols,
                    links: found.links,
                    is_incomplete: found.is_incomplete,
                    sources: Vec::new(),
                },
                _ => Self {
                    is_incomplete: true,
                    ..Self::default()
                },
            }
        })
        .with(sources)
    }

    fn with(mut self, sources: Vec<Source>) -> Self {
        self.sources = sources;
        self
    }

    /// The code at a place, on one line and not too long.
    pub fn text(&self, place: Place) -> String {
        let text = self.sources.get(place.source).map(|source| &source.text);
        one_line(
            text.and_then(|text| text.get(place.start..place.end))
                .unwrap_or(""),
        )
    }

    /// The whole line of a place.
    pub fn line(&self, place: Place) -> String {
        let Some(source) = self.sources.get(place.source) else {
            return String::new();
        };
        let before = source.text.get(..place.start).unwrap_or("");
        let after = source.text.get(place.start..).unwrap_or("");
        let start = before.rfind('\n').map_or(0, |at| at + 1);
        let end = after
            .find('\n')
            .map_or(source.text.len(), |at| place.start + at);
        one_line(&source.text[start..end])
    }

    /// The block that shows this symbol.
    pub fn card_of(&self, symbol: usize) -> usize {
        self.symbols[symbol].owner.unwrap_or(symbol)
    }

    /// The symbol that is named at a place of a source, or the function around it.
    pub fn at(&self, source: usize, offset: usize) -> Option<usize> {
        let has =
            |place: &Place| place.source == source && (place.start..=place.end).contains(&offset);
        let declared = self.symbols.iter().enumerate().find(|(_, it)| {
            // The place of a cell says only where it begins.
            it.kind != Kind::Cell && it.place.iter().chain(&it.also_at).any(has)
        });
        if let Some((symbol, _)) = declared {
            return Some(symbol);
        }
        if let Some(link) = self.links.iter().find(|link| has(&link.place)) {
            return Some(link.to);
        }
        let around = self.symbols.iter().enumerate().filter_map(|(symbol, it)| {
            let start = it.place.filter(|place| place.source == source)?.start;
            let end = it.steps.iter().map(|step| step.place.end).max()?;
            (start..=end)
                .contains(&offset)
                .then_some((symbol, end - start))
        });
        around
            .min_by_key(|(_, length)| *length)
            .map(|(symbol, _)| symbol)
    }

    /// What a function gives back, as it is written.
    pub fn result(&self, symbol: usize) -> Option<String> {
        let steps = self.symbols[symbol].steps.iter();
        let mut exits = steps.filter(|step| step.kind == StepKind::Return);
        let first = exits.next()?;
        let others = exits.count();
        if others > 0 {
            return Some(t!("{count} return statements", count = others + 1));
        }
        let text = self.text(first.place);
        let value = text.strip_prefix("return")?.trim().trim_end_matches(';');
        (!value.is_empty()).then(|| value.trim().to_owned())
    }

    /// Where someone would begin to read, in the sources that count.
    pub fn entry(&self, counts: impl Fn(usize) -> bool) -> Option<usize> {
        let find = |kind: Kind, name: Option<&str>| {
            self.symbols.iter().position(|it| {
                it.kind == kind
                    && name.is_none_or(|name| it.name == name)
                    && it.place.is_some_and(|place| counts(place.source))
            })
        };
        find(Kind::Function, Some("main"))
            .or_else(|| find(Kind::Cell, None))
            .or_else(|| find(Kind::Function, None))
    }
}

/// Spaces and new lines become one space.
fn one_line(text: &str) -> String {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
        if line.len() > LONGEST {
            let cut = line.floor_char_boundary(LONGEST);
            line.truncate(cut);
            line.push('…');
            break;
        }
    }
    line
}
