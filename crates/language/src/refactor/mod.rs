//! Changes that keep what a program does: a new function from some lines, a variable
//! for a value, a value in place of a variable, and a function that is still missing.
//!
//! clangd has a few of these, but hardly any for C. It does tell how it read a
//! function, with the type of every value and what every name belongs to, and all
//! decisions here come from that. Where they can't be certain, nothing changes and the
//! person learns why.

mod create;
mod extract;
mod inline;
pub mod known;
pub mod signature;
mod tree;
mod types;
mod variable;

use std::ops::Range;

use lsp_types::TextEdit;

pub use tree::{Node, ReadTree, ReadTreeParams};

use crate::convert::Lines;
use tree::Tree;

/// Where someone wants to change something, in a function that clangd has read.
pub struct Place<'a> {
    pub text: &'a str,
    /// What clangd says about the whole function.
    pub function: &'a Node,
    /// In bytes. It is empty where only the cursor is.
    pub selection: Range<usize>,
    pub is_cpp: bool,
    pub is_header: bool,
}

/// Why nothing was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The function is written apart from its class, which clangd can handle itself.
    InClass,
    Because(String),
}

fn because<T>(words: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal::Because(words.into()))
}

pub type Changed = Result<Vec<TextEdit>, Refusal>;

/// Turns the selected lines, or one selected value, into a function.
pub fn extract_function(place: &Place, name: &str) -> Changed {
    check_name(place.text, name)?;
    let tree = Tree::new(place.text, place.function);
    let edits = extract::function(place, &tree, name)?;
    Ok(as_edits(place.text, edits))
}

/// Gives the selected value a name.
pub fn extract_variable(place: &Place, name: &str) -> Changed {
    check_name(place.text, name)?;
    let tree = Tree::new(place.text, place.function);
    let edits = variable::extract(place, &tree, name)?;
    Ok(as_edits(place.text, edits))
}

/// Puts the value of the variable at the cursor wherever it is used.
pub fn inline_variable(place: &Place) -> Changed {
    let tree = Tree::new(place.text, place.function);
    let edits = inline::variable(place, &tree)?;
    Ok(as_edits(place.text, edits))
}

/// Writes the start of the function that is called at the cursor.
pub fn create_function(place: &Place) -> Changed {
    let tree = Tree::new(place.text, place.function);
    let edits = create::function(place, &tree)?;
    Ok(as_edits(place.text, edits))
}

type Edit = (Range<usize>, String);

fn as_edits(text: &str, edits: Vec<Edit>) -> Vec<TextEdit> {
    let lines = Lines::new(text);
    let edits = edits.into_iter().map(|(range, new)| {
        let place = lsp_types::Range::new(lines.position(range.start), lines.position(range.end));
        TextEdit::new(place, new)
    });
    edits.collect()
}

/// Whether a new thing in this text can have the name.
pub fn check_name(text: &str, name: &str) -> Result<(), Refusal> {
    let mut letters = name.chars();
    let is_letter = |letter: char| letter.is_alphabetic() || letter == '_';
    let is_name = letters.next().is_some_and(is_letter)
        && letters.all(|letter| is_letter(letter) || letter.is_numeric());
    if !is_name {
        return because(format!("“{name}” can't be a name in C or C++."));
    }
    if has_word(text, name) {
        return because(format!("This file already uses the name “{name}”."));
    }
    Ok(())
}

fn has_word(text: &str, word: &str) -> bool {
    let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].ends_with(is_part) && !text[at + word.len()..].starts_with(is_part)
    })
}

/// The spaces before the first word of the line where this is.
fn indent_at(text: &str, at: usize) -> &str {
    let start = line_start(text, at);
    let line = &text[start..];
    let words = line.trim_start_matches([' ', '\t']);
    &line[..line.len() - words.len()]
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |end| end + 1)
}

/// How far the code of a function is moved to the right.
fn unit<'a>(text: &'a str, tree: &Tree) -> &'a str {
    let outer = tree
        .range(0)
        .map_or("", |range| indent_at(text, range.start));
    let first = tree.body().and_then(|body| tree[body].children.first());
    let first = first.and_then(|&first| tree.range(first));
    let inner = first.map(|range| indent_at(text, range.start));
    inner
        .and_then(|inner| inner.strip_prefix(outer))
        .filter(|unit| !unit.is_empty())
        .unwrap_or("    ")
}

/// A function with this head and these lines, in the style of the one it stands before.
fn whole_function(place: &Place, tree: &Tree, head: &str, body: &str) -> Edit {
    let text = place.text;
    let start = tree.range(0).map_or(0, |range| range.start);
    let outer = indent_at(text, start);
    let brace = tree.body().and_then(|body| tree.range(body));
    let is_below = brace.is_some_and(|brace| {
        text[line_start(text, brace.start)..brace.start]
            .trim()
            .is_empty()
    });
    let brace = match is_below {
        true => format!("\n{outer}{{"),
        false => " {".to_owned(),
    };
    let at = above(text, line_start(text, start));
    (
        at..at,
        format!("{outer}{head}{brace}\n{body}\n{outer}}}\n\n"),
    )
}

/// Where the comments and the other lines that belong to a function start.
fn above(text: &str, mut at: usize) -> usize {
    while at > 0 {
        let start = line_start(text, at - 1);
        let line = text[start..at].trim();
        let is_comment = line.starts_with("//") || line.starts_with('*') || line.ends_with("*/");
        let is_other =
            line.is_empty() || line.starts_with('#') || line.ends_with([';', '}', '{', ':']);
        if is_other && !is_comment {
            break;
        }
        at = start;
    }
    at
}

/// The words before the name of a new function.
fn start_of(place: &Place) -> &'static str {
    match place.is_header {
        true => "static inline ",
        false => "static ",
    }
}

fn parameters(place: &Place, all: &[String]) -> String {
    match all {
        // In C before C23, empty parentheses say nothing about the parameters.
        [] if !place.is_cpp => "void".to_owned(),
        all => all.join(", "),
    }
}
