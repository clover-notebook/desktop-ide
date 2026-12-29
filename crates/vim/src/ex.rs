//! The command line after `:`.

use std::ops::Range;

use clover_words::{plural, t};
use regex::Regex;

use crate::operator::Span;
use crate::search::{find, replacement};
use crate::session::{Done, Session, Stop, beep, complain};
use crate::text::{first_letter, last_row, line_end, line_start, row_of, row_start};
use crate::{Ask, Edit, Key, Mode, Pattern, Shape, key};

/// Signs of a word that mean something in a pattern get a backslash.
pub fn quote(word: &str) -> String {
    let mut out = String::new();
    for letter in word.chars() {
        if r"\/.*[]^$~".contains(letter) {
            out.push('\\');
        }
        out.push(letter);
    }
    out
}

#[derive(Clone)]
pub struct Substitution {
    pattern: String,
    with: String,
    flags: String,
}

/// A replacement that asks about each place.
pub struct Confirm {
    pattern: Regex,
    with: String,
    is_all: bool,
    /// The place in question.
    place: Range<usize>,
    /// How much text lies behind the last line in question.
    behind: usize,
    count: usize,
}

impl Confirm {
    pub fn place(&self) -> Range<usize> {
        self.place.clone()
    }

    pub fn question(&self) -> String {
        let with = &self.with;
        t!(
            "Replace with \"{with}\"? y: yes, n: no, a: all, l: only this one, q: stop",
            with
        )
    }
}

/// Every command with the shortest form that Vim takes.
const NAMES: &[(&str, usize)] = &[
    ("write", 1),
    ("wall", 2),
    ("wq", 2),
    ("wqall", 3),
    ("xit", 1),
    ("xall", 2),
    ("update", 2),
    ("quit", 1),
    ("qall", 2),
    ("close", 3),
    ("edit", 1),
    ("find", 3),
    ("bnext", 2),
    ("bprevious", 2),
    ("bNext", 2),
    ("bdelete", 2),
    ("tabnext", 4),
    ("tabprevious", 4),
    ("tabclose", 4),
    ("tabedit", 4),
    ("tabnew", 6),
    ("vsplit", 2),
    ("split", 2),
    ("substitute", 1),
    ("delete", 1),
    ("yank", 1),
    ("put", 2),
    ("move", 1),
    ("copy", 2),
    ("t", 1),
    ("join", 1),
    ("nohlsearch", 3),
    ("undo", 1),
    ("redo", 3),
    ("sort", 3),
    ("global", 1),
    ("vglobal", 1),
    ("normal", 4),
    ("set", 2),
    ("mark", 2),
    ("k", 1),
];

/// Rows from 0. The one before the first is where `:0put` puts something.
type Rows = Option<(isize, isize)>;

