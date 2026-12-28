//! Insert and Replace mode.
//!
//! While someone types, the editor writes and this only sees the result at the end.
//! Macros and `.` type here instead.

use crate::registers::Register;
use crate::session::{Done, Session, beep};
use crate::text::{
    after, at_column, before, char_at, class, column, first_letter, indent, line_end, line_start,
    row_of, row_start,
};
use crate::visual::Block;
use crate::{Ask, Key, Mode, Next, Shape};

pub struct Insertion {
    /// The text when typing started, to find what was typed.
    old: String,
    /// The text as the editor got it. It writes by itself after that.
    pub seen: Option<String>,
    pub start: usize,
    count: usize,
    /// Began with `o` or `O`, so each repetition gets a line of its own.
    opens: bool,
    /// The indentation came from us and goes again if nothing follows it.
    has_indent: bool,
    /// The other lines of a block, which get the same text.
    block: Option<Others>,
    /// What Replace mode wrote over, for the Backspace key.
    replaced: Vec<Option<char>>,
}

struct Others {
    /// Where the cursor goes at the end. After a change it stays behind the text.
    corner: Option<usize>,
    rows: Vec<usize>,
    column: usize,
    to_ends: bool,
}

impl Session<'_> {
    pub fn start_typing(&mut self, count: usize) {
        self.me.mode = Mode::Insert;
        self.me.insertion = Some(Insertion {
            old: self.text.clone(),
            seen: None,
            start: self.me.cursor,
            count,
            opens: false,
            has_indent: false,
            block: None,
            replaced: Vec::new(),
        });
    }

    pub fn has_own_indent(&mut self, has: bool) {
        if let Some(insertion) = &mut self.me.insertion {
            insertion.has_indent = has;
        }
    }

    pub fn start_block_typing(
        &mut self,
        block: &Block,
        column: usize,
        is_after: bool,
        is_change: bool,
    ) {
        self.start_typing(1);
        let corner = (!is_change).then(|| self.corner(block));
        let tab = self.look.tab;
        let width = |row| {
            let start = row_start(&self.text, row);
            crate::text::column(&self.text, line_end(&self.text, start), tab)
        };
        let rows = (block.rows.start + 1..block.rows.end)
            .filter(|row| is_after || width(*row) > column || is_change && width(*row) >= column)
            .collect();
        if let Some(insertion) = &mut self.me.insertion {
            insertion.block = Some(Others {
                corner,
                rows,
                column,
                to_ends: is_after && block.to_ends,
            });
        }
    }

    pub fn enter_typing(&mut self, name: &str, count: usize) -> Done {
        let at = self.me.cursor;
        let (start, end) = (line_start(&self.text, at), line_end(&self.text, at));
        let mut has_indent = false;
        self.me.cursor = match name {
            "I" => {
                let line = &self.text[start..end];
                start + (line.len() - line.trim_start_matches([' ', '\t']).len())
            }
            "gI" => start,
            "a" => {
                if at < end {
                    after(&self.text, at)
                } else {
                    at
                }
            }
            "A" => end,
            "gi" => match self.me.marks.get(&'^') {
                Some(last) => (*last).min(self.end()),
                None => at,
            },
            "o" | "O" => {
                let blank = indent(&self.text, at).to_owned();
                has_indent = !blank.is_empty();
                if name == "o" {
                    self.edit(end..end, &format!("\n{blank}"));
                    end + 1 + blank.len()
                } else {
                    self.edit(start..start, &format!("{blank}\n"));
                    start + blank.len()
                }
            }
            _ => at,
        };
        self.start_typing(count);
        if name == "R" {
            self.me.mode = Mode::Replace;
        }
        if let Some(insertion) = &mut self.me.insertion {
            insertion.opens = matches!(name, "o" | "O");
            insertion.has_indent = has_indent;
        }
        Ok(())
    }

    pub fn insert_key(&mut self, key: Key, is_live: bool) -> Done {
        let is_replacing = self.me.mode == Mode::Replace;
        match key {
            Key::Escape | Key::Ctrl('[' | 'c') => {
                self.finish_typing();
                Ok(())
            }
            Key::Ctrl('r' | 'v' | 'q') => {
                self.me.pending.push(key);
                Ok(())
            }
            Key::Ctrl('o') => {
                let is_end = self.me.cursor == line_end(&self.text, self.me.cursor);
                let mode = self.me.mode;
                let at = self.me.cursor;
                self.finish_typing();
                self.me.cursor = at;
                self.me.once = Some(mode);
                if is_end {
                    // Commands such as `<C-o>$` come back behind the last letter.
                    let start = line_start(&self.text, at);
                    self.me.marks.insert('\0', at);
                    self.me.cursor = before(&self.text, at).max(start);
                }
                Ok(())
            }
            Key::Ctrl('n' | 'p') => self.ask(Ask::Complete),
            Key::Ctrl('h' | 'j' | 'm' | 'i') if is_live && !is_replacing => {
                self.out.is_taken = false;
                Ok(())
            }
            Key::Ctrl(_) => self.type_control(key),
            _ if is_live && !is_replacing => {
                self.out.is_taken = false;
                Ok(())
            }
            _ => {
                self.type_key(key);
                Ok(())
            }
        }
    }

    /// The second key after `<C-r>` or `<C-v>`.
    pub fn insert_pending(&mut self, key: Key) -> Done {
        let first = self.me.pending.first().copied();
        self.me.pending.clear();
        match (first, key) {
            (_, Key::Escape) => Ok(()),
            (Some(Key::Ctrl('r')), Key::Char(name)) => {
                let Some(found) = self.register(Some(name)) else {
                    return beep();
                };
                self.write(&found.text);
                Ok(())
            }
            (Some(Key::Ctrl('v' | 'q')), Key::Char(letter)) => {
                self.type_key(Key::Char(letter));
                Ok(())
            }
            (Some(Key::Ctrl('v' | 'q')), Key::Tab) => {
                self.write("\t");
                Ok(())
            }
            _ => beep(),
        }
    }

    fn type_control(&mut self, key: Key) -> Done {
        let at = self.me.cursor;
        let start = line_start(&self.text, at);
        match key {
            Key::Ctrl('h') => self.type_key(Key::Backspace),
            Key::Ctrl('j' | 'm') => self.type_key(Key::Enter),
            Key::Ctrl('i') => self.type_key(Key::Tab),
            Key::Ctrl('w') if at == start => self.type_key(Key::Backspace),
            Key::Ctrl('w') => {
                let typed = self.typed_from();
                let line = &self.text[..at];
                let mut from = start + self.text[start..at].trim_end_matches([' ', '\t']).len();
                if from > start {
                    let kind = class(&self.text, before(line, from), false);
                    while from > start && class(&self.text, before(line, from), false) == kind {
                        from = before(line, from);
                    }
                }
                // What was there before goes with the next press.
                let from = if typed < at { from.max(typed) } else { from };
                self.edit(from..at, "");
                self.me.cursor = from;
            }
            Key::Ctrl('u') if at == start => self.type_key(Key::Backspace),
            Key::Ctrl('u') => {
                let typed = self.typed_from();
                let letters = start + indent(&self.text, at).len();
                let from = match () {
                    () if typed > start && typed < at => typed,
                    () if letters < at => letters,
                    () => start,
                };
                self.edit(from..at, "");
                self.me.cursor = from;
            }
            Key::Ctrl('t' | 'd') => {
                let end = line_end(&self.text, at);
                let old = end - start;
                let steps: isize = if key == Key::Ctrl('t') { 1 } else { -1 };
                let is_blank = self.text[start..end].trim().is_empty();
                if is_blank && steps > 0 {
                    // Even an empty line gets it, because text will follow.
                    self.edit(at..at, self.look.indent);
                    self.me.cursor = at + self.look.indent.len();
                    return Ok(());
                }
                // To the next full step, not by a whole one.
                let blank = indent(&self.text, at).len();
                let unit = self.look.indent.len().max(1);
                let width = column(&self.text, start + blank, self.look.tab);
                let width = match steps > 0 {
                    true => width / unit * unit + unit,
                    false => width.saturating_sub(1) / unit * unit,
                };
                self.edit(start..start + blank, &self.blank(width));
                let new = line_end(&self.text, start) - start;
                self.me.cursor = (at + new).saturating_sub(old).max(start);
            }
            Key::Ctrl(sign @ ('e' | 'y')) => {
                let row = row_of(&self.text, at);
                let other = match sign {
                    'y' if row == 0 => return beep(),
                    'y' => row - 1,
                    _ if row >= crate::text::last_row(&self.text) => return beep(),
                    _ => row + 1,
                };
                let wanted = column(&self.text, at, self.look.tab);
                let place = at_column(
                    &self.text,
                    row_start(&self.text, other),
                    wanted,
                    self.look.tab,
                );
                let Some(letter) = char_at(&self.text, place).filter(|it| *it != '\n') else {
                    return beep();
                };
                self.write(letter.encode_utf8(&mut [0; 4]));
            }
            Key::Ctrl('a') => {
                let Some(last) = self.register(Some('.')) else {
                    return beep();
                };
                self.write(&last.text);
            }
            _ => self.out.is_taken = false,
        }
        Ok(())
    }

    fn typed_from(&self) -> usize {
        self.me
            .insertion
            .as_ref()
            .map_or(0, |insertion| insertion.start)
    }

    fn write(&mut self, text: &str) {
        let at = self.me.cursor;
        self.edit(at..at, text);
        self.me.cursor = at + text.len();
        self.has_own_indent(false);
    }

    /// Types what `.` repeats. Its lines have their indentation already.
    pub fn type_text(&mut self, text: &str) -> Done {
        if self.me.mode == Mode::Replace {
            for letter in text.chars() {
                self.type_key(if letter == '\n' {
                    Key::Enter
                } else {
                    Key::Char(letter)
                });
            }
        } else if !text.is_empty() {
            self.write(text);
        }
        Ok(())
    }

    fn type_key(&mut self, key: Key) {
        let at = self.me.cursor;
        let end = line_end(&self.text, at);
        let is_replacing = self.me.mode == Mode::Replace;
        match key {
            Key::Char(letter) => {
                let old = char_at(&self.text, at).filter(|_| is_replacing && at < end);
                let to = if old.is_some() {
                    after(&self.text, at)
                } else {
                    at
                };
                self.edit(at..to, letter.encode_utf8(&mut [0; 4]));
                self.me.cursor = at + letter.len_utf8();
                if let Some(insertion) = &mut self.me.insertion {
                    insertion.replaced.push(old);
                    insertion.has_indent = false;
                }
            }
            Key::Enter => {
                let start = line_start(&self.text, at);
                let blank = indent(&self.text, at);
                let blank = blank[..blank.len().min(at - start)].to_owned();
                let has_indent = self.me.insertion.as_ref().is_some_and(|it| it.has_indent);
                // Blanks before the break would stay at the end of the line.
                let from = if has_indent { start } else { at };
                let rest = &self.text[at..end];
                let skipped = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                let to = if is_replacing { at } else { at + skipped };
                self.edit(from..to, &format!("\n{blank}"));
                self.me.cursor = from + 1 + blank.len();
                self.has_own_indent(!blank.is_empty());
            }
            Key::Tab => {
                if self.look.indent.starts_with('\t') {
                    self.write("\t");
                } else {
                    let unit = self.look.indent.len().max(1);
                    let column = column(&self.text, at, self.look.tab);
                    self.write(&" ".repeat(unit - column % unit));
                }
            }
            Key::Backspace if is_replacing => {
                let Some(insertion) = &mut self.me.insertion else {
                    return;
                };
                let last = insertion.replaced.pop();
                if at == 0 || at == line_start(&self.text, at) {
                    return;
                }
                let from = before(&self.text, at);
                if let Some(old) = last {
                    self.edit(from..at, &old.map(String::from).unwrap_or_default());
                }
                self.me.cursor = from;
            }
            Key::Backspace if at > 0 => {
                let from = before(&self.text, at);
                self.edit(from..at, "");
                self.me.cursor = from;
                self.has_own_indent(false);
            }
            Key::Delete if at < self.end() => {
                self.edit(at..after(&self.text, at), "");
            }
            Key::Left if at > 0 => self.me.cursor = before(&self.text, at),
            Key::Right if at < end => self.me.cursor = after(&self.text, at),
            Key::Home => self.me.cursor = line_start(&self.text, at),
            Key::End => self.me.cursor = end,
            _ => {}
        }
    }

    /// What was typed since the mode began.
    fn typed(&self, insertion: &Insertion) -> String {
        let (old, new) = (insertion.old.as_bytes(), self.text.as_bytes());
        let start = insertion.start.min(old.len()).min(new.len());
        let same = old[..start]
            .iter()
            .zip(&new[..start])
            .take_while(|(one, two)| one == two);
        let start = same.count();
        let (old_rest, new_rest) = (old[start..].iter().rev(), new[start..].iter().rev());
        let end = new.len()
            - old_rest
                .zip(new_rest)
                .take_while(|(one, two)| one == two)
                .count();
        self.text.get(start..end).unwrap_or_default().to_owned()
    }

    /// Back to Normal mode.
    pub fn finish_typing(&mut self) {
        let Some(insertion) = self.me.insertion.take() else {
            self.me.mode = Mode::Normal;
            return;
        };
        let is_replacing = self.me.mode == Mode::Replace;
        let at = self.me.cursor;
        let typed = match is_replacing {
            true if insertion.start <= at => self.text[insertion.start..at].to_owned(),
            _ => self.typed(&insertion),
        };
        if insertion.count > 1 && (insertion.opens || !typed.is_empty()) {
            if insertion.opens {
                for _ in 1..insertion.count {
                    let at = self.me.cursor;
                    let end = line_end(&self.text, at);
                    let blank = indent(&self.text, at).to_owned();
                    // Indentation that nothing followed stays with the last line.
                    let start = line_start(&self.text, at);
                    let is_bare = typed.is_empty() && insertion.has_indent;
                    let from = if is_bare { start } else { end };
                    self.edit(from..end, &format!("\n{blank}{typed}"));
                    self.me.cursor = from + 1 + blank.len() + typed.len();
                }
            } else if is_replacing {
                let _ = self.type_text(&typed.repeat(insertion.count - 1));
            } else {
                self.write(&typed.repeat(insertion.count - 1));
            }
        }
        let mut corner = None;
        if let Some(others) = &insertion.block
            && !typed.contains('\n')
            && !typed.is_empty()
        {
            for row in others.rows.iter().rev() {
                let start = row_start(&self.text, *row);
                if !others.to_ends {
                    self.fill_to(start, others.column);
                }
                let place = match others.to_ends {
                    true => line_end(&self.text, start),
                    false => at_column(&self.text, start, others.column, self.look.tab),
                };
                self.edit(place..place, &typed);
            }
            corner = others.corner;
        }
        self.drop_indent(&insertion, &typed);
        let at = self.me.cursor;
        self.me.marks.insert('^', at);
        self.note_change();
        if !self.is_repeat {
            if let Some(change) = &mut self.vim.last_change {
                change.inserted = typed.clone();
            }
            let register = Register {
                text: typed,
                shape: Shape::Char,
            };
            self.vim.registers.set('.', register);
        }
        self.me.mode = Mode::Normal;
        self.me.want = None;
        self.me.cursor = match corner {
            Some(corner) => corner,
            None if at > line_start(&self.text, at) => before(&self.text, at),
            None => at,
        };
    }

    /// Indentation that nothing followed goes away.
    fn drop_indent(&mut self, insertion: &Insertion, typed: &str) {
        let at = self.me.cursor;
        let (start, end) = (line_start(&self.text, at), line_end(&self.text, at));
        let last = typed.rsplit('\n').next().unwrap_or_default();
        let is_ours = insertion.has_indent && last.is_empty() || typed.contains('\n');
        let is_blank = self.text[start..end].trim().is_empty() && last.trim().is_empty();
        if is_ours && is_blank && at == end && start < end {
            self.edit(start..end, "");
            self.me.cursor = start;
        }
    }

    /// Runs keys as if they were typed, for `:normal`.
    pub fn play(&mut self, keys: Vec<Key>) {
        for key in keys {
            self.take_quietly(Next {
                key,
                is_live: false,
            });
        }
        for _ in 0..3 {
            let is_idle = self.me.mode == Mode::Normal
                && self.me.pending.is_empty()
                && self.me.prompt.is_none();
            if is_idle {
                break;
            }
            self.take_quietly(Next {
                key: Key::Escape,
                is_live: false,
            });
        }
    }

    pub fn first_letter_of_row(&self, row: usize) -> usize {
        first_letter(&self.text, row_start(&self.text, row))
    }
}
