//! Code as blocks that people can change without typing it. The text stays the only copy:
//! blocks are read from it, and each change of a block is a change of the text.

mod change;
mod names;
mod read;
mod rows;
mod tools;

use std::ops::Range;

pub use change::Change;
pub use names::{Known, Sort};
pub use rows::{Row, What};
pub use tools::{Group, Tool, tools};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Include,
    Define,
    /// `#if` and its relatives.
    Condition,
    Function,
    Record,
    Enum,
    Namespace,
    Parameter,
    Variable,
    Array,
    Assign,
    Change,
    Call,
    Print,
    Read,
    If,
    While,
    For,
    Each,
    Do,
    Switch,
    Case,
    Return,
    Break,
    Continue,
    /// Braces without anything before them.
    Scope,
    Comment,
    /// Anything that has no block of its own.
    Code,
    Number,
    Text,
    Name,
    Operation,
    Compare,
    Logic,
    Unary,
    Result,
    Lookup,
    List,
    Choose,
    Expression,
}

impl Kind {
    pub fn is_value(self) -> bool {
        use Kind::*;
        matches!(
            self,
            Number
                | Text
                | Name
                | Operation
                | Compare
                | Logic
                | Unary
                | Result
                | Lookup
                | List
                | Choose
                | Expression
        )
    }
}

/// What someone can write into a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// The name of something that is declared here. Its uses have to change too.
    Name,
    Type,
    Operator,
    /// Between quotation marks.
    Text,
    /// A whole value, which can become any other one.
    Value,
    Plain,
    /// Whole lines.
    Code,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub label: &'static str,
    pub range: Range<usize>,
    pub control: Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Functions, types and global variables.
    File,
    /// What a structure or class has.
    Members,
    Steps,
    Cases,
    Parameters,
    Arguments,
    /// Values between `<<` or `>>`.
    Stream,
}

impl Role {
    /// Whether each item has its own line.
    pub fn has_lines(self) -> bool {
        matches!(self, Self::File | Self::Members | Self::Steps | Self::Cases)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    pub role: Role,
    /// `Then`, `Else` or nothing where it is clear.
    pub label: &'static str,
    /// Between the braces, or the only statement where there are none.
    pub range: Range<usize>,
    pub is_braced: bool,
    pub owner: Option<usize>,
    pub items: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Field(Field),
    /// A place for one value.
    Input {
        label: &'static str,
        value: usize,
    },
    List(usize),
}

/// Where a block belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    /// In this list, at this place.
    List(usize, usize),
    /// In an input of this block.
    Input(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub range: Range<usize>,
    /// From 1.
    pub line: usize,
    pub parts: Vec<Part>,
    pub home: Home,
}

/// All blocks of a text. Numbers of blocks and lists only count for this text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub text: String,
    pub is_cpp: bool,
    pub blocks: Vec<Block>,
    /// The first one is the whole text.
    pub lists: Vec<List>,
    /// Places that the grammar doesn't understand.
    pub mistakes: usize,
}

/// Too many blocks to look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLarge;

impl Program {
    /// Reads a text. `role` is `File`, or `Steps` for a cell of a notebook that runs.
    pub fn read(text: &str, is_cpp: bool, role: Role) -> Result<Self, TooLarge> {
        read::read(text, is_cpp, role)
    }

    pub fn words(&self, range: &Range<usize>) -> &str {
        &self.text[range.clone()]
    }

    pub fn fields(&self, block: usize) -> impl Iterator<Item = &Field> {
        self.blocks[block]
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::Field(field) => Some(field),
                _ => None,
            })
    }

    pub fn lists_of(&self, block: usize) -> impl Iterator<Item = usize> {
        self.blocks[block]
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::List(list) => Some(*list),
                _ => None,
            })
    }

    pub fn field(&self, block: usize, label: &str) -> Option<&str> {
        let field = self.fields(block).find(|field| field.label == label)?;
        Some(self.words(&field.range))
    }

    pub fn name(&self, block: usize) -> Option<&str> {
        self.field(block, "Name").filter(|name| !name.is_empty())
    }

    pub fn owner(&self, block: usize) -> Option<usize> {
        match self.blocks[block].home {
            Home::List(list, _) => self.lists[list].owner,
            Home::Input(block) => Some(block),
        }
    }

    /// The block with a line of its own that has this one.
    pub fn statement(&self, mut block: usize) -> usize {
        loop {
            if let Home::List(list, _) = self.blocks[block].home
                && self.lists[list].role.has_lines()
            {
                return block;
            }
            match self.owner(block) {
                Some(owner) => block = owner,
                None => return block,
            }
        }
    }

    pub fn is_inside(&self, block: usize, outer: usize) -> bool {
        std::iter::successors(Some(block), |&block| self.owner(block)).any(|it| it == outer)
    }

    /// The innermost statement at a place, or the one before it.
    pub fn at(&self, offset: usize) -> Option<usize> {
        let mut found = None;
        let mut list = 0;
        loop {
            let items = &self.lists[list].items;
            let next = items
                .iter()
                .rev()
                .find(|&&item| self.blocks[item].range.start <= offset);
            let Some(&item) = next else { return found };
            if found.is_some() && self.blocks[item].range.end < offset {
                return found;
            }
            found = Some(item);
            let inner = self.lists_of(item).find(|&inner| {
                let inner = &self.lists[inner];
                inner.role.has_lines() && inner.range.start <= offset && offset <= inner.range.end
            });
            match inner {
                Some(inner) if self.blocks[item].range.end >= offset => list = inner,
                _ => return found,
            }
        }
    }

    /// The value with exactly this text.
    fn value_at(&self, range: &Range<usize>) -> Option<usize> {
        let mut blocks = self.blocks.iter();
        blocks.position(|block| block.kind.is_value() && block.range == *range)
    }
}

/// What can stand in the place of an operator.
pub fn operators(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Operation => &["+", "-", "*", "/", "%", "<<", ">>", "&", "|", "^"],
        Kind::Compare => &["<", "<=", ">", ">=", "==", "!="],
        Kind::Logic => &["&&", "||"],
        Kind::Unary => &["-", "+", "!", "~", "*", "&", "++", "--"],
        Kind::Assign => &[
            "=", "+=", "-=", "*=", "/=", "%=", "<<=", ">>=", "&=", "|=", "^=",
        ],
        Kind::Change | Kind::For => &["++", "--"],
        _ => &[],
    }
}
