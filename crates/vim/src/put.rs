//! Putting back what is in a register.

use crate::registers::Register;
use crate::session::{Done, Session, complain};
use crate::text::{
    after, at_column, before, column, first_letter, indent, last_row, line_end, line_start, row_of,
    row_start,
};
use crate::{Mode, Shape};
use clover_words::t;

impl Session<'_> {
    pub fn register(&self, name: Option<char>) -> Option<Register> {
        let is_shared = match name {
            Some('+' | '*') => true,
            None | Some('"') => self.vim.uses_clipboard,
            _ => false,
        };
        if is_shared && let Some(text) = (self.look.clipboard)() {
            let text = text.replace("\r\n", "\n");
            // Our own text comes back as it was, others by their last line break.
            if let Some(ours) = self.vim.registers.get('+').filter(|ours| ours.text == text) {
                return Some(ours.clone());
            }
            let shape = if text.ends_with('\n') {
                Shape::Line
            } else {
                Shape::Char
            };
            return Some(Register { text, shape });
        }
        let of_text = |text: &str| Register {
            text: text.to_owned(),
            shape: Shape::Char,
        };
        match name.unwrap_or('"') {
            '/' => self
                .vim
                .pattern
                .as_ref()
                .map(|pattern| of_text(&pattern.text)),
            ':' => self.vim.history[0].last().map(|line| of_text(line)),
            '*' => self.vim.registers.get('+').cloned(),
            name => self.vim.registers.get(name).cloned(),
        }
    }

    /// `p` and the ones like it.
    pub fn put(&mut self, name: &str, count: usize, register: Option<char>) -> Done {
        let Some(mut found) = self.register(register) else {
            return complain(t!(
                "Nothing is in the register {name}",
                name = register.unwrap_or('"')
            ));
        };
        let is_before = matches!(name, "P" | "gP" | "[p");
        if matches!(name, "]p" | "[p") && found.shape == Shape::Line {
            found.text = self.indented_as_here(&found.text);
        }
        self.put_register(&found, count, is_before, name.starts_with('g'));
        self.note_change();
        Ok(())
    }

    pub fn put_register(
        &mut self,
        register: &Register,
        count: usize,
        is_before: bool,
        goes_after: bool,
    ) {
        let at = self.me.cursor;
        if register.text.is_empty() {
            return;
        }
        match register.shape {
            Shape::Char => {
                let is_empty = line_end(&self.text, at) == at;
                let place = if is_before || is_empty {
                    at
                } else {
                    after(&self.text, at)
                };
                let new = register.text.repeat(count);
                self.edit(place..place, &new);
                let end = place + new.len();
                self.me.cursor = match () {
                    () if goes_after => end,
                    () if new.contains('\n') => place,
                    () => before(&self.text, end).max(place),
                };
            }
            Shape::Line => {
                let mut new = register.text.repeat(count);
                let rows = new.matches('\n').count();
                let row = row_of(&self.text, at);
                let place = match is_before {
                    true => line_start(&self.text, at),
                    false => after(&self.text, line_end(&self.text, at)),
                };
                let first = if is_before { row } else { row + 1 };
                if !is_before && !self.text[..place].ends_with('\n') {
                    // The last line has no line break, and neither has the new one.
                    new.pop();
                    new.insert(0, '\n');
                }
                self.edit(place..place, &new);
                let row = if goes_after { first + rows } else { first };
                let start = row_start(&self.text, row.min(last_row(&self.text)));
                self.me.cursor = match goes_after {
                    true => start,
                    false => first_letter(&self.text, start),
                };
            }
            Shape::Block => self.put_block(&register.text, count, is_before, goes_after),
        }
    }

    fn put_block(&mut self, text: &str, count: usize, is_before: bool, goes_after: bool) {
        let tab = self.look.tab;
        let at = self.me.cursor;
        let is_empty = line_end(&self.text, at) == at;
        let place = if is_before || is_empty {
            at
        } else {
            after(&self.text, at)
        };
        let wanted = column(&self.text, place, tab);
        let first = row_of(&self.text, at);
        let lines: Vec<&str> = text.split('\n').collect();
        let width = lines
            .iter()
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);
        let mut end = place;
        for (offset, line) in lines.iter().enumerate() {
            let row = first + offset;
            if row > last_row(&self.text) {
                let end = self.end();
                self.edit(end..end, "\n");
            }
            let start = row_start(&self.text, row);
            let place = at_column(&self.text, start, wanted, tab);
            let missing = wanted.saturating_sub(column(&self.text, place, tab));
            let is_last = place == line_end(&self.text, start);
            let gap = " ".repeat(width - line.chars().count());
            let mut new = " ".repeat(missing);
            for round in 0..count {
                new.push_str(line);
                // Nothing needs the blanks at the end of a line.
                if !is_last || round + 1 < count {
                    new.push_str(&gap);
                }
            }
            self.edit(place..place, &new);
            end = place + new.len();
        }
        self.me.cursor = if goes_after { end } else { place };
    }

    /// Lines with the indentation of the current one.
    fn indented_as_here(&self, text: &str) -> String {
        let tab = self.look.tab;
        let width = |line: &str| {
            let blank = indent(line, 0).len();
            column(line, blank, tab) as isize
        };
        let here = &self.text[line_start(&self.text, self.me.cursor)..];
        let by = width(here) - width(text);
        let moved = |line: &str| {
            if line == "\n" {
                return line.to_owned();
            }
            let rest = line.trim_start_matches([' ', '\t']);
            self.blank((width(line) + by).max(0) as usize) + rest
        };
        text.split_inclusive('\n').map(moved).collect()
    }

    /// `p` on a selection, which goes to the register. With `P` it doesn't.
    pub fn put_over(&mut self, name: &str, count: usize, register: Option<char>) -> Done {
        let Some(found) = self.register(register) else {
            return complain(t!(
                "Nothing is in the register {name}",
                name = register.unwrap_or('"')
            ));
        };
        let Mode::Visual(shape) = self.me.mode else {
            return Ok(());
        };
        let keeps = matches!(name, "P" | "gP");
        let old = self.vim.registers.get('"').cloned();
        let block = (shape == Shape::Block).then(|| self.block());
        let (first, last) = self.ends();
        let row = row_of(&self.text, last);
        let was_last_row = row == last_row(&self.text);
        let had_lines_before = line_start(&self.text, first) > 0;
        if keeps {
            self.cut_selected(Some('_'));
        } else {
            self.cut_selected(None);
        }
        if keeps && let Some(old) = old {
            self.vim.registers.set('"', old);
        }
        if let Some(block) = block.filter(|block| block.rows.len() > 1)
            && found.shape == Shape::Char
            && !found.text.contains('\n')
        {
            // Each line of a block gets the same text.
            let at = self.me.cursor;
            let new = found.text.repeat(count);
            for row in block.rows.rev() {
                let start = row_start(&self.text, row);
                let place = at_column(&self.text, start, block.left, self.look.tab);
                if column(&self.text, place, self.look.tab) >= block.left {
                    self.edit(place..place, &new);
                }
            }
            self.me.cursor = at + before(&new, new.len());
            self.note_change();
            return Ok(());
        }
        let goes_after = name.starts_with('g');
        let mut is_before = true;
        match (shape, found.shape) {
            (Shape::Line, _) => {
                let needs_line = found.shape != Shape::Line;
                let is_gone = was_last_row && had_lines_before;
                if needs_line {
                    // Text without a line of its own gets one.
                    let place = match is_gone {
                        true => self.end(),
                        false => line_start(&self.text, self.me.cursor),
                    };
                    let has_text = !self.text.is_empty();
                    if has_text {
                        self.edit(place..place, "\n");
                    }
                    self.me.cursor = if is_gone { self.end() } else { place };
                } else if is_gone {
                    is_before = false;
                } else if self.text.is_empty() {
                    let mut text = found.text.repeat(count);
                    if !self.look.text.ends_with('\n') {
                        text.pop();
                    }
                    self.edit(0..0, &text);
                    self.me.cursor = first_letter(&self.text, 0);
                    self.note_change();
                    return Ok(());
                }
            }
            (_, Shape::Line) => {
                // Lines in the middle of another one part it.
                let at = self.me.cursor;
                self.edit(at..at, "\n");
                self.me.cursor = at + 1;
            }
            _ => {}
        }
        self.put_register(&found, count, is_before, goes_after);
        self.note_change();
        Ok(())
    }
}
