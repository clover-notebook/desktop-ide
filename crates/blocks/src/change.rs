//! Changes of blocks as changes of the text. Every one is read again before it counts, so
//! a block can never change code around it without anyone noticing.

use clover_words::{msg, t};
use std::ops::Range;

use crate::{Control, Home, Kind, Part, Program, Role, Tool};

/// The new text, and where the block is that someone changed or added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub text: String,
    pub place: usize,
}

type Edit = (Range<usize>, String);
/// Words for the person, without a change.
type Answer = Result<Change, String>;

const NOT_CLEAR: &str = msg("This would change the code around it too. Write it as text instead.");
const NO_ROOM: &str = msg("This block can't be there.");

/// Puts the changes into the text. The place is in the edit with this number, so many
/// bytes after its start.
fn put(text: &str, edits: &[Edit], (chosen, into): (usize, usize)) -> Option<Change> {
    let mut order: Vec<usize> = (0..edits.len()).collect();
    order.sort_by_key(|&edit| (edits[edit].0.start, edits[edit].0.end));
    let mut new = String::with_capacity(text.len() + 64);
    let (mut done, mut place) = (0, 0);
    for edit in order {
        let (range, words) = &edits[edit];
        new += text.get(done..range.start)?;
        if edit == chosen {
            place = new.len() + into;
        }
        new += words;
        done = range.end;
    }
    new += text.get(done..)?;
    Some(Change { text: new, place })
}

/// Gives all lines after the first another start.
fn shift(text: &str, from: &str, to: &str) -> String {
    let mut lines = text.split('\n');
    let mut new = lines.next().unwrap_or_default().to_owned();
    for line in lines {
        new.push('\n');
        // Such lines and empty ones stay where they are.
        let is_fixed = line.starts_with('#') || line.trim().is_empty();
        match line.strip_prefix(from) {
            Some(rest) if !is_fixed => {
                new += to;
                new += rest;
            }
            _ => new += line,
        }
    }
    new
}

impl Program {
    fn again(&self, change: Change) -> Result<(Change, Self), String> {
        let role = self.lists[0].role;
        let new = Self::read(&change.text, self.is_cpp, role)
            .map_err(|_| t("The code would be too long for blocks.").to_owned())?;
        Ok((change, new))
    }

    fn lines_with_blocks(&self) -> usize {
        let lines = self.lists.iter().filter(|list| list.role.has_lines());
        lines.map(|list| list.items.len()).sum()
    }

    /// The spaces before a line, if only spaces are before this place.
    fn indent_at(&self, place: usize) -> Option<&str> {
        let before = &self.text[self.line_start(place)..place];
        before.trim().is_empty().then_some(before)
    }

    /// The spaces at the start of the line that has this place.
    fn indent_of(&self, place: usize) -> &str {
        let line = &self.text[self.line_start(place)..];
        &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
    }

    fn line_start(&self, place: usize) -> usize {
        self.text[..place].rfind('\n').map_or(0, |end| end + 1)
    }

    fn line_end(&self, place: usize) -> usize {
        let rest = self.text[place..].find('\n');
        rest.map_or(self.text.len(), |end| place + end)
    }

    /// Changes what a field says. Names of declarations are renamed elsewhere, because
    /// other files can use them.
    /// Whether a name of a function's inside stands only where it is made. Such a name
    /// can change without looking for its uses.
    pub fn is_unused(&self, block: usize) -> bool {
        let mut outer = self.owner(block);
        while let Some(at) = outer.filter(|&at| self.blocks[at].kind != Kind::Function) {
            outer = self.owner(at);
        }
        let Some(name) = self.name(block).filter(|_| outer.is_some()) else {
            return false;
        };
        let is_letter = |it: char| it.is_alphanumeric() || it == '_';
        let words = self.text.split(|it| !is_letter(it));
        words.filter(|word| *word == name).count() == 1
    }

