//! Selections, and what commands do with them.

use std::ops::Range;

use crate::command::Command;
use crate::operator::{Span, change_case, is_by_lines};
use crate::registers::{Register, Taken};
use crate::session::{Done, Session, beep};
use crate::text::{after, at_column, column, last_row, line_end, line_start, row_of, row_start};
use crate::{Mode, Shape, Want};

/// A block of text by its rows and columns, all included.
#[derive(Clone, Debug)]
pub struct Block {
    pub rows: Range<usize>,
    pub left: usize,
    pub right: usize,
    pub to_ends: bool,
}

impl Block {
    pub fn of(text: &str, one: usize, other: usize, to_ends: bool, tab: usize) -> Block {
        let (first, last) = (one.min(other), one.max(other));
        let columns = |at: usize| {
            let from = column(text, at, tab);
            let next = if line_end(text, at) == at {
                at
            } else {
                after(text, at)
            };
            (from, column(text, next, tab).max(from + 1) - 1)
        };
        let ((from, to), (from_too, to_too)) = (columns(one), columns(other));
        Block {
            rows: row_of(text, first)..row_of(text, last) + 1,
            left: from.min(from_too),
            right: to.max(to_too),
            to_ends,
        }
    }

    /// The part of each row, which is empty for a line that is too short.
    pub fn ranges(&self, text: &str, tab: usize) -> Vec<Range<usize>> {
        let of_row = |row| {
            let start = row_start(text, row);
            let end = line_end(text, start);
            let from = at_column(text, start, self.left, tab);
            let to = match self.to_ends {
                true => end,
                false => {
                    let last = at_column(text, start, self.right, tab);
                    if last < end { after(text, last) } else { end }
                }
            };
            from..to.max(from)
        };
        self.rows.clone().map(of_row).collect()
    }
}

/// How large a selection was, so that `.` can take as much from another place.
#[derive(Clone, Copy, Debug)]
pub struct Extent {
    shape: Shape,
    rows: usize,
    /// Letters in the same line, or the column in the last one.
    width: usize,
    to_ends: bool,
}

impl Extent {
    pub fn of(session: &Session, shape: Shape) -> Extent {
        let (first, last) = session.ends();
        let text = &session.text;
        let rows = row_of(text, last) - row_of(text, first);
        let width = match shape {
            Shape::Block => {
                let block = session.block();
                block.right - block.left
            }
            _ if rows == 0 => text[first..last].chars().count(),
            _ => text[line_start(text, last)..last].chars().count(),
        };
        Extent {
            shape,
            rows,
            width,
            to_ends: session.me.to_ends,
        }
    }
}

