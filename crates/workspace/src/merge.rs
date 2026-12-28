//! A text that two sides changed: what comes from where, and which places a person has to
//! decide. The text itself is the only copy of what was decided, so it can also be edited
//! in any other way meanwhile.

use std::collections::HashSet;
use std::ops::Range;

use crate::compare::{self, Part};

const START: &str = "<<<<<<<";
const BASE: &str = "|||||||";
const MIDDLE: &str = "=======";
const END: &str = ">>>>>>>";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Both sides have these lines.
    Same,
    /// Only the first side changed something here.
    First,
    Second,
    /// Both did, and it fits together.
    Both,
    /// A person has to decide.
    Conflict,
}

/// What is there now in place of a conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Both sides with marks around them.
    Open,
    First,
    Second,
    FirstThenSecond,
    SecondThenFirst,
    Nothing,
    /// Something that a person wrote.
    Own,
}

impl Decision {
    /// Those that come from the two sides, in the order in which a text is tried.
    const KNOWN: [Self; 6] = [
        Self::Open,
        Self::First,
        Self::Second,
        Self::FirstThenSecond,
        Self::SecondThenFirst,
        Self::Nothing,
    ];
}

/// Lines that belong together. All ranges are lines, counted from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub origin: Origin,
    pub first: Range<usize>,
    pub second: Range<usize>,
    /// In the text as Git left it.
    merged: Range<usize>,
    /// In the text now.
    pub now: Range<usize>,
    /// Always `Open` where nothing has to be decided.
    pub decision: Decision,
}

impl Section {
    pub fn is_open(&self) -> bool {
        self.origin == Origin::Conflict && self.decision == Decision::Open
    }
}

