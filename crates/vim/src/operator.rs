//! What operators do with a part of the text, and the commands that are short for them.

use std::ops::Range;

use crate::command::{Command, Motion, What};
use crate::motion::{Reach, Way};
use crate::registers::{Register, Taken};
use crate::session::{Done, Session, beep};
use crate::text::{
    after, before, first_letter, indent, last_row, line_end, line_start, lines, row_of, row_start,
};
use crate::visual::Block;
use crate::{Ask, Shape};

/// A part of the text for an operator.
#[derive(Clone, Debug)]
pub struct Span {
    pub range: Range<usize>,
    pub shape: Shape,
    pub is_far: bool,
    /// Where the cursor goes after commands on whole lines that keep its column.
    pub rest: Option<usize>,
}

impl Session<'_> {
    pub fn operate(
        &mut self,
        name: &'static str,
        force: Option<Shape>,
        motion: &Motion,
        command: &Command,
    ) -> Done {
        let at = self.me.cursor;
        let way = self.way(motion, command.count, Some(name))?;
        self.keeps_want = false;
        if force == Some(Shape::Block) {
            let block = Block::of(
                &self.text,
                way.from.unwrap_or(at),
                way.to,
                false,
                self.look.tab,
            );
            return self.operate_block(name, &block, command);
        }
        let mut span = self.span(name, &way, at, force);
        if is_by_lines(name) && span.shape != Shape::Line {
            let last = before(&self.text, span.range.end).max(span.range.start);
            let first = row_of(&self.text, span.range.start);
            span.range = self.rows(first, row_of(&self.text, last));
            span.shape = Shape::Line;
        }
        span.rest = Some(way.from.unwrap_or(way.to).min(at));
        self.apply(name, span, command)
    }

    /// The rules of Vim for what lies between the cursor and the end of a motion.
    fn span(&self, name: &str, way: &Way, at: usize, force: Option<Shape>) -> Span {
        let from = way.from.unwrap_or(at);
        let (start, mut end) = (from.min(way.to), from.max(way.to));
        let mut reach = way.reach;
        match force {
            Some(Shape::Line) => reach = Reach::Lines,
            Some(Shape::Char) if reach == Reach::Lines => reach = Reach::Before,
            Some(Shape::Char) => {
                reach = if reach == Reach::With {
                    Reach::Before
                } else {
                    Reach::With
                };
            }
            _ => {}
        }
        let is_far = way.is_far;
        let rows = |start, end| {
            let (first, last) = (row_of(&self.text, start), row_of(&self.text, end));
            Span {
                range: self.rows(first, last),
                shape: Shape::Line,
                is_far,
                rest: None,
            }
        };
        if reach == Reach::Lines {
            return rows(start, end);
        }
        let is_in_indent = first_letter(&self.text, start) >= start
            || self.text[line_start(&self.text, start)..start]
                .trim()
                .is_empty();
        let mut goes_on = line_end(&self.text, start) < end;
        if reach == Reach::With {
            if end < line_end(&self.text, end) {
                end = after(&self.text, end);
            }
        } else if goes_on && !way.is_exact && end == line_start(&self.text, end) {
            // A motion that ends at the start of a line leaves that line alone.
            end -= 1;
            if is_in_indent && force.is_none() {
                return rows(start, end);
            }
            goes_on = line_end(&self.text, start) < end;
        }
        let rest = &self.text[end..line_end(&self.text, end)];
        if name == "d" && goes_on && force.is_none() && is_in_indent && rest.trim().is_empty() {
            return rows(start, end);
        }
        Span {
            range: start..end,
            shape: Shape::Char,
            is_far,
            rest: None,
        }
    }

    /// Whole rows with their line breaks.
    pub fn rows(&self, first: usize, last: usize) -> Range<usize> {
        lines(&self.text, first, last.min(last_row(&self.text)))
    }

    pub fn operate_lines(&mut self, name: &'static str, command: &Command) -> Done {
        let row = row_of(&self.text, self.me.cursor);
        let last = last_row(&self.text);
        let count = command.count.unwrap_or(1);
        if count > 1 && row >= last {
            return beep();
        }
        let range = self.rows(row, (row + count - 1).min(last));
        let mut span = Span {
            range,
            shape: Shape::Line,
            is_far: false,
            rest: None,
        };
        // Only copying leaves the cursor where it is.
        let at = self.me.cursor;
        let to = if name == "y" {
            at
        } else {
            first_letter(&self.text, at)
        };
        span.rest = Some(to.min(at));
        self.apply(name, span, command)
    }

    pub fn apply(&mut self, name: &'static str, span: Span, command: &Command) -> Done {
        let range = span.range.clone();
        let is_lines = span.shape == Shape::Line;
        let rest = match span.rest {
            Some(rest) if is_lines => rest.max(range.start),
            _ => range.start,
        };
        match name {
            "d" => {
                self.cut(&span, command.register);
                self.note_change();
            }
            "c" => {
                if !is_lines {
                    self.cut(&span, command.register);
                    self.me.cursor = range.start;
                    self.start_typing(1);
                    return Ok(());
                }
                self.keep(&span, command.register, true);
                // The first line stays, with its indentation.
                let kept = indent(&self.text, range.start).len();
                let end = match self.text[range.clone()].ends_with('\n') {
                    true => range.end - 1,
                    false => range.end,
                };
                self.edit(range.start + kept..end, "");
                self.me.cursor = range.start + kept;
                self.start_typing(1);
                self.has_own_indent(kept > 0);
            }
            "y" => {
                self.keep(&span, command.register, false);
                self.me.marks.insert('[', range.start);
                self.me.marks.insert(']', before(&self.text, range.end));
                self.me.cursor = rest;
            }
            ">" | "<lt>" => {
                // Only on a selection is the count one of steps.
                let is_selected = matches!(command.what, What::Selected(_));
                let steps = if is_selected {
                    command.count.unwrap_or(1)
                } else {
                    1
                };
                self.shift(&range, steps as isize * if name == ">" { 1 } else { -1 });
                self.me.cursor = first_letter(&self.text, range.start);
                self.note_change();
            }
            "=" => {
                let last = row_of(&self.text, before(&self.text, range.end).max(range.start));
                self.me.cursor = first_letter(&self.text, range.start);
                return self.ask(Ask::Format(row_of(&self.text, range.start), last));
            }
            "gc" => {
                self.toggle_comments(&range);
                self.me.cursor = first_letter(&self.text, range.start);
                self.note_change();
            }
            "gq" | "gw" => {
                let at = self.me.cursor;
                let row = self.wrap(&range);
                self.me.cursor = match name {
                    "gq" => first_letter(&self.text, row_start(&self.text, row)),
                    _ => at,
                };
                self.note_change();
            }
            _ => {
                let old = &self.text[range.clone()];
                let new = change_case(old, name);
                self.edit(range.clone(), &new);
                self.me.cursor = rest;
                self.note_change();
            }
        }
        Ok(())
    }

    /// Copies a part of the text into the registers.
    pub fn keep(&mut self, span: &Span, name: Option<char>, is_cut: bool) {
        let mut text = self.text[span.range.clone()].to_owned();
        let is_lines = span.shape == Shape::Line;
        if is_lines && !text.ends_with('\n') {
            text.push('\n');
        }
        let is_long = is_lines || text.contains('\n');
        let taken = match (is_cut, is_long, span.is_far) {
            (false, ..) => Taken::Copied,
            (_, true, _) => Taken::Lines,
            (_, _, true) => Taken::Both,
            _ => Taken::Small,
        };
        self.keep_text(
            name,
            Register {
                text,
                shape: span.shape,
            },
            taken,
        );
    }

    pub fn keep_text(&mut self, name: Option<char>, register: Register, taken: Taken) {
        let is_shared = match name {
            Some('+' | '*') => true,
            None | Some('"') => self.vim.uses_clipboard,
            _ => false,
        };
        if is_shared {
            self.out.copied = Some(register.text.clone());
        }
        let name = name.map(|name| if name == '*' { '+' } else { name });
        if is_shared {
            self.vim.registers.set('+', register.clone());
        }
        self.vim.registers.keep(name, register, taken);
    }

    pub fn cut(&mut self, span: &Span, name: Option<char>) {
        if span.range.is_empty() {
            self.me.cursor = span.range.start;
            return;
        }
        self.keep(span, name, true);
        let Range { mut start, end } = span.range.clone();
        if span.shape == Shape::Line {
            let row = row_of(&self.text, start);
            // Marks go with their lines.
            self.me.marks.retain(|name, at| {
                !name.is_ascii_alphabetic() || *at < span.range.start || *at >= span.range.end
            });
            // Without a line break of its own, the last line takes the one before it.
            if !self.text[..end].ends_with('\n') && start > 0 {
                start -= 1;
            }
            self.edit(start..end, "");
            let row = row.min(last_row(&self.text));
            self.me.cursor = first_letter(&self.text, row_start(&self.text, row));
        } else {
            self.edit(start..end, "");
            self.me.cursor = start;
        }
    }

    /// Moves lines by steps of indentation, in or out. Empty lines stay empty.
    pub fn shift(&mut self, range: &Range<usize>, steps: isize) {
        let tab = self.look.tab;
        let unit = crate::text::column(self.look.indent, self.look.indent.len(), tab).max(1);
        let old = &self.text[range.clone()];
        let mut new = String::with_capacity(old.len() + 64);
        for line in old.split_inclusive('\n') {
            let rest = line.trim_start_matches([' ', '\t']);
            if rest.is_empty() || rest == "\n" && line == "\n" {
                new.push_str(line);
                continue;
            }
            let blank = line.len() - rest.len();
            let width = crate::text::column(line, blank, tab) as isize;
            let width = (width + steps * unit as isize).max(0) as usize;
            new.push_str(&self.blank(width));
            new.push_str(rest);
        }
        self.edit(range.clone(), &new);
    }

    /// So many columns of indentation, with tabs if this file uses them.
    pub fn blank(&self, width: usize) -> String {
        if self.look.indent.starts_with('\t') {
            let tab = self.look.tab;
            return "\t".repeat(width / tab) + &" ".repeat(width % tab);
        }
        " ".repeat(width)
    }

    fn toggle_comments(&mut self, range: &Range<usize>) {
        let sign = self.look.comment;
        let start = line_start(&self.text, range.start);
        let old = &self.text[start..range.end];
        let filled = || old.lines().filter(|line| !line.trim().is_empty());
        let blank = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
        let is_all = filled().all(|line| line[blank(line)..].starts_with(sign));
        let least = filled().map(blank).min().unwrap_or(0);
        let mut new = String::new();
        for line in old.split_inclusive('\n') {
            if line.trim().is_empty() {
                new.push_str(line);
            } else if is_all {
                let at = blank(line);
                let rest = &line[at + sign.len()..];
                new.push_str(&line[..at]);
                new.push_str(rest.strip_prefix(' ').unwrap_or(rest));
            } else {
                new.push_str(&line[..least]);
                new.push_str(sign);
                new.push(' ');
                new.push_str(&line[least..]);
            }
        }
        self.edit(start..range.end, &new);
    }

    /// `gq`: breaks long lines and joins short ones, for comments and notes. Gives the
    /// last row that it wrote.
    fn wrap(&mut self, range: &Range<usize>) -> usize {
        const WIDTH: usize = 79;
        let start = line_start(&self.text, range.start);
        let old = self.text[start..range.end].to_owned();
        let sign = self.look.comment;
        let lead = |line: &str| {
            let rest = line.trim_start();
            let blank = &line[..line.len() - rest.len()];
            let mark = [sign, "*", "#"].into_iter().find(|mark| {
                rest.strip_prefix(mark)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            });
            format!("{blank}{}", mark.unwrap_or(""))
        };
        let mut new = String::new();
        let mut current = String::new();
        let mut current_lead: Option<String> = None;
        for line in old.lines() {
            let head = lead(line);
            let words = &line[head.len()..];
            if words.trim().is_empty() || current_lead.as_ref().is_some_and(|it| *it != head) {
                if !current.is_empty() {
                    new.push_str(&current);
                    new.push('\n');
                    current.clear();
                }
                current_lead = None;
                if words.trim().is_empty() {
                    new.push_str(line.trim_end());
                    new.push('\n');
                    continue;
                }
            }
            for word in words.split_whitespace() {
                let gap = usize::from(!current.is_empty());
                if !current.is_empty()
                    && current.chars().count() + gap + word.chars().count() > WIDTH
                {
                    new.push_str(&current);
                    new.push('\n');
                    current.clear();
                }
                if current.is_empty() {
                    current.push_str(&head);
                    if !head.trim().is_empty() {
                        current.push(' ');
                    }
                } else {
                    current.push(' ');
                }
                current.push_str(word);
            }
            current_lead = Some(head);
        }
        if !current.is_empty() {
            new.push_str(&current);
            new.push('\n');
        }
        if !old.ends_with('\n') {
            new.pop();
        }
        let last = new.trim_end_matches('\n').matches('\n').count();
        self.edit(start..range.end, &new);
        row_of(&self.text, start) + last
    }

    /// `J`, and `gJ` without spaces between the lines.
    pub fn join(&mut self, first: usize, count: usize, has_spaces: bool) -> Done {
        let last = last_row(&self.text);
        if first + 1 > last {
            return beep();
        }
        for _ in 0..count.max(2) - 1 {
            if first >= last_row(&self.text) {
                break;
            }
            let end = line_end(&self.text, row_start(&self.text, first));
            let next = end + 1;
            if !has_spaces {
                self.edit(end..next, "");
                self.me.cursor = end;
                continue;
            }
            let blank = indent(&self.text, next).len();
            let rest = &self.text[next + blank..line_end(&self.text, next)];
            let line = &self.text[line_start(&self.text, end)..end];
            let needs_space = !rest.is_empty()
                && !rest.starts_with(')')
                && !line.is_empty()
                && !line.ends_with([' ', '\t']);
            let space = if needs_space { " " } else { "" };
            self.edit(end..next + blank, space);
            self.me.cursor = end;
        }
        self.note_change();
        Ok(())
    }

    /// `<C-a>` and `<C-x>`: adds to the number under the cursor or after it.
    pub fn add_to_number(&mut self, amount: i64) -> Done {
        let at = self.me.cursor;
        let end = line_end(&self.text, at);
        let Some((range, new)) = added(&self.text, at, end, amount, true) else {
            return beep();
        };
        let start = range.start;
        self.edit(range, &new);
        self.me.cursor = start + new.len() - 1;
        self.note_change();
        Ok(())
    }

    /// The same in each selected line. `g<C-a>` adds one more in every line.
    pub fn add_to_numbers(&mut self, ranges: Vec<Range<usize>>, amount: i64, grows: bool) -> Done {
        let mut shift = 0isize;
        let mut step = 1;
        for range in ranges {
            let start = (range.start as isize + shift) as usize;
            let end = (range.end as isize + shift) as usize;
            let by = if grows { amount * step } else { amount };
            let Some((range, new)) = added(&self.text, start, end, by, false) else {
                continue;
            };
            shift += new.len() as isize - range.len() as isize;
            self.edit(range, &new);
            step += 1;
        }
        self.note_change();
        Ok(())
    }

    pub fn act(&mut self, name: &'static str, letter: Option<char>, command: &Command) -> Done {
        let count = command.count;
        let times = count.unwrap_or(1);
        let at = self.me.cursor;
        let is_empty = line_start(&self.text, at) == line_end(&self.text, at);
        let short = |session: &mut Self, operator, motion| {
            session.operate(operator, None, &Motion::named(motion), command)
        };
        match name {
            "~" if is_empty => beep(),
            "x" | "<Del>" => short(self, "d", "l"),
            "X" => short(self, "d", "h"),
            "D" => short(self, "d", "$"),
            "C" => short(self, "c", "$"),
            "s" if is_empty => {
                self.start_typing(1);
                Ok(())
            }
            "s" => short(self, "c", "l"),
            "S" => self.operate_lines("c", command),
            "Y" => self.operate_lines("y", command),
            "~" => {
                let mut end = at;
                for _ in 0..times {
                    end = after(&self.text, end).min(line_end(&self.text, at));
                }
                let new = change_case(&self.text[at..end], "g~");
                self.edit(at..end, &new);
                self.me.cursor = at + new.len();
                self.note_change();
                Ok(())
            }
            "r" => self.replace_letters(letter.unwrap_or(' '), times),
            "J" | "gJ" => self.join(row_of(&self.text, at), times, name == "J"),
            "<C-a>" => self.add_to_number(times as i64),
            "<C-x>" => self.add_to_number(-(times as i64)),
            "p" | "P" | "gp" | "gP" | "]p" | "[p" => self.put(name, times, command.register),
            "." => self.repeat(count),
            "u" => self.ask(Ask::Undo(times)),
            "<C-r>" => self.ask(Ask::Redo(times)),
            "v" | "V" | "<C-v>" => {
                self.start_visual(name, count);
                Ok(())
            }
            "gv" => self.select_last(),
            "i" | "<Insert>" | "I" | "a" | "A" | "o" | "O" | "gi" | "gI" | "R" => {
                self.enter_typing(name, times)
            }
            "&" => self.repeat_substitution(false),
            "g&" => self.repeat_substitution(true),
            _ => self.act_around(name, letter, count),
        }
    }

    fn replace_letters(&mut self, letter: char, count: usize) -> Done {
        let at = self.me.cursor;
        let line = &self.text[at..line_end(&self.text, at)];
        if line.chars().count() < count {
            return beep();
        }
        let end = at + line.chars().take(count).map(char::len_utf8).sum::<usize>();
        if letter == '\n' {
            let blank = indent(&self.text, at);
            let before = at - line_start(&self.text, at);
            let blank = blank[..blank.len().min(before)].to_owned();
            // The blanks around the break go, as when it is typed.
            let end = end + self.text[end..].len()
                - self.text[end..].trim_start_matches([' ', '\t']).len();
            let blank = if end == line_end(&self.text, end) {
                ""
            } else {
                &blank
            };
            self.edit(at..end, &format!("\n{blank}"));
            self.me.cursor = at + 1 + blank.len().saturating_sub(1);
        } else {
            let new = letter.to_string().repeat(count);
            self.edit(at..end, &new);
            self.me.cursor = at + new.len() - letter.len_utf8();
        }
        self.note_change();
        Ok(())
    }
}

