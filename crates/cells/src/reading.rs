//! The cells as one program for clangd, which reads code while people write it.
//!
//! It is close to the program that runs (`plan.rs`), but has every cell as it is now,
//! and tells which line belongs to which cell, in both directions. Columns are the
//! same in both.

use std::collections::HashSet;

use crate::file::Kind;
use crate::file::Mode;
use crate::plan::{Step, is_include, opening};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub text: String,
    /// The cell and its line, for each line of the text that is from a cell.
    from: Vec<Option<(usize, u32)>>,
    /// The line of the text for each line of each cell. Notes have none.
    to: Vec<Vec<u32>>,
    /// The line where `main` starts, which has all cells with code inside.
    main: u32,
    /// Any cell may run next, also after ones that are below it.
    is_free: bool,
}

/// In which order the cells are read. In Free mode, those that ran come first, as they
/// ran, because every other one can use what they declare.
fn order(cells: &[Step], past: &[Step], mode: Mode) -> Vec<usize> {
    let mut order = Vec::new();
    if mode == Mode::Free {
        // A cell that ran twice counts where it ran last.
        let mut seen = HashSet::new();
        for step in past.iter().rev() {
            let place = cells.iter().position(|cell| cell.cell == step.cell);
            order.extend(place.filter(|&place| seen.insert(place)));
        }
        order.reverse();
    }
    let rest: Vec<_> = (0..cells.len())
        .filter(|place| !order.contains(place))
        .collect();
    order.extend(rest);
    order
}

impl Reading {
    pub fn new(cells: &[Step], past: &[Step], mode: Mode, is_cpp: bool) -> Self {
        // Each line with where it is from.
        let mut before: Vec<(&str, Option<(usize, u32)>)> = Vec::new();
        let mut inside: Vec<(&str, Option<(usize, u32)>)> = Vec::new();
        before.extend(opening(is_cpp).lines().map(|line| (line, None)));
        let mut open = 0;
        for place in order(cells, past, mode) {
            let cell = &cells[place];
            let lines = cell.source.split('\n').zip(0..);
            let lines = lines.map(|(line, number)| (line, Some((place, number))));
            match cell.kind {
                Kind::Markdown => {}
                Kind::Declarations => before.extend(lines),
                Kind::Code => {
                    inside.push(("{", None));
                    for line in lines {
                        if is_include(line.0) {
                            before.push(line);
                        } else {
                            inside.push(line);
                        }
                    }
                    open += 1;
                }
            }
        }
        let main = before.len() as u32;
        before.push(("int main(int argc, char **argv) {", None));
        before.push(("(void)argc; (void)argv;", None));
        before.append(&mut inside);
        before.extend(std::iter::repeat_n(("}", None), open + 1));

        let mut to: Vec<_> = cells.iter().map(|_| Vec::new()).collect();
        let mut text = String::new();
        for (&(line, from), number) in before.iter().zip(0..) {
            text.push_str(line);
            text.push('\n');
            if let Some((cell, of_cell)) = from {
                let lines: &mut Vec<u32> = &mut to[cell];
                let of_cell = of_cell as usize;
                lines.resize(lines.len().max(of_cell + 1), 0);
                lines[of_cell] = number;
            }
        }
        Self {
            text,
            from: before.into_iter().map(|(_, from)| from).collect(),
            to,
            main,
            is_free: mode == Mode::Free,
        }
    }

    /// How many cells there are, with the notes.
    pub fn cells(&self) -> usize {
        self.to.len()
    }

    /// Where a line of a cell is in the text. All of them count from 0.
    pub fn line(&self, cell: usize, line: u32) -> Option<u32> {
        self.to.get(cell)?.get(line as usize).copied()
    }

    /// The lines of a cell with code, as they were read.
    pub fn lines(&self, cell: usize) -> Option<impl Iterator<Item = &str>> {
        let lines = self.to.get(cell).filter(|lines| !lines.is_empty())?;
        let all: Vec<_> = self.text.lines().collect();
        Some(lines.iter().map(move |line| all[*line as usize]))
    }

