//! One key, or the rest of a macro, from start to end. It works on a copy of the text
//! and collects what the editor has to do.

use clover_words::t;
use std::ops::Range;

use crate::command::{Command, Parsed, What, is_change, parse};
use crate::text::{after, before, column, line_end, line_start, row_of, row_start};
use crate::{
    Ask, Change, Edit, Key, Local, Look, Mode, Next, Outcome, Prompt, Shape, Vim, Want, visual,
};

/// A command failed, which also ends a macro.
#[derive(Debug)]
pub struct Stop(pub Option<String>);

pub type Done = Result<(), Stop>;

pub fn beep<T>() -> Result<T, Stop> {
    Err(Stop(None))
}

pub fn complain<T>(message: impl Into<String>) -> Result<T, Stop> {
    Err(Stop(Some(message.into())))
}

/// A macro that calls itself would go on forever.
const MOST_KEYS: usize = 100_000;
/// With more edits than this, the editor gets one that replaces everything between them.
const MOST_EDITS: usize = 100;

pub struct Session<'a> {
    pub vim: &'a mut Vim,
    pub me: &'a mut Local,
    pub look: &'a Look<'a>,
    pub text: String,
    pub out: Outcome,
    /// The command moved the cursor up or down and keeps the column.
    pub keeps_want: bool,
    /// `.` is running, so nothing is remembered for it.
    pub is_repeat: bool,
    /// The starts of the lines that `:g` still has to visit. `None` for a deleted one.
    pub marked: Vec<Option<usize>>,
}

impl<'a> Session<'a> {
    pub fn new(vim: &'a mut Vim, me: &'a mut Local, look: &'a Look<'a>) -> Self {
        let text = look.text.to_owned();
        let out = Outcome::default();
        Session {
            vim,
            me,
            look,
            text,
            out,
            keeps_want: false,
            is_repeat: false,
            marked: Vec::new(),
        }
    }

    pub fn run(mut self) -> Outcome {
        // What the editor wrote by itself since the last key.
        let seen = self.me.insertion.as_mut().and_then(|it| it.seen.take());
        if let Some(edit) = seen.and_then(|seen| difference(&seen, &self.text)) {
            self.me.move_places(&edit.range, edit.text.len());
        }
        self.me.settle_places(&self.text);
        self.notice();
        let mut keys = 0;
        while let Some(next) = self.vim.queue.pop_front() {
            keys += 1;
            if keys > MOST_KEYS {
                self.vim.queue.clear();
                self.out.message = Some(t("The macro was stopped, because it didn't end").into());
                break;
            }
            self.take(next);
            if self.out.ask.is_some() {
                break;
            }
        }
        self.out.has_more = !self.vim.queue.is_empty();
        self.finish()
    }

    fn finish(mut self) -> Outcome {
        self.settle();
        if let Some(insertion) = &mut self.me.insertion {
            insertion.seen = Some(self.text.clone());
        }
        if self.out.edits.len() > MOST_EDITS {
            let whole = difference(self.look.text, &self.text);
            self.out.edits = whole.into_iter().collect();
        }
        let (ranges, _) = self.me.selections(&self.text, self.look.tab);
        self.me.shown = match (ranges.first(), ranges.last()) {
            (Some(first), Some(last)) => Some(first.start..last.end),
            _ => None,
        };
        self.out
    }

    /// The mouse, the arrow keys while typing, or the program moved the cursor.
    fn notice(&mut self) {
        let selection = self.look.selection.clone();
        if self.me.shown.as_ref() == Some(&selection) && !self.me.is_typing() {
            return;
        }
        match self.me.mode {
            Mode::Insert | Mode::Replace => {
                self.me.cursor = selection.end;
                return;
            }
            _ => {}
        }
        self.me.want = None;
        if selection.is_empty() {
            self.me.cursor = selection.start;
            self.me.mode = Mode::Normal;
        } else {
            let last = before(&self.text, selection.end);
            self.me.mode = Mode::Visual(Shape::Char);
            (self.me.anchor, self.me.cursor) = match self.look.is_reversed {
                true => (last, selection.start),
                false => (selection.start, last),
            };
        }
        self.me.to_ends = false;
        self.settle();
    }

    /// The end of the last line. A line break after it starts no other line.
    pub fn end(&self) -> usize {
        self.text.len() - usize::from(self.text.ends_with('\n'))
    }