    pub fn set_field(&self, block: usize, part: usize, words: &str) -> Answer {
        let Some(Part::Field(field)) = self.blocks[block].parts.get(part) else {
            return Err(t(NOT_CLEAR).to_owned());
        };
        if field.control == Control::Value {
            return self.set_value(block, words);
        }
        let mut words = words.to_owned();
        let kind = self.blocks[block].kind;
        match field.control {
            Control::Text => words = quoted(&words),
            Control::Code if words.trim().is_empty() => return self.remove(block),
            Control::Code => {}
            _ => {
                words = words.trim().to_owned();
                let can_be_empty = matches!(field.label, "Size" | "Also" | "Loop");
                if words.is_empty() && !can_be_empty {
                    return Err(t!("“{label}” can't be empty.", label = t(field.label)));
                }
                if words.contains('\n') {
                    return Err(t("This has room for one line only.").to_owned());
                }
            }
        }
        if kind == Kind::Include && !words.starts_with(['<', '"']) {
            words = format!("<{words}>");
        }
        let place = self.blocks[block].range.start;
        let edit = (field.range.clone(), words.clone());
        let change = put(&self.text, &[edit], (0, 0)).ok_or(t(NOT_CLEAR))?;
        let (change, new) = self.again(Change { place, ..change })?;
        if field.control == Control::Code {
            // Whole lines can become anything that is right.
            return match new.mistakes <= self.mistakes {
                true => Ok(change),
                false => Err(t("The compiler wouldn't understand this.").to_owned()),
            };
        }
        let is_same = new.mistakes <= self.mistakes
            && new.blocks.iter().any(|it| {
                let field_now = field.range.start..field.range.start + words.len();
                it.range.start == place
                    && it.kind == kind
                    && it.parts.len() == self.blocks[block].parts.len()
                    && it.parts.iter().any(|part| match part {
                        Part::Field(it) => it.label == field.label && it.range == field_now,
                        _ => false,
                    })
                    && it.range.end + field.range.len() == self.end_of(block) + words.len()
            })
            && new.lines_with_blocks() == self.lines_with_blocks();
        if is_same || (words.is_empty() && new.mistakes <= self.mistakes) {
            return Ok(change);
        }
        if field.control == Control::Operator && kind.is_value() {
            // `a * b + c` with another sign can belong together in another way.
            let range = self.blocks[block].range.clone();
            let inside = [
                &self.text[range.start..field.range.start],
                &words,
                &self.text[field.range.end..range.end],
            ];
            return self.set_value(block, &format!("({})", inside.concat()));
        }
        Err(t(NOT_CLEAR).to_owned())
    }

    fn end_of(&self, block: usize) -> usize {
        self.blocks[block].range.end
    }

    /// Puts another value in the place of this one.
    pub fn set_value(&self, block: usize, words: &str) -> Answer {
        let words = words.trim();
        if words.is_empty() {
            return Err(t("This place needs a value.").to_owned());
        }
        if !is_whole(words) {
            return Err(t("This isn't a value that fits here.").to_owned());
        }
        let range = self.blocks[block].range.clone();
        for words in [words.to_owned(), format!("({words})")] {
            let edit = (range.clone(), words.clone());
            let change = put(&self.text, &[edit], (0, 0)).ok_or(t(NOT_CLEAR))?;
            let (change, new) = self.again(change)?;
            let is_same = new.mistakes <= self.mistakes
                && new
                    .value_at(&(range.start..range.start + words.len()))
                    .is_some()
                && new.lines_with_blocks() == self.lines_with_blocks();
            if is_same {
                return Ok(change);
            }
        }
        Err(t("This isn't a value that fits here.").to_owned())
    }

    /// Adds a new block. `unit` is one step of indentation.
    pub fn add(&self, tool: Tool, list: usize, at: usize, unit: &str) -> Answer {
        let start = self.start_of(tool, &self.names_in(list, at), self.lists[list].role);
        let text = start.text.replace('\t', unit);
        let (mut edits, into) = self.insert(&text, "", list, at, unit)?;
        // The cells of a notebook have such lines in a cell of their own.
        let header = start
            .header
            .filter(|header| self.lists[0].role == Role::File && !self.includes(header));
        if let Some(header) = header {
            edits.push(self.include(header));
        }
        self.finish(edits, into, 1)
    }

    fn include(&self, header: &str) -> Edit {
        let items = &self.lists[0].items;
        let line = format!("#include <{header}>");
        let last = items
            .iter()
            .rev()
            .find(|&&item| self.blocks[item].kind == Kind::Include);
        if let Some(&last) = last {
            let end = self.line_end(self.text[..self.end_of(last)].trim_end().len());
            return (end..end, format!("\n{line}"));
        }
        let is_words = |item: &&usize| self.blocks[**item].kind == Kind::Comment;
        let first = items.iter().find(|item| !is_words(item));
        let place = first.map_or(0, |&first| self.line_start(self.blocks[first].range.start));
        (place..place, format!("{line}\n\n"))
    }

    fn finish(&self, edits: Vec<Edit>, into: usize, more: isize) -> Answer {
        let change = put(&self.text, &edits, (0, into)).ok_or(t(NO_ROOM))?;
        let (change, new) = self.again(change)?;
        let before = self.lines_with_blocks() as isize;
        let is_right =
            new.mistakes <= self.mistakes && new.lines_with_blocks() as isize >= before + more;
        match is_right {
            true => Ok(change),
            false => Err(t(NO_ROOM).to_owned()),
        }
    }

