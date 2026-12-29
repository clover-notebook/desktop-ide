//! Where each motion and text object leads to.

use clover_words::t;
use std::ops::Range;

use crate::command::Motion;
use crate::objects;
use crate::search::find;
use crate::session::{Done, Session, Stop, beep, complain};
use crate::text::{
    after, before, first_letter, is_empty_line, last_in_line, last_row, line_end, line_start,
    row_of, row_start,
};
use crate::words::Walker;
use crate::{Ask, Find, Mode, Pattern, Shape, Want};

/// How much of the text between two places an operator takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Without the letter at the end.
    Before,
    /// With it.
    With,
    Lines,
}

/// Where a motion went. A text object also has its own start.
#[derive(Debug)]
pub struct Way {
    pub from: Option<usize>,
    pub to: usize,
    pub reach: Reach,
    /// Cut texts also go to the numbered registers, however short they are.
    pub is_far: bool,
    /// The rule for motions that end at the start of a line doesn't count.
    pub is_exact: bool,
}

fn way(to: usize, reach: Reach) -> Result<Way, Stop> {
    Ok(Way {
        from: None,
        to,
        reach,
        is_far: false,
        is_exact: false,
    })
}

fn object(range: Range<usize>, text: &str) -> Result<Way, Stop> {
    if range.is_empty() {
        return Ok(Way {
            from: Some(range.start),
            to: range.start,
            reach: Reach::Before,
            is_far: false,
            is_exact: false,
        });
    }
    let to = before(text, range.end);
    Ok(Way {
        from: Some(range.start),
        to,
        reach: Reach::With,
        is_far: false,
        is_exact: false,
    })
}