impl Session<'_> {
    /// Both ends of the selection, both included.
    pub fn ends(&self) -> (usize, usize) {
        let me = &self.me;
        (me.anchor.min(me.cursor), me.anchor.max(me.cursor))
    }

    pub fn block(&self) -> Block {
        let me = &self.me;
        let block = Block::of(&self.text, me.anchor, me.cursor, me.to_ends, self.look.tab);
        match me.right {
            Some(right) => Block {
                left: block.left.min(right),
                right,
                ..block
            },
            None => block,
        }
    }

    pub fn start_visual(&mut self, name: &str, count: Option<usize>) {
        let shape = shape_of(name);
        self.me.anchor = self.me.cursor;
        self.me.to_ends = false;
        self.me.mode = Mode::Visual(shape);
        // A count selects as much as the last time, or so many letters.
        if let Some(count) = count {
            let at = self.me.cursor;
            if shape == Shape::Line {
                let row = (row_of(&self.text, at) + count - 1).min(last_row(&self.text));
                self.me.cursor = row_start(&self.text, row);
            } else {
                for _ in 1..count {
                    let next = after(&self.text, self.me.cursor);
                    if next < line_end(&self.text, at) {
                        self.me.cursor = next;
                    }
                }
            }
        }
    }

    pub fn select_last(&mut self) -> Done {
        let Some((shape, anchor, cursor, to_ends)) = self.me.last_visual else {
            return beep();
        };
        self.me.mode = Mode::Visual(shape);
        self.me.anchor = anchor;
        self.me.cursor = cursor;
        self.me.to_ends = to_ends;
        if to_ends {
            self.me.want = Some(Want::End);
            self.keeps_want = true;
        }
        Ok(())
    }

    /// Selects as much as before, from the cursor.
    pub fn select_again(&mut self, extent: Extent) {
        let at = self.me.cursor;
        let row = (row_of(&self.text, at) + extent.rows).min(last_row(&self.text));
        let start = row_start(&self.text, row);
        self.me.anchor = at;
        self.me.mode = Mode::Visual(extent.shape);
        self.me.to_ends = extent.to_ends;
        let end = line_end(&self.text, start);
        let far = |from: usize, count: usize| {
            let line = &self.text[from..end];
            line.char_indices()
                .nth(count)
                .map_or(end, |(inner, _)| from + inner)
        };
        self.me.cursor = match extent.shape {
            Shape::Block => {
                let wanted = column(&self.text, at, self.look.tab) + extent.width;
                self.me.right = Some(wanted);
                at_column(&self.text, start, wanted, self.look.tab)
            }
            _ if extent.to_ends => end,
            _ if extent.rows == 0 => far(at, extent.width),
            _ => far(start, extent.width),
        };
    }

    pub fn leave_visual(&mut self) {
        if let Mode::Visual(shape) = self.me.mode {
            let me = &mut *self.me;
            me.last_visual = Some((shape, me.anchor, me.cursor, me.to_ends));
        }
        self.me.mode = Mode::Normal;
        self.me.to_ends = false;
        self.me.right = None;
        self.settle();
    }

    /// What is selected, for an operator.
    fn selected(&self, shape: Shape) -> Span {
        let (first, last) = self.ends();
        if shape == Shape::Line {
            let range = self.rows(row_of(&self.text, first), row_of(&self.text, last));
            // The column only stays if the cursor is at the start.
            let is_back = self.me.cursor < line_start(&self.text, self.me.anchor);
            let rest = is_back.then_some(self.me.cursor);
            return Span {
                range,
                shape,
                is_far: false,
                rest,
            };
        }
        // The line break belongs to it when the cursor is on it.
        let end = after(&self.text, last).min(self.end());
        Span {
            range: first..end,
            shape: Shape::Char,
            is_far: false,
            rest: None,
        }
    }

    pub fn cut_selected(&mut self, register: Option<char>) {
        let Mode::Visual(shape) = self.me.mode else {
            return;
        };
        if shape == Shape::Block {
            let block = self.block();
            self.keep_block(&block, register, true);
            self.clear_block(&block);
            self.leave_visual();
            self.me.cursor = self.corner(&block);
            return;
        }
        let span = self.selected(shape);
        self.leave_visual();
        self.cut(&span, register);
    }

    pub fn corner(&self, block: &Block) -> usize {
        let start = row_start(&self.text, block.rows.start);
        at_column(&self.text, start, block.left, self.look.tab)
    }

    fn keep_block(&mut self, block: &Block, register: Option<char>, is_cut: bool) {
        let ranges = block.ranges(&self.text, self.look.tab);
        let lines: Vec<&str> = ranges.into_iter().map(|range| &self.text[range]).collect();
        let text = lines.join("\n");
        let taken = match (is_cut, lines.len()) {
            (false, _) => Taken::Copied,
            (_, 1) => Taken::Small,
            _ => Taken::Lines,
        };
        self.keep_text(
            register,
            Register {
                text,
                shape: Shape::Block,
            },
            taken,
        );
    }

    fn clear_block(&mut self, block: &Block) {
        for range in block.ranges(&self.text, self.look.tab).into_iter().rev() {
            self.edit(range, "");
        }
    }

    pub fn operate_selected(&mut self, name: &'static str, command: &Command) -> Done {
        let Mode::Visual(shape) = self.me.mode else {
            return Ok(());
        };
        if shape == Shape::Block {
            let block = self.block();
            self.leave_visual();
            return self.operate_block(name, &block, command);
        }
        let shape = if is_by_lines(name) {
            Shape::Line
        } else {
            shape
        };
        let span = self.selected(shape);
        self.leave_visual();
        self.apply(name, span, command)
    }

    pub fn operate_block(&mut self, name: &'static str, block: &Block, command: &Command) -> Done {
        let corner = self.corner(block);
        match name {
            "d" => {
                self.keep_block(block, command.register, true);
                self.clear_block(block);
                self.me.cursor = corner;
                self.note_change();
            }
            "c" => {
                self.keep_block(block, command.register, true);
                self.clear_block(block);
                self.me.cursor = corner;
                self.start_block_typing(block, block.left, false, true);
            }
            "y" => {
                self.keep_block(block, command.register, false);
                self.me.cursor = corner;
            }
            "g~" | "gu" | "gU" | "g?" => {
                for range in block.ranges(&self.text, self.look.tab).into_iter().rev() {
                    let new = change_case(&self.text[range.clone()], name);
                    self.edit(range, &new);
                }
                self.me.cursor = corner;
                self.note_change();
            }
            ">" | "<lt>" => {
                let steps = command.count.unwrap_or(1);
                let width = self.look.indent.len() * steps;
                for range in block.ranges(&self.text, self.look.tab).into_iter().rev() {
                    let end = line_end(&self.text, range.start);
                    let rest = &self.text[range.start..end];
                    if name == ">" && !rest.is_empty() {
                        let blank = " ".repeat(width);
                        self.edit(range.start..range.start, &blank);
                    } else if name != ">" {
                        let blank = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                        self.edit(range.start..range.start + blank.min(width), "");
                    }
                }
                self.me.cursor = corner;
                self.note_change();
            }
            _ => {
                let range = self.rows(block.rows.start, block.rows.end - 1);
                let span = Span {
                    range,
                    shape: Shape::Line,
                    is_far: false,
                    rest: None,
                };
                return self.apply(name, span, command);
            }
        }
        Ok(())
    }

    pub fn act_selected(
        &mut self,
        name: &'static str,
        letter: Option<char>,
        shape: Shape,
        command: &Command,
    ) -> Done {
        let times = command.count.unwrap_or(1);
        let is_block = shape == Shape::Block;
        match name {
            "v" | "V" | "<C-v>" => {
                let wanted = shape_of(name);
                if wanted == shape {
                    self.leave_visual();
                } else {
                    self.me.mode = Mode::Visual(wanted);
                }
                Ok(())
            }
            "o" => {
                std::mem::swap(&mut self.me.anchor, &mut self.me.cursor);
                Ok(())
            }
            "O" if is_block => {
                self.swap_corners();
                Ok(())
            }
            "O" => self.act_selected("o", letter, shape, command),
            "gv" => {
                let now = (shape, self.me.anchor, self.me.cursor, self.me.to_ends);
                self.select_last()?;
                self.me.last_visual = Some(now);
                Ok(())
            }
            "x" | "<Del>" => self.operate_selected("d", command),
            "s" => self.operate_selected("c", command),
            "u" => self.operate_selected("gu", command),
            "U" => self.operate_selected("gU", command),
            "~" => self.operate_selected("g~", command),
            "<C-c>" => {
                self.leave_visual();
                Ok(())
            }
            "D" | "C" if is_block => {
                self.me.to_ends = true;
                self.operate_selected(if name == "D" { "d" } else { "c" }, command)
            }
            "Y" if is_block => self.operate_selected("y", command),
            "X" if is_block => self.operate_selected("d", command),
            "X" | "D" | "C" | "S" | "R" | "Y" => {
                self.me.mode = Mode::Visual(Shape::Line);
                let operator = match name {
                    "X" | "D" => "d",
                    "Y" => "y",
                    _ => "c",
                };
                self.operate_selected(operator, command)
            }
            "J" | "gJ" => {
                let (first, last) = self.ends();
                let (first, last) = (row_of(&self.text, first), row_of(&self.text, last));
                self.leave_visual();
                self.join(first, last - first + 1, name == "J")
            }
            "p" | "P" | "gp" | "gP" => self.put_over(name, times, command.register),
            "r" => {
                self.replace_selected(letter.unwrap_or(' '), shape);
                Ok(())
            }
            "I" | "A" => self.type_beside(name == "A", shape),
            "<C-a>" | "<C-x>" | "g<C-a>" | "g<C-x>" => {
                let ranges = match shape {
                    Shape::Block => self.block().ranges(&self.text, self.look.tab),
                    _ => self.parts(shape),
                };
                let (first, _) = self.ends();
                let sign = if name.ends_with("<C-a>") { 1 } else { -1 };
                self.leave_visual();
                self.add_to_numbers(ranges, sign * times as i64, name.starts_with('g'))?;
                self.me.cursor = match shape {
                    Shape::Line => line_start(&self.text, first),
                    _ => first,
                };
                Ok(())
            }
            _ => self.act_around(name, letter, command.count),
        }
    }

    /// The selected part of each line.
    fn parts(&self, shape: Shape) -> Vec<Range<usize>> {
        let (first, last) = self.ends();
        let (first_row, last_row) = (row_of(&self.text, first), row_of(&self.text, last));
        let of_row = |row| {
            let start = row_start(&self.text, row);
            let end = line_end(&self.text, start);
            if shape == Shape::Line {
                return start..end;
            }
            let to = if row == last_row {
                after(&self.text, last).min(end)
            } else {
                end
            };
            start.max(if row == first_row { first } else { 0 })..to
        };
        (first_row..=last_row).map(of_row).collect()
    }

    fn replace_selected(&mut self, letter: char, shape: Shape) {
        let ranges = match shape {
            Shape::Block => self.block().ranges(&self.text, self.look.tab),
            _ => self.parts(shape),
        };
        let start = ranges.first().map_or(0, |range| range.start);
        self.leave_visual();
        for range in ranges.into_iter().rev() {
            let count = self.text[range.clone()].chars().count();
            self.edit(range, &letter.to_string().repeat(count));
        }
        self.me.cursor = start;
        self.note_change();
    }

    /// In a block, `O` goes to the other corner of the same line.
    fn swap_corners(&mut self) {
        let tab = self.look.tab;
        let (one, other) = (self.me.anchor, self.me.cursor);
        let columns = (column(&self.text, one, tab), column(&self.text, other, tab));
        self.me.anchor = at_column(&self.text, one, columns.1, tab);
        self.me.cursor = at_column(&self.text, other, columns.0, tab);
    }

    /// `I` and `A`: typing beside each line of a block, or at one end of the text.
    fn type_beside(&mut self, is_after: bool, shape: Shape) -> Done {
        if shape == Shape::Block {
            let block = self.block();
            self.leave_visual();
            let column = if is_after {
                block.right + 1
            } else {
                block.left
            };
            let start = row_start(&self.text, block.rows.start);
            if is_after && !block.to_ends {
                self.fill_to(start, column);
            }
            self.me.cursor = match is_after && block.to_ends {
                true => line_end(&self.text, start),
                false => at_column(&self.text, start, column, self.look.tab),
            };
            self.start_block_typing(&block, column, is_after, false);
            return Ok(());
        }
        let (first, last) = self.ends();
        self.leave_visual();
        self.me.cursor = match (is_after, shape) {
            (false, Shape::Line) => line_start(&self.text, first),
            (false, _) => first,
            (true, Shape::Line) => line_end(&self.text, last),
            (true, _) => after(&self.text, last).min(line_end(&self.text, last)),
        };
        self.start_typing(1);
        Ok(())
    }

    /// Adds blanks to a short line, so that a column exists.
    pub fn fill_to(&mut self, start: usize, wanted: usize) {
        let end = line_end(&self.text, start);
        let missing = wanted.saturating_sub(column(&self.text, end, self.look.tab));
        self.edit(end..end, &" ".repeat(missing));
    }
}

fn shape_of(name: &str) -> Shape {
    match name {
        "v" => Shape::Char,
        "V" => Shape::Line,
        _ => Shape::Block,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_has_a_part_of_each_line() {
        let text = "abcd\nx\n\tefg\n";
        let block = Block::of(text, 1, 8, false, 4);
        assert_eq!((block.left, block.right), (1, 4));
        assert_eq!(block.ranges(text, 4), [1..4, 6..6, 7..9]);
    }
}