    /// The changes that put `text` into a list, whose lines start with `old` so far, and
    /// where the text begins in the first of them.
    fn insert(
        &self,
        text: &str,
        old: &str,
        list: usize,
        at: usize,
        unit: &str,
    ) -> Result<(Vec<Edit>, usize), String> {
        let it = &self.lists[list];
        if !it.role.has_lines() || at > it.items.len() {
            return Err(t(NO_ROOM).to_owned());
        }
        let outer = match it.owner {
            Some(owner) => self.indent_of(self.blocks[owner].range.start).to_owned(),
            None => String::new(),
        };
        let deeper = match it.owner.map(|owner| self.blocks[owner].kind) {
            None | Some(Kind::Condition) => outer.clone(),
            Some(_) => format!("{outer}{unit}"),
        };
        let start_of = |item: usize| self.blocks[item].range.start;
        if !it.is_braced {
            if it
                .owner
                .is_some_and(|owner| self.blocks[owner].kind == Kind::Condition)
            {
                return Err(t(NO_ROOM).to_owned());
            }
            return Ok(self.wrap(text, old, list, at, (&outer, &deeper)));
        }
        let Some(&near) = it.items.get(at.saturating_sub(1)) else {
            let inside = &self.text[it.range.clone()];
            if !inside.trim().is_empty() {
                return Err(t(NO_ROOM).to_owned());
            }
            let words = shift(text, old, &deeper);
            let kind = it.owner.map(|owner| self.blocks[owner].kind);
            return Ok(match kind {
                None => (vec![(it.range.clone(), format!("{words}\n"))], 0),
                Some(Kind::Case) => {
                    let place = it.range.start..it.range.start;
                    (
                        vec![(place, format!("\n{deeper}{words}"))],
                        1 + deeper.len(),
                    )
                }
                Some(_) => (
                    vec![(it.range.clone(), format!("\n{deeper}{words}\n{outer}"))],
                    1 + deeper.len(),
                ),
            });
        };
        let line = self.indent_at(start_of(near));
        let indent = line.unwrap_or(&deeper).to_owned();
        let words = shift(text, old, &indent);
        if at == 0 {
            let place = start_of(near)..start_of(near);
            return Ok(match line {
                Some(_) => (vec![(place, format!("{words}\n{indent}"))], 0),
                None => (
                    vec![(place, format!("\n{indent}{words}\n{indent}"))],
                    1 + indent.len(),
                ),
            });
        }
        // Some blocks end with their line.
        let mut end = self.text[..self.end_of(near)].trim_end().len();
        // Words behind a line belong to it.
        let behind = it.items.get(at).filter(|&&next| {
            self.blocks[next].kind == Kind::Comment
                && !self.text[end..start_of(next)].contains('\n')
        });
        if let Some(&words) = behind {
            end = self.end_of(words);
        }
        let mut new = format!("\n{indent}{words}");
        let rest = &self.text[end..self.line_end(end)];
        if !rest.trim().is_empty() {
            let is_last = end + (rest.len() - rest.trim_start().len()) >= it.range.end;
            new.push('\n');
            new += if is_last { &outer } else { &indent };
            // The spaces before the rest are in the new line already.
            let spaces = rest.len() - rest.trim_start().len();
            return Ok((vec![(end..end + spaces, new)], 1 + indent.len()));
        }
        if it.role == Role::File && it.owner.is_none() && text.contains('\n') {
            new.insert(0, '\n');
            return Ok((vec![(end..end, new)], 2 + indent.len()));
        }
        Ok((vec![(end..end, new)], 1 + indent.len()))
    }

    /// Gives a list without braces some, and puts the text before or after its statement.
    fn wrap(
        &self,
        text: &str,
        old: &str,
        list: usize,
        at: usize,
        (outer, deeper): (&str, &str),
    ) -> (Vec<Edit>, usize) {
        let range = self.lists[list].range.clone();
        let before = self.text[..range.start].trim_end().len();
        let only = &self.text[range.clone()];
        let is_empty = matches!(only.trim(), ";" | "");
        let only = shift(only, self.indent_of(range.start), deeper);
        let words = shift(text, old, deeper);
        // Behind a comment, a bracket would belong to it.
        let line = &self.text[self.line_start(before)..before];
        let open = match line.contains("//") {
            true => format!("\n{outer}{{\n{deeper}"),
            false => format!(" {{\n{deeper}"),
        };
        let (inside, into) = match (is_empty, at) {
            (true, _) => (words, 0),
            (_, 0) => (format!("{words}\n{deeper}{only}"), 0),
            _ => {
                let first = format!("{only}\n{deeper}");
                let into = first.len();
                (first + &words, into)
            }
        };
        let into = open.len() + into;
        let new = format!("{open}{inside}\n{outer}}}");
        (vec![(before..range.end, new)], into)
    }