impl Session<'_> {
    pub fn run_line(&mut self, line: &str) -> Done {
        if matches!(self.me.mode, Mode::Visual(_)) {
            self.leave_visual();
        }
        let line = line.trim_start_matches([' ', '\t', ':']);
        if line.is_empty() {
            return Ok(());
        }
        let row = row_of(&self.text, self.me.cursor);
        let (rows, rest) = self.read_rows(line, row)?;
        self.run_command(rows, rest.trim_start())
    }

    fn run_command(&mut self, rows: Rows, line: &str) -> Done {
        let here = row_of(&self.text, self.me.cursor);
        let is_above = rows.is_some_and(|(_, last)| last < 0);
        let rows = rows.map(|(first, last)| (first.max(0) as usize, last.max(0) as usize));
        let (first, last) = rows.unwrap_or((here, here));
        if line.is_empty() {
            // Only a number goes to that line.
            self.note_jump();
            self.me.cursor = self.first_letter_of_row(last);
            return Ok(());
        }
        let letters = line.find(|letter: char| !letter.is_ascii_alphabetic());
        let (word, rest) = line.split_at(letters.unwrap_or(line.len()));
        let is_forced = rest.starts_with('!');
        let name = command_name(word);
        // `:s` and `:g` also take their patterns without a space.
        let more = rest.strip_prefix('!').unwrap_or(rest).trim();
        match name {
            "" => self.run_sign(line, first, last),
            "write" if !more.is_empty() => complain(t("Use Save as to write to another file")),
            "write" | "update" => self.ask(Ask::Save),
            "wall" => self.ask(Ask::SaveAll),
            "wq" | "xit" => self.ask(Ask::SaveAndClose),
            "wqall" | "xall" => self.ask(Ask::SaveAndCloseAll),
            "quit" | "close" | "bdelete" | "tabclose" => self.ask(Ask::Close { is_forced }),
            "qall" => self.ask(Ask::CloseAll { is_forced }),
            "edit" | "find" | "tabedit" | "tabnew" if more.is_empty() => {
                complain(t("Write the name of a file after it"))
            }
            "edit" | "find" | "tabedit" | "tabnew" => self.ask(Ask::Open(more.to_owned())),
            "bnext" | "tabnext" => self.ask(Ask::NextTab),
            "bprevious" | "bNext" | "tabprevious" => self.ask(Ask::PreviousTab),
            "vsplit" => self.ask(Ask::SplitRight),
            "split" => self.ask(Ask::SplitDown),
            "nohlsearch" => {
                if let Some(pattern) = &mut self.vim.pattern {
                    pattern.is_shown = false;
                }
                self.ask(Ask::ClearHighlight)
            }
            "undo" => self.ask(Ask::Undo(1)),
            "redo" => self.ask(Ask::Redo(1)),
            "substitute" => self.substitute(first, last, rest),
            "delete" | "yank" => {
                let (register, count) = read_register(more);
                let (first, last) = match count {
                    Some(count) => (last, last + count - 1),
                    None => (first, last),
                };
                let last = last.min(last_row(&self.text));
                let range = self.rows(first, last);
                let span = Span {
                    range,
                    shape: Shape::Line,
                    is_far: false,
                    rest: None,
                };
                if name == "yank" {
                    self.keep(&span, register, false);
                    return Ok(());
                }
                self.cut(&span, register);
                self.note_change();
                Ok(())
            }
            "put" => {
                let (register, _) = read_register(more);
                let Some(mut found) = self.register(register) else {
                    return complain(t("Nothing is in this register"));
                };
                if found.shape != Shape::Line {
                    found.shape = Shape::Line;
                    found.text.push('\n');
                }
                self.me.cursor = row_start(&self.text, last);
                let rows = found.text.matches('\n').count();
                self.put_register(&found, 1, is_forced || is_above, false);
                let first = row_of(&self.text, self.me.cursor);
                self.me.cursor = self.first_letter_of_row(first + rows - 1);
                self.note_change();
                Ok(())
            }
            "move" | "copy" | "t" => {
                let to = self.read_target(more)?;
                self.move_rows(first, last, to, name != "move")
            }
            "join" => {
                let count = if rows.is_some() { last - first + 1 } else { 2 };
                self.join(first, count, !is_forced)?;
                self.me.cursor = self.first_letter_of_row(first);
                Ok(())
            }
            "sort" => {
                let (first, last) = rows.unwrap_or((0, last_row(&self.text)));
                if first == last {
                    return Ok(());
                }
                self.sort(first, last, more, is_forced)
            }
            "global" | "vglobal" => {
                let rows = rows.unwrap_or((0, last_row(&self.text)));
                let keeps_others = is_forced || name == "vglobal";
                self.global(rows, rest.strip_prefix('!').unwrap_or(rest), keeps_others)
            }
            "normal" => {
                let keys = key::read(rest.strip_prefix('!').unwrap_or(rest).trim_start());
                for row in first..=last.min(last_row(&self.text)) {
                    if rows.is_some() {
                        self.me.cursor = row_start(&self.text, row);
                    }
                    self.play(keys.clone());
                }
                Ok(())
            }
            "mark" | "k" => {
                let Some(letter) = more.chars().next() else {
                    return beep();
                };
                self.me.marks.insert(letter, row_start(&self.text, last));
                Ok(())
            }
            "set" => self.set(more),
            _ => complain(t!("This command isn't known: {word}", word)),
        }
    }

    /// Commands without letters: `>`, `<`, `=`, `&` and `!`.
    fn run_sign(&mut self, line: &str, first: usize, last: usize) -> Done {
        let range = self.rows(first, last);
        let count = line
            .chars()
            .take_while(|sign| line.starts_with(*sign))
            .count() as isize;
        match line.chars().next() {
            Some(sign @ ('>' | '<')) => {
                self.shift(&range, if sign == '>' { count } else { -count });
                self.me.cursor = self.first_letter_of_row(last);
                self.note_change();
                Ok(())
            }
            Some('=') => {
                self.out.message = Some(t!("Line {line}", line = last + 1));
                Ok(())
            }
            Some('&') => self.substitute(first, last, line[1..].trim_start_matches('&')),
            Some('!') => complain(t("Use the terminal to run other programs")),
            _ => complain(t!("This command isn't known: {line}", line)),
        }
    }

    /// The lines before a command, such as `%`, `.,+3` or `'<,'>`.
    fn read_rows<'l>(&mut self, line: &'l str, here: usize) -> Result<(Rows, &'l str), Stop> {
        let last = last_row(&self.text);
        if let Some(rest) = line.strip_prefix('%') {
            return Ok((Some((0, last as isize)), rest));
        }
        let mut found: Vec<isize> = Vec::new();
        let mut rest = line;
        let mut here = here;
        loop {
            let (row, after) = self.read_row(rest, here)?;
            let had_row = row.is_some();
            let next = after.trim_start();
            if let Some(row) = row {
                found.push(row);
            }
            if let Some(more) = next.strip_prefix([',', ';']) {
                if !had_row {
                    found.push(here as isize);
                }
                if next.starts_with(';') {
                    here = row.map_or(here, |row| row.max(0) as usize);
                    // Only for a pattern after it.
                    self.me.cursor = row_start(&self.text, here);
                }
                rest = more.trim_start();
                let has_more = self.read_row(rest, here)?.0.is_some();
                if !has_more {
                    found.push(here as isize);
                    break;
                }
                continue;
            }
            rest = after;
            break;
        }
        let rows = match found[..] {
            [] => None,
            [one] => Some((one, one)),
            [.., first, second] => Some((first.min(second), first.max(second))),
        };
        if rows.is_some_and(|(start, _)| start < -1) {
            return complain(t("There is no line before the first"));
        }
        let last = last as isize;
        if rows.is_some_and(|(_, end)| end > last) {
            // Beyond the end, `:99` still goes to the last line.
            if rest.trim().is_empty() {
                return Ok((Some((last, last)), rest));
            }
            return complain(t("There are fewer lines than that"));
        }
        Ok((rows, rest))
    }

    fn read_row<'l>(
        &mut self,
        line: &'l str,
        here: usize,
    ) -> Result<(Option<isize>, &'l str), Stop> {
        let line = line.trim_start();
        let last = last_row(&self.text);
        let digits = line
            .find(|letter: char| !letter.is_ascii_digit())
            .unwrap_or(line.len());
        let (mut row, mut rest) = match line.chars().next() {
            Some('0'..='9') => {
                let number: usize = line[..digits].parse().unwrap_or(usize::MAX / 4);
                (Some(number as isize - 1), &line[digits..])
            }
            Some('.') => (Some(here as isize), &line[1..]),
            Some('$') => (Some(last as isize), &line[1..]),
            Some('\'') => {
                let Some(letter) = line[1..].chars().next() else {
                    return beep();
                };
                let Some(at) = self.mark(letter) else {
                    return complain(t!("There is no mark {letter}", letter));
                };
                (
                    Some(row_of(&self.text, at) as isize),
                    &line[1 + letter.len_utf8()..],
                )
            }
            Some(sign @ ('/' | '?')) => {
                let (pattern, rest) = cut_at(&line[1..], sign);
                let pattern = self.pattern_or_last(&pattern)?;
                let compiled = self.vim.compile(&pattern).or_else(complain)?;
                let start = row_start(&self.text, here);
                let from = if sign == '/' {
                    line_end(&self.text, start)
                } else {
                    start
                };
                let Some(found) = find(&self.text, from, &compiled, sign == '?') else {
                    return complain(t!("Not found: {pattern}", pattern));
                };
                (Some(row_of(&self.text, found.start) as isize), rest)
            }
            _ => (None, line),
        };
        while let Some(sign @ ('+' | '-')) = rest.chars().next() {
            let after = &rest[1..];
            let digits = after
                .find(|letter: char| !letter.is_ascii_digit())
                .unwrap_or(after.len());
            let by = after[..digits].parse().unwrap_or(1);
            let by: isize = if sign == '+' { by } else { -by };
            row = Some(row.unwrap_or(here as isize) + by);
            rest = &after[digits..];
        }
        Ok((row, rest))
    }

    /// Where `:m` and `:t` put the lines: how many lines are before them.
    fn read_target(&mut self, text: &str) -> Result<usize, Stop> {
        let here = row_of(&self.text, self.me.cursor);
        match self.read_row(text, here)? {
            (Some(row), _) if (-1..=last_row(&self.text) as isize).contains(&row) => {
                Ok((row + 1) as usize)
            }
            _ => complain(t("Write a line after it, such as 0 or $")),
        }
    }

    fn move_rows(&mut self, first: usize, last: usize, to: usize, keeps: bool) -> Done {
        let count = last - first + 1;
        if !keeps && to > first && to <= last {
            return complain(t("Lines can't move into themselves"));
        }
        let mut lines = self.text[self.rows(first, last)].to_owned();
        if !lines.ends_with('\n') {
            lines.push('\n');
        }
        let insert = |session: &mut Self, before: usize| {
            let rows = last_row(&session.text) + 1;
            if before < rows {
                let at = row_start(&session.text, before);
                session.edit(at..at, &lines);
            } else if session.text.ends_with('\n') {
                let at = session.text.len();
                session.edit(at..at, &lines);
            } else {
                let at = session.text.len();
                session.edit(at..at, &format!("\n{}", &lines[..lines.len() - 1]));
            }
        };
        let row = if keeps {
            insert(self, to);
            to + count - 1
        } else if to > last {
            insert(self, to);
            let range = self.rows(first, last);
            self.edit(range, "");
            to - 1
        } else {
            insert(self, to);
            let range = self.rows(first + count, last + count);
            let start = match self.text[range.clone()].ends_with('\n') {
                true => range.start,
                false => range.start - 1,
            };
            self.edit(start..range.end, "");
            to + count - 1
        };
        self.me.cursor = self.first_letter_of_row(row);
        self.note_change();
        Ok(())
    }

    fn sort(&mut self, first: usize, last: usize, options: &str, is_back: bool) -> Done {
        let range = self.rows(first, last);
        let old = self.text[range.clone()].to_owned();
        let mut lines: Vec<&str> = old.lines().collect();
        let has = |option| options.contains(option);
        let number = |line: &str| {
            let start = line.find(|letter: char| letter.is_ascii_digit())?;
            let end = line[start..].find(|letter: char| !letter.is_ascii_digit());
            let digits = &line[start..end.map_or(line.len(), |end| start + end)];
            let value: i128 = digits.parse().ok()?;
            Some(if line[..start].ends_with('-') {
                -value
            } else {
                value
            })
        };
        if has('n') {
            lines.sort_by_key(|line| number(line));
        } else if has('i') {
            lines.sort_by_key(|line| line.to_lowercase());
        } else {
            lines.sort_unstable();
        }
        if is_back {
            lines.reverse();
        }
        if has('u') {
            lines.dedup();
        }
        let mut new = lines.join("\n");
        if old.ends_with('\n') {
            new.push('\n');
        }
        self.edit(range, &new);
        self.me.cursor = self.first_letter_of_row(first);
        self.note_change();
        Ok(())
    }

    fn global(&mut self, rows: (usize, usize), rest: &str, keeps_others: bool) -> Done {
        let Some(sign) = rest.chars().next().filter(|sign| !sign.is_alphanumeric()) else {
            return complain(t("Write a pattern after it, such as :g/word/d"));
        };
        let (pattern, command) = cut_at(&rest[sign.len_utf8()..], sign);
        let pattern = self.pattern_or_last(&pattern)?;
        let compiled = self.vim.compile(&pattern).or_else(complain)?;
        self.vim.pattern = Some(Pattern {
            text: pattern.clone(),
            is_back: false,
            is_shown: true,
        });
        let command = if command.is_empty() { "p" } else { command };
        let fits = |row: &usize| compiled.is_match(self.line_of(*row)) != keeps_others;
        let places = (rows.0..=rows.1)
            .filter(fits)
            .map(|row| Some(row_start(&self.text, row)));
        self.marked = places.collect();
        if self.marked.is_empty() {
            return complain(t!("Not found: {pattern}", pattern));
        }
        self.note_jump();
        let count = self.marked.len();
        for index in 0..count {
            let Some(at) = self.marked[index].take() else {
                continue;
            };
            self.me.cursor = at.min(self.end());
            if command == "p" || command == "print" {
                continue;
            }
            let row = row_of(&self.text, self.me.cursor);
            let (rows, rest) = self.read_rows(command, row)?;
            let rest = rest.trim_start().to_owned();
            // A line where it doesn't work, as with `:g/a/s/b/c/`, is no reason to stop.
            let _ = self.run_command(rows, &rest);
            self.settle();
        }
        self.marked.clear();
        Ok(())
    }

    fn pattern_or_last(&self, pattern: &str) -> Result<String, Stop> {
        match (pattern, &self.vim.pattern) {
            ("", Some(last)) => Ok(last.text.clone()),
            ("", None) => complain(t("There is no last search")),
            _ => Ok(pattern.to_owned()),
        }
    }

    fn substitute(&mut self, first: usize, last: usize, rest: &str) -> Done {
        let sign = rest.chars().next().filter(|sign| {
            !sign.is_alphanumeric() && !sign.is_whitespace() && !matches!(sign, '"' | '|' | '&')
        });
        let (what, flags) = if let Some(sign) = sign {
            let (pattern, after) = cut_at(&rest[sign.len_utf8()..], sign);
            let (with, flags) = cut_at(after, sign);
            let pattern = self.pattern_or_last(&pattern)?;
            // `~` stands for the last replacement.
            let last = self
                .vim
                .last_substitution
                .as_ref()
                .map(|it| it.with.clone());
            let with = match with.as_str() {
                "~" => last.unwrap_or_default(),
                _ => with,
            };
            (
                Substitution {
                    pattern,
                    with,
                    flags: String::new(),
                },
                flags,
            )
        } else {
            let Some(last) = self.vim.last_substitution.clone() else {
                return complain(t("Nothing was replaced before"));
            };
            let keeps = rest.starts_with('&');
            let flags = if keeps {
                last.flags.clone()
            } else {
                String::new()
            };
            (Substitution { flags, ..last }, rest)
        };
        let letters: String = flags
            .chars()
            .filter(|it| it.is_ascii_alphabetic())
            .collect();
        let count: String = flags.chars().filter(|it| it.is_ascii_digit()).collect();
        if let Some(unknown) = letters.chars().find(|flag| !"giIcne".contains(*flag)) {
            return complain(t!("This flag isn't known: {unknown}", unknown));
        }
        let what = Substitution {
            flags: format!("{}{letters}", what.flags),
            ..what
        };
        self.vim.last_substitution = Some(what.clone());
        self.vim.pattern = Some(Pattern {
            text: what.pattern.clone(),
            is_back: false,
            is_shown: true,
        });
        let (first, last) = match count.parse::<usize>() {
            Ok(count) if count > 0 => (last, (last + count - 1).min(last_row(&self.text))),
            _ => (first, last),
        };
        self.replace_all(&what, first, last)
    }

    fn replace_all(&mut self, what: &Substitution, first: usize, last: usize) -> Done {
        let has = |flag| what.flags.contains(flag);
        let pattern = match () {
            () if has('I') => crate::search::compile(&what.pattern),
            () if has('i') => crate::search::compile(&format!(r"\c{}", what.pattern)),
            () => self.vim.compile(&what.pattern),
        };
        let pattern = pattern.or_else(complain)?;
        let start = row_start(&self.text, first);
        let end = line_end(&self.text, row_start(&self.text, last));
        let places = places(&self.text, &pattern, start, end, has('g'));
        if places.is_empty() {
            if has('e') {
                return Ok(());
            }
            return complain(t!("Not found: {words}", words = what.pattern));
        }
        if has('n') {
            self.out.message = Some(t!("Found {places}", places = times(places.len())));
            return Ok(());
        }
        if has('c') {
            let place = places[0].clone();
            self.me.cursor = place.start;
            self.me.confirm = Some(Confirm {
                pattern,
                with: what.with.clone(),
                is_all: has('g'),
                place,
                behind: self.text.len() - end,
                count: 0,
            });
            return Ok(());
        }
        let count = places.len();
        let mut edits = Vec::new();
        for place in &places {
            let Some(found) = pattern.captures_at(&self.text, place.start) else {
                continue;
            };
            edits.push(Edit {
                range: place.clone(),
                text: replacement(&what.with, &found),
            });
        }
        // The cursor goes to the last line that changed.
        let mut last = edits.last().map_or(start, |edit| edit.range.start);
        let shift: isize = edits
            .iter()
            .rev()
            .skip(1)
            .map(|edit| edit.text.len() as isize - edit.range.len() as isize)
            .sum();
        last = last.saturating_add_signed(shift);
        last += edits
            .last()
            .map_or(0, |edit| edit.text.rfind('\n').map_or(0, |at| at + 1));
        self.edit_all(edits);
        let at = last.min(self.end());
        self.me.cursor = first_letter(&self.text, at);
        if count > 2 {
            self.out.message = Some(t!("Replaced {places}", places = times(count)));
        }
        self.note_change();
        Ok(())
    }

    /// Many edits from one text, in order. Large numbers become a single one.
    fn edit_all(&mut self, edits: Vec<Edit>) {
        let (Some(first), Some(last)) = (edits.first(), edits.last()) else {
            return;
        };
        if edits.len() < 100 {
            for edit in edits.iter().rev() {
                self.edit(edit.range.clone(), &edit.text);
            }
            return;
        }
        let whole = first.range.start..last.range.end;
        let mut new = String::new();
        let mut at = whole.start;
        for edit in &edits {
            new.push_str(&self.text[at..edit.range.start]);
            new.push_str(&edit.text);
            at = edit.range.end;
        }
        self.edit(whole, &new);
    }

    /// The answer to one place of `:s` with `c`.
    pub fn confirm_key(&mut self, key: Key) -> Done {
        let Some(mut confirm) = self.me.confirm.take() else {
            return Ok(());
        };
        let (replaces, goes_on, is_rest) = match key {
            Key::Char('y') => (true, true, false),
            Key::Char('n') => (false, true, false),
            Key::Char('l') => (true, false, false),
            Key::Char('a') => (true, true, true),
            Key::Char('q') | Key::Escape | Key::Ctrl('c' | '[') => (false, false, false),
            _ => {
                self.me.confirm = Some(confirm);
                return Ok(());
            }
        };
        let mut from = confirm.place.end;
        loop {
            let place = confirm.place.clone();
            let line = line_end(&self.text, place.start);
            let mut next_line = line + 1;
            if replaces && let Some(found) = confirm.pattern.captures_at(&self.text, place.start) {
                let new = replacement(&confirm.with, &found);
                from = place.start + new.len();
                next_line = next_line - place.len() + new.len();
                self.edit(place.clone(), &new);
                confirm.count += 1;
                self.me.cursor = line_start(&self.text, place.start);
            }
            if place.is_empty() {
                from += 1;
            }
            let from = if confirm.is_all { from } else { next_line };
            let end = self.text.len() - confirm.behind;
            if !goes_on || from > end {
                break;
            }
            let next = places(&self.text, &confirm.pattern, from, end, true)
                .into_iter()
                .next();
            let Some(next) = next else { break };
            self.me.cursor = next.start;
            confirm.place = next;
            if !is_rest {
                self.me.confirm = Some(confirm);
                return Ok(());
            }
        }
        self.out.message = Some(t!("Replaced {places}", places = times(confirm.count)));
        self.note_change();
        Ok(())
    }

    /// `&` repeats the last replacement in this line, `g&` in all.
    pub fn repeat_substitution(&mut self, is_everywhere: bool) -> Done {
        let Some(mut what) = self.vim.last_substitution.clone() else {
            return beep();
        };
        let row = row_of(&self.text, self.me.cursor);
        if is_everywhere {
            return self.replace_all(&what, 0, last_row(&self.text));
        }
        what.flags.clear();
        self.replace_all(&what, row, row)
    }

    fn set(&mut self, options: &str) -> Done {
        for option in options.split_whitespace() {
            match option {
                "ignorecase" | "ic" => self.vim.ignores_case = true,
                "noignorecase" | "noic" => self.vim.ignores_case = false,
                "smartcase" | "scs" => self.vim.is_smart = true,
                "nosmartcase" | "noscs" => self.vim.is_smart = false,
                "hlsearch" | "hls" | "nohlsearch" | "nohls" => {
                    let is_shown = !option.starts_with("no");
                    if let Some(pattern) = &mut self.vim.pattern {
                        pattern.is_shown = is_shown;
                    }
                }
                _ => return self.ask(Ask::Set(option.to_owned())),
            }
        }
        Ok(())
    }
}

