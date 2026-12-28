//! Marks that people put on lines, such as breakpoints and bookmarks, and how they
//! follow the code: while it is edited, when cells of a notebook move and when a file
//! gets another name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use clover_debug::breakpoints::Breakpoint;
use clover_workspace::files::new_path;
use gpui_kit::EntityId;
use gpui_kit::component::input::{Rope, RopeExt};

/// Where a mark is, to change it.
pub struct Place<'a> {
    /// A cell has a path inside of its notebook.
    pub file: &'a mut PathBuf,
    /// Counted from 1.
    pub line: &'a mut u32,
}

pub trait Anchored {
    fn place(&mut self) -> Place<'_>;
}

impl Anchored for Breakpoint {
    fn place(&mut self) -> Place<'_> {
        Place {
            file: &mut self.file,
            line: &mut self.line,
        }
    }
}

/// What an edit did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    Nothing,
    /// The file has more or fewer lines, but no mark had to move.
    Lines,
    Marks,
}

/// What is known about the open files that have marks.
#[derive(Default)]
pub struct Anchors {
    texts: HashMap<PathBuf, Rope>,
    /// Which cells each open notebook has.
    orders: HashMap<PathBuf, Order>,
}

/// The cells of an open notebook, with their names.
struct Order {
    /// The same notebook gives its cells other numbers when it is opened again.
    view: EntityId,
    cells: Vec<(u64, String)>,
}

impl Anchors {
    /// Call it after every change of an open file.
    pub fn follow<T: Anchored>(&mut self, all: &mut Vec<T>, file: &Path, text: &Rope) -> Moved {
        if !all.iter_mut().any(|mark| mark.place().file == file) {
            self.texts.remove(file);
            return Moved::Nothing;
        }
        let Some(before) = self.texts.insert(file.to_owned(), text.clone()) else {
            return Moved::Nothing;
        };
        // Most edits stay within a line.
        if before.lines_len() == text.lines_len() {
            return Moved::Nothing;
        }
        match follow(all, file, &before.to_string(), &text.to_string()) {
            true => Moved::Marks,
            false => Moved::Lines,
        }
    }

    /// Moves marks with the cells of an open notebook. `cells` has the number of each,
    /// which it keeps, and its name, which says where it is.
    pub fn follow_cells<T: Anchored>(
        &mut self,
        all: &mut Vec<T>,
        notebook: &Path,
        view: EntityId,
        cells: Vec<(u64, String)>,
    ) -> bool {
        let now = Order { view, cells };
        let before = self.orders.insert(notebook.to_owned(), now);
        let now = &self.orders[notebook].cells;
        let Some(before) = before.filter(|before| before.view == view && before.cells != *now)
        else {
            return false;
        };
        let count = all.len();
        let mut any = false;
        all.retain_mut(|mark| {
            let file = mark.place().file;
            let name = file.strip_prefix(notebook).ok();
            let Some(name) = name.and_then(Path::to_str) else {
                return true;
            };
            let Some(new) = new_name(name, &before.cells, now) else {
                return false;
            };
            if new != name {
                *file = notebook.join(new);
                any = true;
            }
            true
        });
        self.texts.retain(|file, _| !file.starts_with(notebook));
        any || all.len() != count
    }

    /// A file or a folder has another place now.
    pub fn moved<T: Anchored>(&mut self, all: &mut [T], from: &Path, to: &Path) -> bool {
        let orders = std::mem::take(&mut self.orders).into_iter();
        self.orders = orders
            .map(|(path, order)| (new_path(&path, from, to).unwrap_or(path), order))
            .collect();
        let mut any = false;
        for mark in all {
            let file = mark.place().file;
            if let Some(path) = new_path(file, from, to) {
                *file = path;
                any = true;
            }
        }
        if any {
            self.texts.clear();
        }
        any
    }
}

/// The name of a cell after others were added, removed or moved, or `None` if it is
/// gone. A cell that was read again from the disk has a new number, but its place.
fn new_name<'a>(name: &str, before: &[(u64, String)], now: &'a [(u64, String)]) -> Option<&'a str> {
    let id = before.iter().find(|(_, known)| known == name)?.0;
    let same = now.iter().find(|(known, _)| *known == id);
    let is_new = |id: u64| !before.iter().any(|(known, _)| *known == id);
    let instead = || now.iter().find(|(id, known)| known == name && is_new(*id));
    same.or_else(instead).map(|(_, name)| name.as_str())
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

/// Moves the marks of a file with its lines. The answer is whether any changed.
fn follow<T: Anchored>(all: &mut Vec<T>, file: &Path, before: &str, after: &str) -> bool {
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
    all.retain_mut(|mark| {
        let place = mark.place();
        if place.file != file {
            return true;
        }
        let line = edit.line(*place.line, at_start);
        let Some(line) = line.filter(|line| !taken.contains(line)) else {
            changed = true;
            return false;
        };
        changed |= line != *place.line;
        *place.line = line;
        taken.push(line);
        true
    });
    changed
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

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
    fn marks_know_where_their_cell_went() {
        let list = |ids: &[u64]| {
            let ids = ids.iter().zip(1..);
            ids.map(|(id, place)| (*id, format!("cell-{place}.c")))
                .collect::<Vec<_>>()
        };
        let before = list(&[5, 6, 7]);
        let find = |now: &[u64], name| {
            let now = list(now);
            new_name(name, &before, &now).map(str::to_owned)
        };
        assert_eq!(find(&[5, 9, 6, 7], "cell-2.c").unwrap(), "cell-3.c");
        assert_eq!(find(&[6, 5, 7], "cell-1.c").unwrap(), "cell-2.c");
        assert_eq!(find(&[5, 7], "cell-2.c"), None);
        assert_eq!(find(&[5, 9, 7], "cell-2.c").unwrap(), "cell-2.c");
    }
}