impl Session<'_> {
    pub fn move_by(&mut self, motion: &Motion, count: Option<usize>) -> Done {
        let is_visual = matches!(self.me.mode, Mode::Visual(_));
        if is_visual && motion.name != "$" && self.me.want != Some(Want::End) {
            self.me.to_ends = false;
        }
        let way = self.way(motion, count, None)?;
        if let Some(from) = way.from {
            // In Visual mode, an object is selected.
            self.me.anchor = from;
            if way.reach == Reach::Lines {
                self.me.mode = Mode::Visual(Shape::Line);
            } else if self.me.mode == Mode::Visual(Shape::Line) {
                self.me.mode = Mode::Visual(Shape::Char);
            }
            if !is_visual {
                self.me.mode = Mode::Visual(Shape::Char);
            }
        }
        self.me.cursor = way.to;
        if is_visual {
            self.me.to_ends = self.me.want == Some(Want::End) && self.keeps_want;
        }
        Ok(())
    }

    /// `operator` is the one that waits for this motion.
    pub fn way(
        &mut self,
        motion: &Motion,
        count: Option<usize>,
        operator: Option<&str>,
    ) -> Result<Way, Stop> {
        use Reach::{Before, Lines, With};
        let at = self.me.cursor;
        let times = count.unwrap_or(1);
        let is_visual = matches!(self.me.mode, Mode::Visual(_));
        let name = motion.name;
        let last = last_row(&self.text);
        let row = row_of(&self.text, at).min(last);
        match name {
            "h" | "<Left>" | "<BS>" | "<C-h>" => {
                let mut to = at;
                let crosses = matches!(name, "<BS>" | "<C-h>");
                let takes_break = matches!(operator, Some("d" | "c"));
                let mut is_exact = false;
                for _ in 0..times {
                    if to > line_start(&self.text, to) {
                        to = before(&self.text, to);
                    } else if crosses && to > 0 {
                        // Deleting also takes the line break.
                        to = before(&self.text, to);
                        is_exact |= takes_break;
                        if !takes_break && to > line_start(&self.text, to) {
                            to = before(&self.text, to);
                        }
                    } else {
                        break;
                    }
                }
                if to == at && operator.is_none() {
                    return beep();
                }
                Ok(Way {
                    is_exact,
                    ..way(to, Before)?
                })
            }
            "l" | "<Right>" | " " => {
                let mut to = at;
                for _ in 0..times {
                    let end = line_end(&self.text, to);
                    let rests = operator.is_some() || is_visual;
                    let is_last = to >= end || (!rests && after(&self.text, to) >= end);
                    if !is_last {
                        to = after(&self.text, to);
                    } else if name == " " && end < self.end() {
                        to = end + 1;
                    } else {
                        break;
                    }
                }
                if to == at && operator.is_none() {
                    return beep();
                }
                way(to, Before)
            }
            "j" | "<Down>" | "<C-j>" | "<C-n>" | "gj" | "k" | "<Up>" | "<C-p>" | "gk" => {
                let is_down = matches!(name, "j" | "<Down>" | "<C-j>" | "<C-n>" | "gj");
                let to = self.row_away(row, times, is_down)?;
                let want = self.wanted();
                self.me.want = Some(want);
                self.keeps_want = true;
                way(self.at_wanted(to, want), Lines)
            }
            "+" | "<CR>" | "-" => {
                let to = self.row_away(row, times, name != "-")?;
                way(first_letter(&self.text, row_start(&self.text, to)), Lines)
            }
            "_" => {
                let to = self.row_away(row, times - 1, true)?;
                if operator == Some("y") {
                    return way(at, Lines);
                }
                way(first_letter(&self.text, row_start(&self.text, to)), Lines)
            }
            "0" | "<Home>" | "g0" => way(line_start(&self.text, at), Before),
            "^" | "g^" => way(first_letter(&self.text, at), Before),
            "$" | "<End>" | "g$" => {
                let to = self.row_away(row, times - 1, true)?;
                self.me.want = Some(Want::End);
                self.keeps_want = true;
                let start = row_start(&self.text, to);
                let end = match is_visual {
                    true => line_end(&self.text, start),
                    false => last_in_line(&self.text, start),
                };
                way(end, With)
            }
            "g_" => {
                let to = self.row_away(row, times - 1, true)?;
                let start = row_start(&self.text, to);
                let line = &self.text[start..line_end(&self.text, start)];
                let shown = line.trim_end_matches([' ', '\t']).len();
                let end = if shown == 0 {
                    start
                } else {
                    before(&self.text, start + shown)
                };
                way(end, With)
            }
            "|" => {
                let want = Want::Column(times - 1);
                let to = self.at_wanted(row, want);
                self.me.want = Some(want);
                self.keeps_want = true;
                way(to, Before)
            }
            "gm" | "gM" => {
                let start = line_start(&self.text, at);
                let line = &self.text[start..line_end(&self.text, at)];
                let middle = line.chars().count() / 2;
                let inner = line
                    .char_indices()
                    .nth(middle)
                    .map_or(0, |(inner, _)| inner);
                way(start + inner, Before)
            }
            "go" => {
                self.note_jump();
                let mut to = (times - 1).min(self.end());
                while !self.text.is_char_boundary(to) {
                    to -= 1;
                }
                way(to, Before)
            }
            "G" | "gg" => {
                self.note_jump();
                let to = match count {
                    Some(count) => (count - 1).min(last),
                    None if name == "G" => last,
                    None => 0,
                };
                way(first_letter(&self.text, row_start(&self.text, to)), Lines)
            }
            "H" | "M" | "L" => {
                self.note_jump();
                let screen = self.look.screen.start..self.look.screen.end.min(last + 1);
                let to = match name {
                    "H" => screen.start + times - 1,
                    "M" => (screen.start + screen.end) / 2,
                    _ => screen.end.saturating_sub(times),
                };
                let to = to.clamp(screen.start.min(last), last);
                way(first_letter(&self.text, row_start(&self.text, to)), Lines)
            }
            "%" => {
                self.note_jump();
                if let Some(percent) = count {
                    let to = (percent.min(100) * (last + 1)).div_ceil(100).max(1) - 1;
                    return way(first_letter(&self.text, row_start(&self.text, to)), Lines);
                }
                let to = self.partner(at)?;
                Ok(Way {
                    from: None,
                    to,
                    reach: With,
                    is_far: true,
                    is_exact: false,
                })
            }
            "w" | "W" | "b" | "B" | "e" | "E" | "ge" | "gE" => self.word_way(name, times, operator),
            "f" | "F" | "t" | "T" => {
                let Some(letter) = motion.letter else {
                    return beep();
                };
                let find = Find {
                    letter,
                    is_back: matches!(name, "F" | "T"),
                    is_before: matches!(name, "t" | "T"),
                };
                self.vim.last_find = Some(find);
                self.find_way(find, times, false)
            }
            ";" | "," => {
                let Some(mut find) = self.vim.last_find else {
                    return beep();
                };
                find.is_back ^= name == ",";
                self.find_way(find, times, true)
            }
            "/" | "?" => {
                let is_back = name == "?";
                let typed = motion.text.as_deref().unwrap_or_default();
                let text = match (typed, &self.vim.pattern) {
                    ("", Some(last)) => last.text.clone(),
                    ("", None) => return complain(t("There is no last search")),
                    _ => typed.to_owned(),
                };
                self.search_way(text, is_back, is_back, times)
            }
            "n" | "N" => {
                let Some(last) = &self.vim.pattern else {
                    return complain(t("There is no last search"));
                };
                let (text, is_back) = (last.text.clone(), last.is_back);
                self.search_way(text, is_back, is_back ^ (name == "N"), times)
            }
            "*" | "#" | "g*" | "g#" => {
                let is_back = name.ends_with('#');
                let (range, is_word) = self.word_here()?;
                let word = crate::ex::quote(&self.text[range.clone()]);
                let text = match is_word && !name.starts_with('g') {
                    true => format!(r"\<{word}\>"),
                    false => word,
                };
                // From the start of the word, so that back doesn't find itself.
                let from = if is_back || range.start > at {
                    range.start
                } else {
                    at
                };
                self.note_jump();
                self.me.cursor = from;
                let found = self.search_way(text, is_back, is_back, times);
                self.me.cursor = at;
                found
            }
            "gn" | "gN" => {
                let Some(last) = &self.vim.pattern else {
                    return complain(t("There is no last search"));
                };
                let pattern = self.vim.compile(&last.text).or_else(complain)?;
                let here = pattern
                    .find_iter(&self.text)
                    .map(|found| found.range())
                    .find(|found| found.start <= at && at < found.end);
                let found = here.or_else(|| find(&self.text, at, &pattern, name == "gN"));
                let Some(found) = found else { return beep() };
                object(found, &self.text)
            }
            "'" | "g'" | "`" | "g`" => {
                let Some(letter) = motion.letter else {
                    return beep();
                };
                let Some(to) = self.mark(letter) else {
                    return complain(t!("There is no mark {letter}", letter));
                };
                if !name.starts_with('g') {
                    self.note_jump();
                }
                if name.ends_with('\'') {
                    return way(first_letter(&self.text, to), Lines);
                }
                Ok(Way {
                    from: None,
                    to,
                    reach: Before,
                    is_far: true,
                    is_exact: false,
                })
            }
            "{" | "}" => {
                self.note_jump();
                let found = objects::next_paragraph(&self.text, at, times, name == "{");
                let Some((to, is_end)) = found else {
                    return beep();
                };
                Ok(Way {
                    from: None,
                    to,
                    reach: if is_end { With } else { Before },
                    is_far: true,
                    is_exact: false,
                })
            }
            "(" | ")" => {
                self.note_jump();
                let mut to = at;
                for _ in 0..times {
                    let next = objects::next_sentence(&self.text, to, name == "(");
                    if next == to {
                        return beep();
                    }
                    to = next;
                }
                let is_end = name == ")" && after(&self.text, to) >= self.end();
                Ok(Way {
                    from: None,
                    to,
                    reach: if is_end { With } else { Before },
                    is_far: true,
                    is_exact: false,
                })
            }
            "[[" | "]]" | "[]" | "][" => {
                self.note_jump();
                let mut to = at;
                let sign = if matches!(name, "[[" | "]]") {
                    '{'
                } else {
                    '}'
                };
                for _ in 0..times {
                    to = objects::next_section(&self.text, to, name.starts_with('['), sign);
                }
                let reach = if operator.is_some() { Lines } else { Before };
                way(to, reach)
            }
            "[(" | "[{" | "])" | "]}" => {
                self.note_jump();
                let sign = if name.ends_with(['(', ')']) { '(' } else { '{' };
                let is_back = name.starts_with('[');
                let found = objects::unmatched(&self.text, at, sign, is_back, times);
                let Some(to) = found else { return beep() };
                Ok(Way {
                    from: None,
                    to,
                    reach: if is_back { Before } else { With },
                    is_far: true,
                    is_exact: false,
                })
            }
            _ => self.object_way(name, times, operator),
        }
    }

    fn row_away(&self, row: usize, count: usize, is_down: bool) -> Result<usize, Stop> {
        let last = last_row(&self.text);
        match is_down {
            _ if count == 0 => Ok(row),
            true if row >= last => beep(),
            true => Ok((row + count).min(last)),
            false if row == 0 => beep(),
            false => Ok(row.saturating_sub(count)),
        }
    }

    fn word_way(&mut self, name: &str, count: usize, operator: Option<&str>) -> Result<Way, Stop> {
        let at = self.me.cursor;
        let big = name.ends_with(|letter: char| letter.is_uppercase());
        let mut walker = Walker {
            text: &self.text,
            at,
            big,
        };
        let end = self.end();
        match name {
            "w" | "W" => {
                let is_blank = matches!(
                    self.text[at..].chars().next(),
                    None | Some(' ' | '\t' | '\n')
                );
                if operator == Some("c") && !is_blank {
                    // To change a word leaves the blanks after it.
                    let _ = walker.next_end(count, true, false);
                    return way(self.on_letter(walker.at.min(end)), Reach::With);
                }
                let found = walker.next_start(count, operator.is_some());
                let to = walker.at.min(end);
                if operator.is_none() && (found.is_err() || to >= end) {
                    // The last letter is as far as it goes.
                    let to = self.on_letter(to);
                    return if to == at && found.is_err() {
                        beep()
                    } else {
                        way(to, Reach::Before)
                    };
                }
                way(to, Reach::Before)
            }
            "b" | "B" => match walker.previous_start(count) {
                Ok(()) => way(walker.at, Reach::Before),
                Err(_) => beep(),
            },
            "e" | "E" => {
                let found = walker.next_end(count, false, false);
                let to = self.on_letter(walker.at.min(end));
                if found.is_err() && operator.is_none() && to == at {
                    return beep();
                }
                way(to, Reach::With)
            }
            _ => match walker.previous_end(count) {
                Ok(()) => way(walker.at, Reach::With),
                Err(_) => beep(),
            },
        }
    }

    /// Not behind the last letter of a line.
    fn on_letter(&self, at: usize) -> usize {
        if at == line_end(&self.text, at) && at > line_start(&self.text, at) {
            return before(&self.text, at);
        }
        at
    }

    fn find_way(&mut self, find: Find, count: usize, is_again: bool) -> Result<Way, Stop> {
        let at = self.me.cursor;
        let (start, end) = (line_start(&self.text, at), line_end(&self.text, at));
        let line = &self.text[start..end];
        let here = at - start;
        let places = line.match_indices(find.letter).map(|(inner, _)| inner);
        let mut places: Vec<usize> = match find.is_back {
            true => places.filter(|it| *it < here).collect(),
            false => places.filter(|it| *it > here).collect(),
        };
        if find.is_back {
            places.reverse();
        }
        // `;` after `t` would find the same letter again.
        if is_again && find.is_before && count == 1 {
            let is_beside = |it: &usize| match find.is_back {
                true => after(line, *it) == here,
                false => after(line, here) == *it,
            };
            if places.first().is_some_and(is_beside) {
                places.remove(0);
            }
        }
        let Some(place) = places.get(count - 1) else {
            return beep();
        };
        let to = start + place;
        match (find.is_back, find.is_before) {
            (false, false) => way(to, Reach::With),
            (false, true) => way(before(&self.text, to), Reach::With),
            (true, false) => way(to, Reach::Before),
            (true, true) => way(after(&self.text, to), Reach::Before),
        }
    }

    pub fn search_way(
        &mut self,
        text: String,
        keeps_back: bool,
        is_back: bool,
        count: usize,
    ) -> Result<Way, Stop> {
        let pattern = self.vim.compile(&text).or_else(complain)?;
        self.vim.pattern = Some(Pattern {
            text: text.clone(),
            is_back: keeps_back,
            is_shown: true,
        });
        let mut at = self.me.cursor;
        for _ in 0..count {
            let Some(found) = find(&self.text, at, &pattern, is_back) else {
                return complain(t!("Not found: {text}", text));
            };
            at = found.start;
        }
        self.note_jump();
        Ok(Way {
            from: None,
            to: at,
            reach: Reach::Before,
            is_far: true,
            is_exact: false,
        })
    }

    /// The word under the cursor or the next one in the line. Without one, the signs.
    pub fn word_here(&self) -> Result<(Range<usize>, bool), Stop> {
        let at = self.me.cursor;
        let (start, end) = (line_start(&self.text, at), line_end(&self.text, at));
        let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
        let is_sign = |letter: char| !is_word(letter) && !letter.is_whitespace();
        for (fits, name) in [(&is_word as &dyn Fn(char) -> bool, true), (&is_sign, false)] {
            let rest = &self.text[at..end];
            let Some(next) = rest.find(fits) else {
                continue;
            };
            let from = at + next;
            let from = match next {
                0 => start + self.text[start..from].trim_end_matches(fits).len(),
                _ => from,
            };
            let length = self.text[from..end].find(|letter| !fits(letter));
            return Ok((from..length.map_or(end, |length| from + length), name));
        }
        beep()
    }

    fn partner(&self, at: usize) -> Result<usize, Stop> {
        let end = line_end(&self.text, at);
        let line = &self.text[at..end];
        let bracket = line.find(['(', ')', '[', ']', '{', '}']);
        let comment = line.find("/*").or_else(|| line.find("*/"));
        if let Some(sign) = comment.filter(|sign| bracket.is_none_or(|bracket| *sign < bracket)) {
            let sign = at + sign;
            let found = match self.text[sign..].starts_with("/*") {
                true => self.text[sign + 2..]
                    .find("*/")
                    .map(|inner| sign + 3 + inner),
                false => self.text[..sign].rfind("/*"),
            };
            return found.map_or_else(beep, Ok);
        }
        let Some(bracket) = bracket else {
            return beep();
        };
        objects::partner(&self.text, at + bracket).map_or_else(beep, Ok)
    }

    fn object_way(
        &mut self,
        name: &str,
        count: usize,
        operator: Option<&str>,
    ) -> Result<Way, Stop> {
        let at = self.me.cursor;
        let is_around = name.starts_with('a');
        let kind = name[1..].replace("<lt>", "<");
        let is_visual = operator.is_none();
        let anchor = if is_visual { self.me.anchor } else { at };
        let (first, last) = (anchor.min(at), anchor.max(at));
        // In Visual mode with more than one letter selected, objects make it larger.
        let grows = is_visual && first != last;
        match &*kind {
            "w" | "W" => {
                if grows && self.me.anchor > at {
                    return beep();
                }
                let from = if grows { after(&self.text, last) } else { at };
                if from > self.end() {
                    return beep();
                }
                let mut walker = Walker {
                    text: &self.text,
                    at: from,
                    big: kind == "W",
                };
                let Ok((start, end, has_end)) = walker.object(count, is_around) else {
                    // As in Vim, the cursor stays as far as it came.
                    self.me.cursor = walker.at;
                    return beep();
                };
                let start = if grows { first } else { start };
                let reach = if has_end { Reach::With } else { Reach::Before };
                Ok(Way {
                    from: Some(start),
                    to: end,
                    reach,
                    is_far: false,
                    is_exact: false,
                })
            }
            "p" => {
                let found = objects::paragraph(&self.text, at, count, is_around);
                let Some((start, end)) = found else {
                    return beep();
                };
                Ok(Way {
                    from: Some(row_start(&self.text, start)),
                    to: row_start(&self.text, end),
                    reach: Reach::Lines,
                    is_far: false,
                    is_exact: false,
                })
            }
            "s" => {
                let start = match is_sentence_start(&self.text, at) {
                    true => at,
                    false => objects::next_sentence(&self.text, at, true),
                };
                let mut end = start;
                for _ in 0..count {
                    end = objects::next_sentence(&self.text, end, false);
                }
                if after(&self.text, end) >= self.end() {
                    end = self.end();
                }
                if !is_around {
                    end = start + self.text[start..end].trim_end().len();
                }
                object(start..end, &self.text)
            }
            "\"" | "'" | "`" => {
                let sign = kind.chars().next().unwrap_or('"');
                match objects::quotes(&self.text, at, sign, is_around || count > 1) {
                    Some(range) if count > 1 && !is_around => {
                        // `2i"` takes the quotes, but not the blanks beside them.
                        let inside = self.text[range.clone()].trim();
                        let skipped = self.text[range.clone()].find(inside).unwrap_or(0);
                        let start = range.start + skipped;
                        object(start..start + inside.len(), &self.text)
                    }
                    Some(range) => object(range, &self.text),
                    None => beep(),
                }
            }
            "a" => match objects::argument(&self.text, at, is_around) {
                Some(range) => object(range, &self.text),
                None => beep(),
            },
            _ => {
                let open = match &*kind {
                    "(" | ")" | "b" => '(',
                    "{" | "}" | "B" => '{',
                    "[" | "]" => '[',
                    _ => '<',
                };
                let mut count = count;
                loop {
                    let found = objects::around(&self.text, first, open, count).or_else(|| {
                        // Outside of brackets, the next ones are meant.
                        let next = self.text[first..].find(open).filter(|_| !grows)?;
                        objects::around(&self.text, first + next, open, 1)
                    });
                    let Some((start, end)) = found else {
                        return beep();
                    };
                    let range = match is_around {
                        true => start..end + 1,
                        false => objects::inside_block(&self.text, start, end),
                    };
                    let is_same = first <= range.start && last >= before(&self.text, range.end);
                    if grows && is_same {
                        count += 1;
                        continue;
                    }
                    if !is_visual && !is_around && self.text[..range.end].ends_with('\n') {
                        let from = Some(range.start);
                        return Ok(Way {
                            from,
                            ..way(range.end, Reach::Before)?
                        });
                    }
                    return object(range, &self.text);
                }
            }
        }
    }

    pub fn mark(&self, letter: char) -> Option<usize> {
        let me = &self.me;
        let at = match letter {
            '<' | '>' => {
                let (shape, anchor, cursor, _) = me.last_visual?;
                let (first, last) = (anchor.min(cursor), anchor.max(cursor));
                match (letter, shape) {
                    ('<', Shape::Line) => line_start(&self.text, first.min(self.text.len())),
                    ('<', _) => first,
                    (_, Shape::Line) => line_end(&self.text, last.min(self.text.len())),
                    _ => last,
                }
            }
            '`' => me.marks.get(&'\'').copied().unwrap_or(0),
            '\'' => me.marks.get(&'\'').copied().unwrap_or(0),
            _ => *me.marks.get(&letter)?,
        };
        Some(at.min(self.end()))
    }

    /// Remembers this place before a jump, for `<C-o>` and `''`.
    pub fn note_jump(&mut self) {
        let at = self.me.cursor;
        self.me.marks.insert('\'', at);
        self.keep_jump(at);
        self.me.jump = self.me.jumps.len();
    }

    fn keep_jump(&mut self, at: usize) {
        let text = &self.text;
        let row = row_of(text, at);
        self.me
            .jumps
            .retain(|it| *it <= text.len() && row_of(text, *it) != row);
        self.me.jumps.push(at);
        if self.me.jumps.len() > 100 {
            self.me.jumps.remove(0);
        }
    }

    /// `<C-o>` and `<C-i>`. Beyond those of this file, the program knows more.
    pub fn go_to_jump(&mut self, count: usize, is_back: bool) -> Done {
        let me = &*self.me;
        if is_back {
            if me.jump == 0 {
                return self.ask(Ask::Back);
            }
            let mut index = me.jump;
            if index == me.jumps.len() {
                let earlier = me.jumps.len();
                self.keep_jump(self.me.cursor);
                // The place may have been in the list already.
                if self.me.jumps.len() == earlier {
                    index -= 1;
                }
            }
            if index == 0 {
                return self.ask(Ask::Back);
            }
            self.me.jump = index.saturating_sub(count);
        } else {
            if me.jump + 1 >= me.jumps.len() {
                return self.ask(Ask::Forward);
            }
            self.me.jump = (me.jump + count).min(me.jumps.len() - 1);
        }
        self.me.cursor = self.me.jumps[self.me.jump].min(self.end());
        Ok(())
    }

    /// `g;` and `g,`
    pub fn go_to_change(&mut self, count: usize, is_back: bool) -> Done {
        let index = match is_back {
            true if self.me.change == 0 => return beep(),
            true => self.me.change.saturating_sub(count),
            false if self.me.change + 1 >= self.me.changes.len() => return beep(),
            false => (self.me.change + count).min(self.me.changes.len() - 1),
        };
        self.me.change = index;
        self.me.cursor = self.me.changes[index].min(self.end());
        Ok(())
    }
}

fn is_sentence_start(text: &str, at: usize) -> bool {
    at == 0
        || is_empty_line(text, at)
        || objects::next_sentence(text, before(text, at), false) == at
}