    /// What to take away with a block: its whole lines, or the comma beside it.
    fn cut(&self, block: usize) -> Result<Edit, String> {
        let range = self.blocks[block].range.clone();
        let Home::List(list, at) = self.blocks[block].home else {
            return Err(t("This place needs a value.").to_owned());
        };
        let list = &self.lists[list];
        if !list.role.has_lines() {
            let range = match (at, list.items.get(at + 1)) {
                (_, Some(&next)) => range.start..self.blocks[next].range.start,
                (0, None) if list.role == Role::Stream => {
                    return Err(t("One value has to stay.").to_owned());
                }
                (0, None) => range,
                (_, None) => self.end_of(list.items[at - 1])..range.end,
            };
            return Ok((range, String::new()));
        }
        if !list.is_braced {
            let is_condition = list
                .owner
                .is_some_and(|owner| self.blocks[owner].kind == Kind::Condition);
            if is_condition {
                return Err(t(NO_ROOM).to_owned());
            }
            let owner = list.owner.map_or(0, |owner| self.blocks[owner].range.start);
            let before = self.text[..range.start].trim_end().len();
            let new = format!(" {{\n{}}}", self.indent_of(owner));
            return Ok((before..range.end, new));
        }
        let end = self.text[..range.end].trim_end().len();
        let line = self.line_end(end);
        let is_alone =
            self.indent_at(range.start).is_some() && self.text[end..line].trim().is_empty();
        if is_alone {
            let start = self.line_start(range.start);
            return Ok((start..(line + 1).min(self.text.len()), String::new()));
        }
        let spaces = self.text[end..line].len() - self.text[end..line].trim_start().len();
        Ok((range.start..end + spaces, String::new()))
    }

    pub fn remove(&self, block: usize) -> Answer {
        let edit = self.cut(block)?;
        let place = edit.0.start;
        let change = put(&self.text, &[edit], (0, 0)).ok_or(t(NOT_CLEAR))?;
        let (mut change, new) = self.again(change)?;
        if new.mistakes > self.mistakes {
            return Err(t(NOT_CLEAR).to_owned());
        }
        // The one before it, or what it was in.
        change.place = match self.blocks[block].home {
            Home::List(list, at) if at > 0 => {
                self.blocks[self.lists[list].items[at - 1]].range.start
            }
            _ => self
                .owner(block)
                .map_or(place, |owner| self.blocks[owner].range.start),
        };
        Ok(change)
    }

    /// Whether `move_to` can take a block there. Its own places aren't another one.
    pub fn can_move(&self, block: usize, list: usize, at: usize) -> bool {
        let Home::List(home, now) = self.blocks[block].home else {
            return false;
        };
        let to = &self.lists[list];
        let is_inside = to.owner.is_some_and(|owner| self.is_inside(owner, block));
        let fits = (self.lists[home].role == Role::Cases) == (to.role == Role::Cases);
        let is_same = home == list && (at == now || at == now + 1);
        self.lists[home].role.has_lines() && to.role.has_lines() && !is_inside && !is_same && fits
    }

    pub fn move_to(&self, block: usize, list: usize, at: usize, unit: &str) -> Answer {
        if !self.can_move(block, list, at) {
            return Err(t(NO_ROOM).to_owned());
        }
        let range = self.blocks[block].range.clone();
        let text = self.text[range.clone()].trim_end();
        let old = self.indent_of(range.start).to_owned();
        let (mut edits, into) = self.insert(text, &old, list, at, unit)?;
        let away = self.cut(block)?;
        let meets = |edit: &Edit| edit.0.start < away.0.end && away.0.start < edit.0.end;
        if edits.iter().any(meets) {
            return Err(t(NO_ROOM).to_owned());
        }
        edits.push(away);
        self.finish(edits, into, 0)
    }