/// Some operators always take whole lines.
pub fn is_by_lines(name: &str) -> bool {
    matches!(name, ">" | "<lt>" | "=" | "gc" | "gq" | "gw")
}

pub fn change_case(text: &str, name: &str) -> String {
    let turned = |letter: char| -> String {
        match name {
            "gu" | "u" => letter.to_lowercase().collect(),
            "gU" | "U" => letter.to_uppercase().collect(),
            "g?" => match letter {
                'a'..='z' => ((letter as u8 - b'a' + 13) % 26 + b'a') as char,
                'A'..='Z' => ((letter as u8 - b'A' + 13) % 26 + b'A') as char,
                _ => letter,
            }
            .to_string(),
            _ if letter.is_uppercase() => letter.to_lowercase().collect(),
            _ => letter.to_uppercase().collect(),
        }
    };
    text.chars().map(turned).collect()
}

/// Finds a number in a part of a line and adds to it.
fn added(
    text: &str,
    at: usize,
    end: usize,
    amount: i64,
    looks_back: bool,
) -> Option<(Range<usize>, String)> {
    let start = if looks_back { line_start(text, at) } else { at };
    let line = &text[start..end];
    let bytes = line.as_bytes();
    let mut place = 0;
    while place < bytes.len() {
        if !line.is_char_boundary(place) {
            place += 1;
            continue;
        }
        let rest = &line[place..];
        let marked = |sign: &str, digits: fn(char) -> bool| {
            let after = rest.strip_prefix(sign)?;
            let length = after
                .find(|letter: char| !digits(letter))
                .unwrap_or(after.len());
            (length > 0).then_some(length)
        };
        for (sign, radix) in [("0x", 16), ("0X", 16), ("0b", 2), ("0B", 2)] {
            let digits: fn(char) -> bool = match radix {
                16 => |letter| letter.is_ascii_hexdigit(),
                _ => |letter| matches!(letter, '0' | '1'),
            };
            let Some(length) = marked(sign, digits) else {
                continue;
            };
            let whole = place..place + 2 + length;
            if start + whole.end <= at && looks_back {
                continue;
            }
            let number = &line[place + 2..whole.end];
            let value = u64::from_str_radix(number, radix).ok()?;
            let value = value.wrapping_add_signed(amount);
            let is_upper = number.chars().rev().find(char::is_ascii_alphabetic);
            let new = match (radix, is_upper.is_some_and(|it| it.is_ascii_uppercase())) {
                (2, _) => format!("{value:0length$b}"),
                (_, true) => format!("{value:0length$X}"),
                _ => format!("{value:0length$x}"),
            };
            return Some((
                start + whole.start..start + whole.end,
                format!("{sign}{new}"),
            ));
        }
        if !bytes[place].is_ascii_digit() {
            place += 1;
            continue;
        }
        let length = rest
            .find(|letter: char| !letter.is_ascii_digit())
            .unwrap_or(rest.len());
        let stop = place + length;
        if start + stop <= at && looks_back {
            place = stop;
            continue;
        }
        let has_minus = place > 0 && bytes[place - 1] == b'-';
        let digits = &line[place..stop];
        let value: i64 = digits.parse().ok()?;
        let value = if has_minus { -value } else { value };
        let sum = value.checked_add(amount)?;
        let from = if has_minus { place - 1 } else { place };
        // Zeros at the start stay, so that names such as part-007 keep their length.
        let width = if digits.starts_with('0') && length > 1 {
            length
        } else {
            0
        };
        let sign = if sum < 0 { "-" } else { "" };
        let new = format!("{sign}{:0width$}", sum.unsigned_abs());
        return Some((start + from..start + stop, new));
    }
    None
}