/// A file with its two sides.
#[derive(Clone, Debug)]
pub struct Merge {
    pub first: String,
    pub second: String,
    /// As Git left it, with marks around each conflict.
    merged: String,
    pub now: String,
    pub sections: Vec<Section>,
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// A line that Git wrote, such as `<<<<<<< HEAD`.
fn is_mark(line: &str, mark: &str) -> bool {
    let rest = line.trim_end().strip_prefix(mark);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// Without the names that Git writes behind its marks, which depend on the command.
fn plain(line: &str) -> &str {
    let marks = [
        (START, "<<<<<<<\n"),
        (BASE, "|||||||\n"),
        (END, ">>>>>>>\n"),
    ];
    let mark = marks.into_iter().find(|(mark, _)| is_mark(line, mark));
    mark.map_or(line, |(_, plain)| plain)
}

fn plain_lines(text: &str) -> Vec<&str> {
    lines(text).into_iter().map(plain).collect()
}

/// Whether marks of Git are in a text.
pub fn has_marks(text: &str) -> bool {
    let has = |mark: &str| lines(text).iter().any(|line| is_mark(line, mark));
    has(START) && has(END)
}

/// One conflict in the text of Git: all of it, and the lines of both sides.
struct Marked {
    all: Range<usize>,
    first: Range<usize>,
    second: Range<usize>,
}

fn marked(lines: &[&str]) -> Vec<Marked> {
    let mut found = Vec::new();
    let mut at = 0;
    let find = |from: usize, marks: &[&str]| {
        let is_wanted = |line: &&str| marks.iter().any(|mark| is_mark(line, mark));
        lines[from..]
            .iter()
            .position(is_wanted)
            .map(|line| from + line)
    };
    while let Some(start) = find(at, &[START]) {
        let ends = find(start, &[BASE, MIDDLE]).and_then(|first_end| {
            let middle = find(first_end, &[MIDDLE])?;
            Some((first_end, middle, find(middle, &[END])?))
        });
        let Some((first_end, middle, end)) = ends else {
            break;
        };
        found.push(Marked {
            all: start..end + 1,
            first: start + 1..first_end,
            second: middle + 1..end,
        });
        at = end + 1;
    }
    found
}

/// Where a boundary between two sections is after these changes. `takes` says that what
/// was changed around it belongs to the section above.
fn moved(boundary: usize, changes: &[Part], takes: bool) -> usize {
    let mut last = None;
    for change in changes {
        let (from, to) = (change.before.start, change.before.end);
        if from > boundary || (from == boundary && !(takes && change.before.is_empty())) {
            break;
        }
        if to > boundary {
            return match takes {
                true => change.after.end,
                false => change.after.start,
            };
        }
        last = Some(change);
    }
    last.map_or(boundary, |change| {
        change.after.end + (boundary - change.before.end)
    })
}

impl Merge {
    /// `merged` is what Git made of both sides, and `now` is the text of the file.
    pub fn new(first: String, second: String, merged: String, now: String) -> Self {
        let sections = sections(&first, &second, &merged);
        let mut merge = Self {
            first,
            second,
            now: merged.clone(),
            merged,
            sections,
        };
        merge.name_decisions();
        merge.follow(now);
        merge
    }

    /// The text is another one now.
    pub fn follow(&mut self, now: String) {
        if now == self.now {
            return;
        }
        if !self.place_exactly(&now) {
            let old = plain_lines(&self.now).concat();
            let changes = compare::parts(&old, &plain_lines(&now).concat());
            let mut start = 0;
            let count = self.sections.len();
            for (index, section) in self.sections.iter_mut().enumerate() {
                let takes = section.origin == Origin::Conflict;
                let end = match index + 1 == count {
                    true => lines(&now).len(),
                    false => moved(section.now.end, &changes, takes),
                };
                section.now = start..end.max(start);
                start = section.now.end;
            }
            self.now = now;
            self.name_decisions();
        }
    }

    fn name_decisions(&mut self) {
        let now = plain_lines(&self.now);
        let decisions: Vec<_> = self
            .sections
            .iter()
            .map(|section| {
                if section.origin != Origin::Conflict {
                    return Decision::Open;
                }
                let text = &now[section.now.clone()];
                let mut known = Decision::KNOWN.into_iter();
                let is_it = |decision: &Decision| {
                    let wanted = self.lines_for(section, *decision);
                    wanted
                        .iter()
                        .map(|line| plain(line))
                        .eq(text.iter().copied())
                };
                known.find(is_it).unwrap_or(Decision::Own)
            })
            .collect();
        for (section, decision) in self.sections.iter_mut().zip(decisions) {
            section.decision = decision;
        }
    }

    /// Reads the text as the one of Git with a known decision for each conflict. This is
    /// always right, while a comparison can mistake one line for an equal one beside it.
    fn place_exactly(&mut self, text: &str) -> bool {
        let now = plain_lines(text);
        let choices: Vec<Vec<(Decision, Vec<&str>)>> = self
            .sections
            .iter()
            .map(|section| {
                let decisions = match section.origin {
                    Origin::Conflict => &Decision::KNOWN[..],
                    _ => &[Decision::Open],
                };
                let of = |decision: &Decision| {
                    let lines = self.lines_for(section, *decision);
                    (*decision, lines.into_iter().map(plain).collect())
                };
                decisions.iter().map(of).collect()
            })
            .collect();
        // Which choice was taken for each section so far, and where each starts.
        let mut taken: Vec<(usize, usize)> = Vec::new();
        let mut failed = HashSet::new();
        let (mut at, mut choice) = (0, 0);
        loop {
            let section = taken.len();
            if section == choices.len() && at == now.len() {
                break;
            }
            let fits = choices.get(section).and_then(|choices| {
                if failed.contains(&(section, at)) {
                    return None;
                }
                (choice..choices.len()).find(|index| now[at..].starts_with(&choices[*index].1))
            });
            if let Some(index) = fits {
                taken.push((index, at));
                at += choices[section][index].1.len();
                choice = 0;
                continue;
            }
            failed.insert((section, at));
            let Some((index, start)) = taken.pop() else {
                return false;
            };
            // The place before is tried again, with what comes after this choice.
            (at, choice) = (start, index + 1);
        }
        let places: Vec<_> = taken
            .iter()
            .enumerate()
            .map(|(section, (index, start))| {
                let (decision, lines) = &choices[section][*index];
                (*decision, *start..start + lines.len())
            })
            .collect();
        for (section, (decision, now)) in self.sections.iter_mut().zip(places) {
            section.decision = decision;
            section.now = now;
        }
        text.clone_into(&mut self.now);
        true
    }

    /// The lines that a section has after a decision. Not for `Own`.
    fn lines_for(&self, section: &Section, decision: Decision) -> Vec<&str> {
        let first = &lines(&self.first)[section.first.clone()];
        let second = &lines(&self.second)[section.second.clone()];
        match decision {
            Decision::First => first.to_vec(),
            Decision::Second => second.to_vec(),
            Decision::FirstThenSecond => [first, second].concat(),
            Decision::SecondThenFirst => [second, first].concat(),
            Decision::Nothing => Vec::new(),
            Decision::Open | Decision::Own => lines(&self.merged)[section.merged.clone()].to_vec(),
        }
    }

    /// How many conflicts wait for a decision.
    pub fn count_open(&self) -> usize {
        self.sections.iter().filter(|it| it.is_open()).count()
    }

    pub fn count_conflicts(&self) -> usize {
        let conflicts = self.sections.iter();
        conflicts.filter(|it| it.origin == Origin::Conflict).count()
    }

    /// Makes the same decision for all of these conflicts. The answer is the new text.
    pub fn decide(&mut self, wanted: impl Fn(usize) -> bool, decision: Decision) -> String {
        let now = lines(&self.now);
        let mut text = String::new();
        let mut places = Vec::new();
        let mut start = 0;
        for (index, section) in self.sections.iter().enumerate() {
            let is_wanted = section.origin == Origin::Conflict && wanted(index);
            let new = match is_wanted {
                true => self.lines_for(section, decision),
                false => now[section.now.clone()].to_vec(),
            };
            let end = start + new.len();
            places.push((start..end, is_wanted));
            start = end;
            for line in new {
                // The last line of a file can lack its end.
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text += line;
            }
        }
        self.now = text;
        for (section, (now, is_wanted)) in self.sections.iter_mut().zip(places) {
            section.now = now;
            if is_wanted {
                section.decision = decision;
            }
        }
        self.now.clone()
    }
}

/// What both sides and the text of Git have in common, from the top.
fn sections(first: &str, second: &str, merged: &str) -> Vec<Section> {
    let all = lines(merged);
    let conflicts = marked(&all);
    // The text of Git as if one side had been taken everywhere, and for each of its lines
    // where it is in the text of Git.
    let side = |of: fn(&Marked) -> &Range<usize>| {
        let (mut text, mut places) = (String::new(), Vec::new());
        let mut next = conflicts.iter().peekable();
        for (at, line) in all.iter().enumerate() {
            while next.peek().is_some_and(|it| it.all.end <= at) {
                next.next();
            }
            let is_in_it = |it: &&Marked| !it.all.contains(&at) || of(it).contains(&at);
            if next.peek().is_none_or(is_in_it) {
                text += line;
                places.push(at);
            }
        }
        (text, places)
    };
    let (text, of_first) = side(|it| &it.first);
    let first_changes = compare::parts(&text, first);
    let (text, of_second) = side(|it| &it.second);
    let second_changes = compare::parts(&text, second);
    // Changes of one side, in lines of the text of Git.
    let in_merged = |changes: &[Part], places: &[usize]| -> Vec<Range<usize>> {
        let place = |at: usize| places.get(at).copied().unwrap_or(all.len());
        let mut found = Vec::new();
        for change in changes {
            let start = place(change.before.start);
            let end = match change.before.is_empty() {
                true => start,
                false => place(change.before.end - 1) + 1,
            };
            found.push(start..end);
        }
        found
    };
    // What the first side lacks comes from the second one.
    let mut places: Vec<(Range<usize>, Origin)> = Vec::new();
    let from_second = in_merged(&first_changes, &of_first);
    let from_first = in_merged(&second_changes, &of_second);
    places.extend(from_second.into_iter().map(|it| (it, Origin::Second)));
    places.extend(from_first.into_iter().map(|it| (it, Origin::First)));
    places.extend(
        conflicts
            .iter()
            .map(|it| (it.all.clone(), Origin::Conflict)),
    );
    places.sort_by_key(|(range, _)| (range.start, range.end));
    let mut joined: Vec<(Range<usize>, Origin)> = Vec::new();
    for (range, origin) in places {
        match joined.last_mut() {
            Some((last, of_last)) if range.start < last.end || range == *last => {
                last.end = last.end.max(range.end);
                *of_last = match (*of_last, origin) {
                    (Origin::Conflict, _) | (_, Origin::Conflict) => Origin::Conflict,
                    (one, other) if one == other => one,
                    _ => Origin::Both,
                };
            }
            _ => joined.push((range, origin)),
        }
    }
    let mut found: Vec<(Range<usize>, Origin)> = Vec::new();
    let mut at = 0;
    for (range, origin) in joined {
        if range.start > at {
            found.push((at..range.start, Origin::Same));
        }
        at = range.end;
        found.push((range, origin));
    }
    if at < all.len() || found.is_empty() {
        found.push((at..all.len(), Origin::Same));
    }
    // Where a line of the text of Git is in the text of one side.
    let boundary = |line: usize, places: &[usize], changes: &[Part], takes: bool| {
        let at = places.partition_point(|place| *place < line);
        moved(at, changes, takes)
    };
    let (mut first_at, mut second_at) = (0, 0);
    let count = found.len();
    let ends = [lines(first).len(), lines(second).len()];
    let sections = found
        .into_iter()
        .enumerate()
        .map(|(index, (merged, origin))| {
            let takes = origin != Origin::Same;
            let is_last = index + 1 == count;
            let end = |places: &[usize], changes: &[Part], all: usize, start: usize| match is_last {
                true => all,
                false => boundary(merged.end, places, changes, takes).max(start),
            };
            let first_end = end(&of_first, &first_changes, ends[0], first_at);
            let second_end = end(&of_second, &second_changes, ends[1], second_at);
            let section = Section {
                origin,
                first: first_at..first_end,
                second: second_at..second_end,
                now: merged.clone(),
                merged,
                decision: Decision::Open,
            };
            (first_at, second_at) = (first_end, second_end);
            section
        });
    sections.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MERGED: &str = "top\nnew\na\n<<<<<<< HEAD\nb1\n=======\nb2\n>>>>>>> other\nc\nd\nend\n";
    const FIRST: &str = "top\nnew\na\nb1\nc\nd\ngone\nend\n";
    const SECOND: &str = "top\na\nb2\nc\nd\nend\n";

    fn merge(now: &str) -> Merge {
        Merge::new(FIRST.into(), SECOND.into(), MERGED.into(), now.into())
    }

    fn shown(merge: &Merge) -> Vec<(Origin, String, String, String)> {
        let part = |text: &str, range: &Range<usize>| lines(text)[range.clone()].concat();
        let sections = merge.sections.iter();
        sections
            .map(|it| {
                (
                    it.origin,
                    part(&merge.first, &it.first),
                    part(&merge.now, &it.now),
                    part(&merge.second, &it.second),
                )
            })
            .collect()
    }

    #[test]
    fn says_what_comes_from_where() {
        let merge = merge(MERGED);
        let conflict = "<<<<<<< HEAD\nb1\n=======\nb2\n>>>>>>> other\n";
        let expected = [
            (Origin::Same, "top\n", "top\n", "top\n"),
            (Origin::First, "new\n", "new\n", ""),
            (Origin::Same, "a\n", "a\n", "a\n"),
            (Origin::Conflict, "b1\n", conflict, "b2\n"),
            (Origin::Same, "c\nd\n", "c\nd\n", "c\nd\n"),
            // The second side took a line away.
            (Origin::Second, "gone\n", "", ""),
            (Origin::Same, "end\n", "end\n", "end\n"),
        ];
        let expected = expected.map(|(origin, a, b, c)| (origin, a.into(), b.into(), c.into()));
        assert_eq!(shown(&merge), expected);
        assert_eq!((merge.count_open(), merge.count_conflicts()), (1, 1));
    }

    #[test]
    fn decides_and_decides_again() {
        let mut merge = merge(MERGED);
        for (decision, text) in [
            (Decision::First, "b1\n"),
            (Decision::SecondThenFirst, "b2\nb1\n"),
            (Decision::Nothing, ""),
            (Decision::Second, "b2\n"),
            (
                Decision::Open,
                "<<<<<<< HEAD\nb1\n=======\nb2\n>>>>>>> other\n",
            ),
        ] {
            let now = merge.decide(|_| true, decision);
            assert_eq!(now, format!("top\nnew\na\n{text}c\nd\nend\n"));
            assert_eq!(super::tests::merge(&now).sections, merge.sections);
            assert_eq!(merge.sections[3].decision, decision);
        }
    }

    #[test]
    fn follows_what_someone_writes() {
        let mut merge = merge(MERGED);
        let own = "top\nnew\na\nb1 and b2\nc\nmore\nd\nend\n";
        merge.follow(own.into());
        assert_eq!(merge.sections[3].decision, Decision::Own);
        assert_eq!(shown(&merge)[3].2, "b1 and b2\n");
        assert_eq!(merge.count_open(), 0);
        let now = merge.decide(|_| true, Decision::First);
        assert_eq!(now, own.replace("b1 and b2", "b1"));
        assert_eq!(merge.sections[3].decision, Decision::First);
        // The same when it only sees the end of it.
        let late = super::tests::merge(own);
        assert_eq!(late.sections[3].decision, Decision::Own);
        assert_eq!(shown(&late)[3].2, "b1 and b2\n");
    }

    #[test]
    fn is_not_confused_by_equal_lines() {
        let (first, second) = ("x\nx\ny\n", "x\nz\ny\n");
        let merged = "x\n<<<<<<< a\nx\n=======\nz\n>>>>>>> b\ny\n";
        let mut merge = Merge::new(first.into(), second.into(), merged.into(), merged.into());
        merge.follow(first.into());
        assert_eq!(merge.decide(|_| true, Decision::Second), second);
        let mut late = Merge::new(first.into(), second.into(), merged.into(), first.into());
        assert_eq!(late.decide(|_| true, Decision::Second), second);
    }

    #[test]
    fn reads_the_third_version_between_the_marks() {
        let merged = "<<<<<<< a\nb\n||||||| 123\n\n=======\nc\n>>>>>>> b\n";
        let mut merge = Merge::new("b\n".into(), "c\n".into(), merged.into(), merged.into());
        assert_eq!(merge.sections.len(), 1);
        assert_eq!(merge.decide(|_| true, Decision::First), "b\n");
    }

    #[test]
    fn keeps_a_last_line_without_an_end() {
        let merged = "a\n<<<<<<< a\nb\n=======\nc\n>>>>>>> b\n";
        let mut merge = Merge::new("a\nb".into(), "a\nc".into(), merged.into(), merged.into());
        assert_eq!(merge.decide(|_| true, Decision::First), "a\nb");
        assert_eq!(merge.decide(|_| true, Decision::FirstThenSecond), "a\nb\nc");
    }

    #[test]
    fn notices_marks() {
        assert!(has_marks(MERGED));
        assert!(!has_marks("std::cout << a;\n// =======\n<<<<<<<<<<\n"));
    }

    /// Any order of decisions gives the text that they mean.
    #[test]
    fn works_for_every_mixture() {
        let mut seed = 7_u32;
        let mut random = move |below: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % below
        };
        for _ in 0..300 {
            let (mut first, mut second, mut merged) = (String::new(), String::new(), String::new());
            let mut parts = Vec::new();
            for _ in 0..random(6) + 1 {
                let mut some = |least: u32| {
                    let count = random(3) + least;
                    let lines = (0..count).map(|_| format!("{}\n", random(3)));
                    lines.collect::<String>()
                };
                let (one, other, same) = (some(0), some(0), some(1));
                first += &(one.clone() + &same);
                second += &(other.clone() + &same);
                merged += &format!("<<<<<<< a\n{one}=======\n{other}>>>>>>> b\n{same}");
                parts.push((one, other, same));
            }
            let mut merge = Merge::new(first, second, merged.clone(), merged);
            let mut meant = vec![Decision::Open; parts.len()];
            let conflicts = merge.sections.iter().enumerate();
            let conflicts = conflicts.filter(|(_, it)| it.origin == Origin::Conflict);
            let conflicts: Vec<_> = conflicts.map(|(index, _)| index).collect();
            assert_eq!(conflicts.len(), parts.len());
            for _ in 0..8 {
                let which = random(parts.len() as u32) as usize;
                let decision = Decision::KNOWN[random(6) as usize];
                merge.decide(|index| index == conflicts[which], decision);
                meant[which] = decision;
                let text = parts.iter().zip(&meant).map(|((one, other, same), it)| {
                    let own = match it {
                        Decision::Open => {
                            format!("<<<<<<< a\n{one}=======\n{other}>>>>>>> b\n")
                        }
                        Decision::First => one.clone(),
                        Decision::Second => other.clone(),
                        Decision::FirstThenSecond => format!("{one}{other}"),
                        Decision::SecondThenFirst => format!("{other}{one}"),
                        Decision::Nothing | Decision::Own => String::new(),
                    };
                    own + same
                });
                assert_eq!(merge.now, text.collect::<String>());
            }
            // Whatever happened before, one side everywhere is exactly this side.
            assert_eq!(merge.decide(|_| true, Decision::First), merge.first);
            assert_eq!(merge.decide(|_| true, Decision::Second), merge.second);
        }
    }
}