    /// The first and the last line of `main`, which nobody wrote.
    pub fn main(&self) -> (u32, u32) {
        (self.main, self.from.len() as u32 - 1)
    }

    /// The cell that a line of the text is from, and its line there.
    pub fn cell(&self, line: u32) -> Option<(usize, u32)> {
        *self.from.get(line as usize)?
    }

    /// Whether a name that is unknown on this line may still be known when the cell
    /// runs, because a cell that is read later has it.
    pub fn may_be_known(&self, line: u32, name: &str) -> bool {
        let Some((cell, _)) = self.cell(line).filter(|_| self.is_free) else {
            return false;
        };
        let lines = self.text.lines().zip(&self.from);
        let mut others = lines.filter(|(_, from)| from.is_some_and(|(other, _)| other != cell));
        let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
        others.any(|(line, _)| {
            line.split(|letter| !is_part(letter))
                .any(|word| word == name)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(sources: &[(Kind, &str)]) -> Vec<Step> {
        let cells = sources.iter().zip(1..);
        let cell = |(&(kind, source), cell): (&(Kind, &str), u64)| Step {
            cell,
            kind,
            source: source.to_owned(),
        };
        cells.map(cell).collect()
    }

    #[test]
    fn knows_where_every_line_is_from() {
        let cells = cells(&[
            (Kind::Markdown, "# Title"),
            (Kind::Code, "#include <math.h>\nint x = 3;\n"),
            (Kind::Declarations, "int twice(int x) {\n  return 2 * x;\n}"),
            (Kind::Code, "x = twice(x);"),
        ]);
        let reading = Reading::new(&cells, &[], Mode::Free, false);
        let lines: Vec<_> = reading.text.lines().collect();
        for (index, cell) in cells.iter().enumerate() {
            for (line, number) in cell.source.split('\n').zip(0..) {
                let Some(place) = reading.line(index, number) else {
                    assert_eq!(cell.kind, Kind::Markdown);
                    continue;
                };
                assert_eq!(lines[place as usize], line);
                assert_eq!(reading.cell(place), Some((index, number)));
            }
        }
        // The empty last line of a cell is one that people can write on.
        assert!(reading.line(1, 2).is_some() && reading.line(1, 3).is_none());
        assert_eq!(reading.cell(0), None);
        assert_eq!(reading.cell(999), None);
        let (first, last) = reading.main();
        assert!(lines[first as usize].starts_with("int main("));
        assert_eq!(
            (last as usize + 1, lines[last as usize]),
            (lines.len(), "}")
        );
        let place = |text: &str| reading.text.find(text).unwrap();
        assert!(place("math.h") < place("int twice") && place("int twice") < place("main"));
    }

    #[test]
    fn reads_first_what_ran() {
        let cells = cells(&[
            (Kind::Code, "a"),
            (Kind::Code, "b"),
            (Kind::Code, "c"),
            (Kind::Code, "d"),
        ]);
        let past = [&cells[1], &cells[3], &cells[1]].map(Clone::clone);
        assert_eq!(order(&cells, &past, Mode::Free), [3, 1, 0, 2]);
        assert_eq!(order(&cells, &past, Mode::TopToBottom), [0, 1, 2, 3]);
        // One that is gone doesn't matter.
        assert_eq!(order(&cells[..1], &past, Mode::Free), [0]);
    }

    #[test]
    fn a_name_can_come_from_a_cell_below() {
        let cells = cells(&[
            (Kind::Code, "print(sum, su);"),
            (Kind::Code, "int sum = 1;"),
        ]);
        let free = Reading::new(&cells, &[], Mode::Free, true);
        let line = free.line(0, 0).unwrap();
        assert!(free.may_be_known(line, "sum") && !free.may_be_known(line, "su"));
        let strict = Reading::new(&cells, &[], Mode::TopToBottom, true);
        assert!(!strict.may_be_known(line, "sum"));
    }
}
