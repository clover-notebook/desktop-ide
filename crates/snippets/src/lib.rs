//! Snippets: pieces of code that someone writes with a short word, and the places in
//! them to fill in. They have the form of VS Code, so that people can bring theirs.

// Places in a text are lists of ranges here, often with only one of them.
#![allow(clippy::single_range_in_vec_init)]

pub mod after;
pub mod body;
pub mod builtin;
pub mod file;
pub mod session;

/// One snippet, from the app, a file of the person or the project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snippet {
    pub name: String,
    /// What someone types to get it. Those without any are only in the list.
    pub words: Vec<String>,
    /// With `$1` and the like, see `body`.
    pub body: String,
    /// Such as "c" and "cpp". None is for every file.
    pub languages: Vec<String>,
    /// It only makes sense where a new statement can start.
    pub is_statement: bool,
}

impl Snippet {
    pub fn is_for(&self, language: &str) -> bool {
        self.languages.is_empty() || self.languages.iter().any(|own| own == language)
    }

    /// Whether it goes around the code that someone has chosen.
    pub fn surrounds(&self) -> bool {
        ["TM_SELECTED_TEXT", "SELECTION"]
            .iter()
            .any(|name| self.body.contains(name))
    }
}