    /// Moves a block one place up or down, also into a group beside it or out of its own.
    pub fn neighbor(&self, block: usize, down: bool) -> Option<(usize, usize)> {
        let Home::List(list, at) = self.blocks[block].home else {
            return None;
        };
        let items = &self.lists[list].items;
        let beside = match down {
            true => items.get(at + 1),
            false => at.checked_sub(1).and_then(|at| items.get(at)),
        };
        if let Some(&beside) = beside {
            let mut inner = self.lists_of(beside).filter(|&inner| {
                let role = self.lists[inner].role;
                role.has_lines() && role == self.lists[list].role
            });
            let inner = match down {
                true => inner.next(),
                false => inner.last(),
            };
            return Some(match (inner, down) {
                (Some(inner), true) => (inner, 0),
                (Some(inner), false) => (inner, self.lists[inner].items.len()),
                (None, true) => (list, at + 2),
                (None, false) => (list, at - 1),
            });
        }
        let owner = self.lists[list].owner?;
        // From the first group of a block to its second.
        let groups = self
            .lists_of(owner)
            .filter(|&it| self.lists[it].role.has_lines());
        let groups: Vec<_> = groups.collect();
        let place = groups.iter().position(|&it| it == list)?;
        let other = match down {
            true => groups.get(place + 1),
            false => place.checked_sub(1).and_then(|place| groups.get(place)),
        };
        if let Some(&other) = other {
            let end = self.lists[other].items.len();
            return Some((other, if down { 0 } else { end }));
        }
        match self.blocks[owner].home {
            Home::List(home, at) => Some((home, at + usize::from(down))),
            Home::Input(_) => None,
        }
    }

    pub fn duplicate(&self, block: usize, unit: &str) -> Answer {
        let Home::List(list, at) = self.blocks[block].home else {
            return Err(t(NO_ROOM).to_owned());
        };
        let range = self.blocks[block].range.clone();
        let mut text = self.text[range.clone()].trim_end().to_owned();
        if !self.lists[list].role.has_lines() {
            return self.add_value(list, at + 1, &text);
        }
        // Two things of one name can't be in one place.
        let name = self
            .fields(block)
            .find(|field| field.control == Control::Name);
        let is_own = !matches!(self.blocks[block].kind, Kind::For | Kind::Each);
        if let Some(name) = name.filter(|_| is_own) {
            let place = name.range.start - range.start..name.range.end - range.start;
            text.replace_range(place, &self.new_name(self.words(&name.range)));
        }
        let old = self.indent_of(range.start).to_owned();
        let (edits, into) = self.insert(&text, &old, list, at + 1, unit)?;
        self.finish(edits, into, 1)
    }

    /// Adds a value to a list of values.
    pub fn add_value(&self, list: usize, at: usize, words: &str) -> Answer {
        let it = &self.lists[list];
        let between = match it.role {
            Role::Arguments => ", ",
            Role::Stream => {
                let first = &self.blocks[*it.items.first().ok_or(t(NO_ROOM))?];
                let before = self.text[..first.range.start].trim_end();
                match before.ends_with("<<") {
                    true => " << ",
                    false => " >> ",
                }
            }
            _ => return Err(t(NO_ROOM).to_owned()),
        };
        let (place, words, into) = match (at, it.items.get(at)) {
            (_, Some(&next)) => {
                let start = self.blocks[next].range.start;
                (start, format!("{words}{between}"), 0)
            }
            (0, None) => (it.range.start, words.to_owned(), 0),
            (_, None) => {
                let end = self.end_of(it.items[it.items.len() - 1]);
                (end, format!("{between}{words}"), between.len())
            }
        };
        let change = put(&self.text, &[(place..place, words)], (0, into)).ok_or(t(NOT_CLEAR))?;
        let (change, new) = self.again(change)?;
        match new.mistakes <= self.mistakes && new.blocks.len() > self.blocks.len() {
            true => Ok(change),
            false => Err(t(NOT_CLEAR).to_owned()),
        }
    }
}

/// Whether every bracket has its other one. `a) + (b` would be right between two others.
fn is_whole(words: &str) -> bool {
    let mut open = Vec::new();
    let mut quote = None;
    let mut is_escaped = false;
    for char in words.chars() {
        if quote.is_some() {
            if !is_escaped && quote == Some(char) {
                quote = None;
            }
            is_escaped = char == '\\' && !is_escaped;
            continue;
        }
        match char {
            '"' => quote = Some(char),
            '(' => open.push(')'),
            '[' => open.push(']'),
            '{' => open.push('}'),
            ')' | ']' | '}' if open.pop() != Some(char) => return false,
            _ => {}
        }
    }
    open.is_empty()
}

/// Text that someone typed, as it has to be between quotation marks.
fn quoted(words: &str) -> String {
    let mut new = String::with_capacity(words.len());
    let mut is_escaped = false;
    for char in words.chars() {
        match char {
            '"' if !is_escaped => new += "\\\"",
            '\n' => new += "\\n",
            _ => new.push(char),
        }
        is_escaped = char == '\\' && !is_escaped;
    }
    if is_escaped {
        new.push('\\');
    }
    new
}
