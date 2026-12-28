//! Moving by words. These follow Vim step by step, because people have its exact
//! behavior in their fingers, also at the ends of lines.

use crate::text::{Class, after, before, class, is_empty_line, last_row, line_start, row_of};

/// Where a step led to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Inside,
    /// To the end of the line, or over it.
    Border,
    /// It is the end of the file.
    None,
}

pub struct Walker<'a> {
    pub text: &'a str,
    pub at: usize,
    pub big: bool,
}

/// There was no word to go to. The walker went as far as it could.
#[derive(Debug, PartialEq, Eq)]
pub struct NoWord;

impl Walker<'_> {
    fn class(&self) -> Class {
        class(self.text, self.at, self.big)
    }

    fn end(&self) -> usize {
        self.text.len() - usize::from(self.text.ends_with('\n'))
    }

    fn forward(&mut self) -> Step {
        if self.at >= self.end() {
            return Step::None;
        }
        let was_end = self.text.as_bytes()[self.at] == b'\n';
        self.at = after(self.text, self.at);
        let is_end = self.at >= self.end() || self.text.as_bytes()[self.at] == b'\n';
        if was_end || is_end {
            Step::Border
        } else {
            Step::Inside
        }
    }

    fn back(&mut self) -> Step {
        if self.at == 0 {
            return Step::None;
        }
        self.at = before(self.text, self.at);
        match self.text.as_bytes()[self.at] {
            b'\n' => Step::Border,
            _ => Step::Inside,
        }
    }

    /// Goes on while the kind of the letters stays the same. Says whether the text
    /// ended before that.
    fn skip(&mut self, kind: Class, step: impl Fn(&mut Self) -> Step) -> bool {
        while self.class() == kind {
            if step(self) == Step::None {
                return true;
            }
        }
        false
    }

    /// `w`. With `stops`, as for an operator, the last word ends with its line.
    pub fn next_start(&mut self, count: usize, stops: bool) -> Result<(), NoWord> {
        for left in (0..count).rev() {
            let kind = self.class();
            let is_last_line = row_of(self.text, self.at) == last_row(self.text);
            let stops = stops && left == 0;
            match self.forward() {
                Step::None => return Err(NoWord),
                Step::Border if is_last_line => return Err(NoWord),
                Step::Border if stops => return Ok(()),
                _ => {}
            }
            if kind != Class::Blank {
                while self.class() == kind {
                    match self.forward() {
                        Step::None => return Ok(()),
                        Step::Border if stops => return Ok(()),
                        _ => {}
                    }
                }
            }
            while self.class() == Class::Blank && !is_empty_line(self.text, self.at) {
                match self.forward() {
                    Step::None => return Ok(()),
                    Step::Border if is_last_line => return Ok(()),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// `b`
    pub fn previous_start(&mut self, count: usize) -> Result<(), NoWord> {
        for _ in 0..count {
            if self.back() == Step::None {
                return Err(NoWord);
            }
            let mut is_found = false;
            while self.class() == Class::Blank {
                if is_empty_line(self.text, self.at) {
                    is_found = true;
                    break;
                }
                if self.back() == Step::None {
                    return Ok(());
                }
            }
            if is_found {
                continue;
            }
            if self.skip(self.class(), Self::back) {
                return Ok(());
            }
            self.forward();
        }
        Ok(())
    }

    /// `e`. With `stays`, the end of a word that is only one letter long counts too.
    pub fn next_end(&mut self, count: usize, stays: bool, empty: bool) -> Result<(), NoWord> {
        for round in 0..count {
            let kind = self.class();
            let stays = stays && round == 0;
            if self.forward() == Step::None {
                return Err(NoWord);
            }
            if self.class() == kind && kind != Class::Blank {
                if self.skip(kind, Self::forward) {
                    return Err(NoWord);
                }
            } else if !stays || kind == Class::Blank {
                let mut is_found = false;
                while self.class() == Class::Blank {
                    if empty && is_empty_line(self.text, self.at) {
                        is_found = true;
                        break;
                    }
                    if self.forward() == Step::None {
                        return Err(NoWord);
                    }
                }
                if is_found {
                    continue;
                }
                if self.skip(self.class(), Self::forward) {
                    return Err(NoWord);
                }
            }
            self.back();
        }
        Ok(())
    }

    /// `ge`
    pub fn previous_end(&mut self, count: usize) -> Result<(), NoWord> {
        for _ in 0..count {
            let kind = self.class();
            if self.back() == Step::None {
                return Err(NoWord);
            }
            if kind != Class::Blank && self.skip(kind, Self::back) {
                return Ok(());
            }
            while self.class() == Class::Blank && !is_empty_line(self.text, self.at) {
                if self.back() == Step::None {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// To the start of the word or of the blanks here, without leaving the line.
    fn start_in_line(&mut self) {
        let kind = self.class();
        let start = line_start(self.text, self.at);
        while self.at > start {
            let previous = before(self.text, self.at);
            if class(self.text, previous, self.big) != kind {
                break;
            }
            self.at = previous;
        }
    }

    fn is_at_line_start(&self) -> bool {
        self.at == line_start(self.text, self.at)
    }

    /// Back from the start of the next word to the end of this one.
    fn step_back(&mut self) {
        if self.is_at_line_start() {
            self.back();
            if !self.is_at_line_start() && !is_empty_line(self.text, self.at) {
                self.back();
            }
        } else {
            self.at = before(self.text, self.at);
        }
    }

    /// `iw`, and with `around` also the blanks beside it. Gives both places, and
    /// whether the letter at the second one belongs to it.
    pub fn object(&mut self, count: usize, around: bool) -> Result<(usize, usize, bool), NoWord> {
        self.start_in_line();
        let mut start = self.at;
        let mut wants_blanks = false;
        let mut has_end = true;
        if (self.class() == Class::Blank) == around {
            self.next_end(1, true, true)?;
        } else {
            let _ = self.next_start(1, true);
            self.step_back_to(start);
            wants_blanks = around;
        }
        for left in (0..count - 1).rev() {
            let step = self.forward();
            if step == Step::None {
                return Err(NoWord);
            }
            let is_end = self.at >= self.end() || self.text.as_bytes()[self.at] == b'\n';
            if is_end && !self.is_at_line_start() && self.forward() == Step::None {
                return Err(NoWord);
            }
            has_end = true;
            if (self.class() == Class::Blank) == around {
                self.next_end(1, true, true)?;
            } else {
                if self.next_start(1, true).is_err() && left > 0 {
                    return Err(NoWord);
                }
                // At the start of a line there is nothing to go back to.
                has_end = !self.is_at_line_start();
                if has_end {
                    self.at = before(self.text, self.at);
                }
            }
        }
        // The last word of a line has no blanks after it, so those before it go.
        if wants_blanks && self.class() != Class::Blank {
            let end = self.at;
            let line = line_start(self.text, start);
            if start > line {
                self.at = before(self.text, start);
                self.start_in_line();
                if self.class() == Class::Blank && self.at > line {
                    start = self.at;
                }
            }
            self.at = end;
        }
        Ok((start, self.at, has_end))
    }

    fn step_back_to(&mut self, start: usize) {
        if self.at > start {
            self.step_back();
            self.at = self.at.max(start);
        }
    }
}