fn times(count: usize) -> String {
    plural(count, "{count} place", "{count} places", &[])
}

fn command_name(word: &str) -> &'static str {
    if word.is_empty() {
        return "";
    }
    let found = NAMES
        .iter()
        .find(|(name, least)| word.len() >= *least && name.starts_with(word));
    found.map_or("?", |(name, _)| name)
}

/// A register and a count after `:d`, both optional.
fn read_register(text: &str) -> (Option<char>, Option<usize>) {
    let first = text
        .chars()
        .next()
        .filter(|letter| !letter.is_ascii_digit());
    let rest = first.map_or(text, |letter| &text[letter.len_utf8()..]);
    (first, rest.trim().parse().ok().filter(|count| *count > 0))
}

/// Everything up to a sign, where a backslash before the sign only protects it.
fn cut_at(text: &str, sign: char) -> (String, &str) {
    let mut out = String::new();
    let mut letters = text.char_indices();
    while let Some((at, letter)) = letters.next() {
        if letter == sign {
            return (out, &text[at + sign.len_utf8()..]);
        }
        if letter == '\\' {
            match letters.next() {
                Some((_, next)) if next == sign => out.push(next),
                Some((_, next)) => {
                    out.push('\\');
                    out.push(next);
                }
                None => out.push('\\'),
            }
            continue;
        }
        out.push(letter);
    }
    (out, "")
}

/// Where a pattern fits in some lines: everywhere, or only once in each.
fn places(
    text: &str,
    pattern: &Regex,
    start: usize,
    end: usize,
    is_all: bool,
) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = start;
    while at <= end {
        let Some(next) = pattern.find_at(text, at) else {
            break;
        };
        if next.start() > end {
            break;
        }
        // After other places in a line, its end isn't one more.
        let line = crate::text::line_start(text, next.start());
        let is_more = found
            .last()
            .is_some_and(|last: &Range<usize>| last.start >= line);
        let is_end = next.is_empty() && line_end(text, next.start()) == next.start();
        // Nor is nothing at all right behind the last one.
        let is_behind = next.is_empty()
            && found
                .last()
                .is_some_and(|last| !last.is_empty() && last.end == next.start());
        if !(is_more && is_end || is_behind) {
            found.push(next.range());
        }
        at = match () {
            () if !is_all => line_end(text, next.start()) + 1,
            () if next.is_empty() => {
                let next = crate::text::after(text, next.end());
                if next == at { next + 1 } else { next }
            }
            () => next.end(),
        };
        if at > text.len() {
            break;
        }
    }
    found
}
