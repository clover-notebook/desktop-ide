//! Where a program should stop, and how these places follow the code while it is
//! edited.

use std::path::{Path, PathBuf};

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
            parts.push(format!("when {}", self.condition));
        }
        if !self.hits.is_empty() {
            parts.push(format!("from visit {}", self.hits));
        }
        if !self.message.is_empty() {
            parts.push(format!("writes “{}”", self.message));
        }
        parts.join(", ")
    }
}

/// Which lines changed between two texts: how many lines at the start are the
/// same, how many of the old ones changed and how many are there in their place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: u32,
    pub removed: u32,
    pub added: u32,
}

impl Edit {
    pub fn between(before: &str, after: &str) -> Option<Self> {
        if before == after {
            return None;
        }
        let count = |text: &str| text.bytes().filter(|&byte| byte == b'\n').count() as u32;
        let same = before
            .bytes()
            .zip(after.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        // Letters can have several bytes, but a new line is always one.
        let start = count(&String::from_utf8_lossy(&before.as_bytes()[..same]));
        let rest = (before.len().min(after.len())) - same;
        let same_end = before
            .bytes()
            .rev()
            .zip(after.bytes().rev())
            .take(rest)
            .take_while(|(a, b)| a == b)
            .count();
        let middle = |text: &str| {
            let bytes = &text.as_bytes()[same..text.len() - same_end];
            bytes.iter().filter(|&&byte| byte == b'\n').count() as u32
        };
        Some(Self {
            start,
            removed: middle(before),
            added: middle(after),
        })
    }

    /// Where a line is afterwards, or `None` if it was deleted.
    /// `at_start` says whether the first changed line changed from its beginning.
    fn line(self, line: u32, at_start: bool) -> Option<u32> {
        // Counted from 0, as the edit is.
        let index = line - 1;
        let first_moves = u32::from(!at_start);
        if index < self.start + first_moves {
            return Some(line);
        }
        if index >= self.start + self.removed + first_moves {
            return Some(line - self.removed + self.added);
        }
        // Lines were replaced by others: the one at the same place takes over.
        let within = index - self.start;
        (within < self.added).then_some(line)
    }
}

/// Moves the breakpoints of a file with its lines. The answer is whether any of
/// them changed.
pub fn follow(all: &mut Vec<Breakpoint>, file: &Path, before: &str, after: &str) -> bool {
    let Some(edit) = Edit::between(before, after) else {
        return false;
    };
    if edit.removed == 0 && edit.added == 0 {
        return false;
    }
    let same = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let at_start = same == 0 || before.as_bytes()[same - 1] == b'\n';
    let mut changed = false;
    let mut taken = Vec::new();
    all.retain_mut(|breakpoint| {
        if breakpoint.file != file {
            return true;
        }
        let line = edit.line(breakpoint.line, at_start);
        let Some(line) = line.filter(|line| !taken.contains(line)) else {
            changed = true;
            return false;
        };
        changed |= line != breakpoint.line;
        breakpoint.line = line;
        taken.push(line);
        true
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(before: &str, after: &str, lines: &[u32]) -> Vec<u32> {
        let file = Path::new("a.c");
        let mut all: Vec<_> = lines
            .iter()
            .map(|&line| Breakpoint::new(file, line))
            .collect();
        all.push(Breakpoint::new(Path::new("b.c"), 2));
        follow(&mut all, file, before, after);
        assert_eq!(all.pop().unwrap().line, 2, "another file");
        all.into_iter().map(|breakpoint| breakpoint.line).collect()
    }

    #[test]
    fn follows_the_code() {
        let code = "a\nb\nc\nd\n";
        // A new line above, after, and in the middle of the marked one.
        assert_eq!(moved(code, "x\na\nb\nc\nd\n", &[2]), [3]);
        assert_eq!(moved(code, "a\nx\nb\nc\nd\n", &[1, 2]), [1, 3]);
        assert_eq!(moved(code, "a\nb\n\nc\nd\n", &[2]), [2]);
        assert_eq!(moved("a\nbé\nc", "a\nb\né\nc", &[2, 3]), [2, 4]);
        // Letters change nothing.
        assert_eq!(moved(code, "a\nbxx\nc\nd\n", &[1, 2, 3]), [1, 2, 3]);
        // Lines go away with their marks, and those below move up.
        assert_eq!(moved(code, "a\nd\n", &[1, 2, 3, 4]), [1, 2]);
        assert_eq!(moved(code, "a\nbc\nd\n", &[2, 3, 4]), [2, 3]);
        // All of it, as formatting does.
        assert_eq!(moved("a\nb\n", "  x\n  y\n", &[1, 2]), [1, 2]);
        assert_eq!(moved(code, "", &[1, 2]), [0; 0]);
        assert_eq!(moved(code, code, &[4]), [4]);
        assert_eq!(moved("a\na\na\n", "a\na\n", &[1, 2]), [1, 2]);
    }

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
