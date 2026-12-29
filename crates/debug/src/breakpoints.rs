//! Where a program should stop.

use std::path::{Path, PathBuf};

use clover_words::t;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Breakpoint {
    pub file: PathBuf,
    /// Counted from 1.
    pub line: u32,
    /// It stays in the list, but nothing stops there.
    pub off: bool,
    /// Stops only if this is true, such as `i == 3`.
    pub condition: String,
    /// Stops only from this visit on, such as `5`.
    pub hits: String,
    /// Writes this instead of stopping. Values go in braces, as in `i is {i}`.
    pub message: String,
}

/// A function that stops the program whenever something calls it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Function {
    pub name: String,
    pub off: bool,
}

impl Breakpoint {
    pub fn new(file: &Path, line: u32) -> Self {
        Self {
            file: file.to_owned(),
            line,
            ..Self::default()
        }
    }

    pub fn is_plain(&self) -> bool {
        self.condition.is_empty() && self.hits.is_empty() && self.message.is_empty()
    }

    /// What it waits for, in words.
    pub fn detail(&self) -> String {
        let mut parts = Vec::new();
        if !self.condition.is_empty() {
            parts.push(t!("when {condition}", condition = self.condition));
        }
        if !self.hits.is_empty() {
            parts.push(t!("from visit {count}", count = self.hits));
        }
        if !self.message.is_empty() {
            parts.push(format!("writes “{}”", self.message));
        }
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_it_waits_for() {
        let mut breakpoint = Breakpoint::new(Path::new("a.c"), 3);
        assert!(breakpoint.is_plain());
        assert_eq!(breakpoint.detail(), "");
        breakpoint.condition = "i == 3".into();
        breakpoint.message = "i is {i}".into();
        assert_eq!(breakpoint.detail(), "when i == 3, writes “i is {i}”");
    }
}