    /// Puts the cursor where it may rest in this mode.
    pub fn settle(&mut self) {
        // While typing, a line can begin at the end of the text.
        let is_typing = matches!(self.me.mode, Mode::Insert | Mode::Replace);
        let end = if is_typing {
            self.text.len()
        } else {
            self.end()
        };
        self.me.cursor = self.floor(self.me.cursor.min(end));
        self.me.anchor = self.floor(self.me.anchor.min(end));
        if self.me.mode == Mode::Normal && self.me.once.is_none() {
            let start = line_start(&self.text, self.me.cursor);
            if self.me.cursor == line_end(&self.text, self.me.cursor) && self.me.cursor > start {
                self.me.cursor = before(&self.text, self.me.cursor);
            }
        }
    }

    fn floor(&self, mut at: usize) -> usize {
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    fn take(&mut self, next: Next) {
        let Next { key, is_live } = next;
        if is_live && let Some((_, keys)) = &mut self.vim.recording {
            keys.push(key);
        }
        self.out.is_taken = true;
        let result = if self.me.confirm.is_some() {
            self.confirm_key(key)
        } else if self.me.prompt.is_some() {
            self.prompt_key(key)
        } else if matches!(self.me.mode, Mode::Insert | Mode::Replace) {
            match self.me.pending.is_empty() {
                true => self.insert_key(key, is_live),
                false => self.insert_pending(key),
            }
        } else {
            self.command_key(key)
        };
        if let Err(Stop(message)) = result {
            self.vim.queue.clear();
            self.me.pending.clear();
            if message.is_some() {
                self.out.message = message;
            }
            self.settle();
        }
    }

    /// For keys inside of a command, whose failure only ends themselves.
    pub fn take_quietly(&mut self, next: Next) {
        let queue = std::mem::take(&mut self.vim.queue);
        self.take(next);
        self.vim.queue = queue;
    }

    fn command_key(&mut self, key: Key) -> Done {
        if matches!(key, Key::Escape | Key::Ctrl('[' | 'c')) {
            let is_visual = matches!(self.me.mode, Mode::Visual(_));
            if !self.me.pending.is_empty() {
                self.me.pending.clear();
            } else if is_visual {
                self.leave_visual();
            } else if !self.go_back_to_typing() {
                // With nothing to leave, it is for the program around the editor.
                self.out.is_taken = false;
            }
            return Ok(());
        }
        self.me.pending.push(key);
        self.read_pending(None)
    }

    fn read_pending(&mut self, typed: Option<&str>) -> Done {
        let is_visual = matches!(self.me.mode, Mode::Visual(_));
        let is_recording = self.vim.recording.is_some();
        match parse(&self.me.pending, typed, is_visual, is_recording) {
            Parsed::More => Ok(()),
            Parsed::Unknown => {
                let is_ours = matches!(self.me.pending[..], [Key::Char(_), ..]);
                self.out.is_taken = is_ours || self.me.pending.len() > 1;
                beep()
            }
            Parsed::Prompt(sign) => {
                let keys = std::mem::take(&mut self.me.pending);
                let mut text = String::new();
                if sign == ':' {
                    text = match (is_visual, count_of(&keys)) {
                        (true, _) => "'<,'>".into(),
                        (_, Some(1)) => ".".into(),
                        (_, Some(count)) => format!(".,.+{}", count - 1),
                        _ => text,
                    };
                }
                self.me.prompt = Some(Prompt {
                    sign,
                    text,
                    keys,
                    past: 0,
                });
                Ok(())
            }
            Parsed::Command(command) => {
                self.me.pending.clear();
                self.execute(command)
            }
        }
    }

    fn prompt_key(&mut self, key: Key) -> Done {
        let Some(mut prompt) = self.me.prompt.take() else {
            return Ok(());
        };
        let past = &mut self.vim.history[usize::from(prompt.sign != ':')];
        match key {
            Key::Escape | Key::Ctrl('[' | 'c') => {
                if matches!(self.me.mode, Mode::Visual(_)) && prompt.sign == ':' {
                    self.leave_visual();
                }
                return Ok(());
            }
            Key::Enter | Key::Ctrl('m' | 'j') => {
                past.retain(|older| *older != prompt.text);
                past.push(prompt.text.clone());
                if prompt.sign == ':' {
                    return self.run_line(&prompt.text);
                }
                self.me.pending = prompt.keys;
                return self.read_pending(Some(&prompt.text));
            }
            Key::Backspace | Key::Ctrl('h') => {
                if prompt.text.pop().is_none() {
                    return Ok(());
                }
            }
            Key::Ctrl('u') => prompt.text.clear(),
            Key::Ctrl('w') => {
                let left = prompt.text.trim_end();
                let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
                let kind = left.chars().next_back().is_some_and(is_word);
                let left = left.trim_end_matches(|letter: char| {
                    is_word(letter) == kind && !letter.is_whitespace()
                });
                prompt.text.truncate(left.len());
            }
            Key::Up | Key::Down | Key::Ctrl('p' | 'n') => {
                let is_older = matches!(key, Key::Up | Key::Ctrl('p'));
                prompt.past = match is_older {
                    true => (prompt.past + 1).min(past.len()),
                    false => prompt.past.saturating_sub(1),
                };
                prompt.text = match prompt.past {
                    0 => String::new(),
                    ago => past[past.len() - ago].clone(),
                };
            }
            Key::Tab => prompt.text.push('\t'),
            Key::Char(letter) => prompt.text.push(letter),
            _ => {}
        }
        self.me.prompt = Some(prompt);
        Ok(())
    }

    pub fn execute(&mut self, command: Command) -> Done {
        self.keeps_want = false;
        let is_again = matches!(command.what, What::Act("." | "u" | "<C-r>", _))
            && !matches!(self.me.mode, Mode::Visual(_));
        let extent = self.extent();
        let remembers = is_change(&command) && !is_again && !self.is_repeat;
        let result = match &command.what {
            What::Move(motion) => self.move_by(motion, command.count),
            What::Operate(name, force, motion) => self.operate(name, *force, motion, &command),
            What::Lines(name) => self.operate_lines(name, &command),
            What::Selected(name) => self.operate_selected(name, &command),
            What::Act(name, letter) => match self.me.mode {
                Mode::Visual(shape) => self.act_selected(name, *letter, shape, &command),
                _ => self.act(name, *letter, &command),
            },
        };
        if result.is_ok() && remembers {
            self.vim.last_change = Some(Change {
                command,
                inserted: String::new(),
                extent,
            });
        }
        if !self.keeps_want {
            self.me.want = None;
        }
        self.settle();
        if self.me.mode == Mode::Normal {
            self.go_back_to_typing();
        }
        result
    }

    /// After `<C-o>` and one command.
    fn go_back_to_typing(&mut self) -> bool {
        let Some(mode) = self.me.once.take() else {
            return false;
        };
        let end = line_end(&self.text, self.me.cursor);
        let was_at_end = self
            .me
            .marks
            .remove(&'\0')
            .is_some_and(|at| line_end(&self.text, at.min(self.text.len())) == end);
        if was_at_end && after(&self.text, self.me.cursor) == end {
            self.me.cursor = end;
        }
        self.start_typing(1);
        self.me.mode = mode;
        true
    }

    /// `.`
    pub fn repeat(&mut self, count: Option<usize>) -> Done {
        let Some(change) = self.vim.last_change.clone() else {
            return beep();
        };
        let mut command = change.command.clone();
        if count.is_some() {
            command.count = count;
        }
        // `"1p` and then `.` puts back one deleted text after the other.
        if let Some(number @ '1'..='8') = command.register {
            command.register = Some((number as u8 + 1) as char);
        }
        if let Some(extent) = change.extent {
            self.select_again(extent);
        }
        self.is_repeat = true;
        let mut result = self.execute(command.clone());
        if result.is_ok() && matches!(self.me.mode, Mode::Insert | Mode::Replace) {
            result = self.type_text(&change.inserted);
            self.finish_typing();
        }
        self.is_repeat = false;
        if result.is_ok() {
            self.vim.last_change = Some(Change { command, ..change });
        }
        result
    }

    /// Replaces a part of the text, and moves everything that remembers a place in it.
    pub fn edit(&mut self, range: Range<usize>, with: &str) {
        if range.is_empty() && with.is_empty() {
            return;
        }
        self.text.replace_range(range.clone(), with);
        self.move_places(&range, with.len());
        let me = &mut *self.me;
        me.marks.insert('.', range.start);
        me.marks.insert('[', range.start);
        me.marks.insert(']', range.start + before(with, with.len()));
        self.out.edits.push(Edit {
            range,
            text: with.to_owned(),
        });
    }

    /// Keeps marks and other places at their text when a part before them changes.
    pub fn move_places(&mut self, range: &Range<usize>, new: usize) {
        self.me.move_places(range, new);
        for place in &mut self.marked {
            *place = match *place {
                Some(at) if at >= range.end => {
                    let at = at - range.len() + new;
                    // Without the line break before it, the line became part of another.
                    (at == 0 || self.text[..at].ends_with('\n')).then_some(at)
                }
                Some(at) if at >= range.start => None,
                other => other,
            };
        }
    }

    /// Remembers this place for `g;`.
    pub fn note_change(&mut self) {
        let row = row_of(&self.text, self.me.cursor);
        let text = &self.text;
        let changes = &mut self.me.changes;
        changes.retain(|at| *at <= text.len() && row_of(text, *at) != row);
        changes.push(self.me.cursor);
        self.me.change = self.me.changes.len();
    }

    pub fn ask(&mut self, ask: Ask) -> Done {
        self.out.ask = Some(ask);
        Ok(())
    }

    /// The column that `j` and `k` keep. A tab counts with its end, where the cursor is.
    pub fn wanted(&self) -> Want {
        self.me.want.unwrap_or_else(|| {
            let at = self.me.cursor;
            let is_end = line_end(&self.text, at) == at;
            let next = if is_end { at } else { after(&self.text, at) };
            let column = column(&self.text, next, self.look.tab);
            Want::Column(if is_end { column } else { column - 1 })
        })
    }

    /// The place in a row for the wanted column.
    pub fn at_wanted(&self, row: usize, want: Want) -> usize {
        let start = row_start(&self.text, row);
        let is_visual = matches!(self.me.mode, Mode::Visual(_));
        let at = match want {
            Want::End => line_end(&self.text, start),
            Want::Column(column) => {
                crate::text::at_column(&self.text, start, column, self.look.tab)
            }
        };
        if at == line_end(&self.text, start) && at > start && !is_visual {
            return before(&self.text, at);
        }
        at
    }

    fn extent(&self) -> Option<visual::Extent> {
        let Mode::Visual(shape) = self.me.mode else {
            return None;
        };
        Some(visual::Extent::of(self, shape))
    }
}

/// The count in keys that were typed before `:`.
fn count_of(keys: &[Key]) -> Option<usize> {
    let digits = keys.iter().filter_map(|key| match key {
        Key::Char(digit @ '0'..='9') => Some(*digit),
        _ => None,
    });
    digits
        .collect::<String>()
        .parse()
        .ok()
        .filter(|count| *count > 0)
}

/// The one part that differs between two texts.
pub fn difference(old: &str, new: &str) -> Option<Edit> {
    if old == new {
        return None;
    }
    let (one, two) = (old.as_bytes(), new.as_bytes());
    let mut start = one
        .iter()
        .zip(two)
        .take_while(|(one, two)| one == two)
        .count();
    while !old.is_char_boundary(start) {
        start -= 1;
    }
    let ends = one[start..].iter().rev().zip(two[start..].iter().rev());
    let mut end = ends.take_while(|(one, two)| one == two).count();
    while !old.is_char_boundary(old.len() - end) {
        end -= 1;
    }
    Some(Edit {
        range: start..old.len() - end,
        text: new[start..new.len() - end].to_owned(),
    })
}

impl Local {
    fn move_places(&mut self, range: &Range<usize>, new: usize) {
        for at in self.places() {
            if *at >= range.end && *at > range.start {
                *at = *at - range.len() + new;
            } else if *at > range.start {
                *at = range.start;
            }
        }
        // What is typed at its start belongs to it.
        if let Some(insertion) = &mut self.insertion
            && range.start < insertion.start
        {
            insertion.start = match insertion.start >= range.end {
                true => insertion.start - range.len() + new,
                false => range.start,
            };
        }
    }

    /// Undo and other programs change the text without a word, so a place can be
    /// outside it or inside a letter.
    fn settle_places(&mut self, text: &str) {
        for at in self.places() {
            *at = text.floor_char_boundary(*at);
        }
        if let Some(insertion) = &mut self.insertion {
            insertion.start = text.floor_char_boundary(insertion.start);
        }
    }

    fn places(&mut self) -> impl Iterator<Item = &mut usize> {
        let visual = self.last_visual.iter_mut();
        let visual = visual.flat_map(|(_, anchor, cursor, _)| [anchor, cursor]);
        let marks = self.marks.values_mut();
        marks
            .chain(&mut self.jumps)
            .chain(&mut self.changes)
            .chain(visual)
    }

    /// The text changed outside of Vim, such as with Undo. Marks stay at their text.
    /// What people type in Insert mode is found without this.
    pub fn follow(&mut self, old: &str, new: &str) {
        if self.insertion.is_some() {
            return;
        }
        if let Some(edit) = difference(old, new) {
            self.move_places(&edit.range, edit.text.len());
        }
    }
}
