// Made for Clover Notebook, under the MIT license. See vendor/README.md: several people can
// write in one text, and undo only takes back what this person did.

use super::auto_close::AutoClosedPairs;
use super::change::Change;
use super::cursor::CursorSelection;

/// A replacement by someone else, where the text is as undoing or redoing has left it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Other {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) len: usize,
}

impl Other {
    fn is_nothing(self) -> bool {
        self.start == self.end && self.len == 0
    }

    /// Where an offset is after this. One right at an insertion stays before it.
    pub(super) fn moved(self, offset: usize) -> usize {
        if offset <= self.start {
            offset
        } else if offset >= self.end {
            offset - (self.end - self.start) + self.len
        } else {
            self.start
        }
    }

    pub(super) fn move_selection(self, selection: &mut CursorSelection) {
        selection.start = self.moved(selection.start);
        selection.end = self.moved(selection.end);
        if selection.is_empty() {
            selection.reversed = false;
        }
        selection.column_anchor = None;
    }

    pub(super) fn adjust_pairs(self, pairs: &mut Option<AutoClosedPairs>) {
        if let Some(pairs) = pairs {
            pairs.adjust(&(self.start..self.end), self.len);
        }
    }

    pub(super) fn move_selections(self, selections: &mut Option<Vec<CursorSelection>>) {
        for selection in selections.iter_mut().flatten() {
            self.move_selection(selection);
        }
    }
}

/// One step of undoing or redoing: at `at`, `now` becomes `then`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    at: usize,
    now: String,
    then: String,
}

/// The same step after what someone else did, and what they did as it is after the step.
/// The step can fall apart in two when they wrote in the middle of it. Text of this person
/// that someone else deleted already is no part of it anymore.
fn rebase(step: Step, other: Other) -> (Vec<Step>, Other) {
    let Step { at, now, then } = step;
    let (end, len) = (at + now.len(), other.len);
    let behind = |offset: usize| offset - now.len() + then.len();
    if other.end <= at {
        let at = at - (other.end - other.start) + len;
        return (vec![Step { at, now, then }], other);
    }
    if other.start >= end {
        let after = Other {
            start: behind(other.start),
            end: behind(other.end),
            len,
        };
        return (vec![Step { at, now, then }], after);
    }
    let left = now[..other.start.saturating_sub(at)].to_owned();
    let right = now[other.end.min(end) - at..].to_owned();
    match (other.start < at, other.end > end) {
        // All around it is gone, so there is nothing to go back to.
        (true, true) => {
            let after = Other {
                end: behind(other.end),
                ..other
            };
            (Vec::new(), after)
        }
        (true, false) => {
            let step = Step {
                at: other.start + len,
                now: right,
                then,
            };
            (vec![step], Other { end: at, ..other })
        }
        (false, true) => {
            let start = at + then.len();
            let after = Other {
                start,
                end: start + (other.end - end),
                len,
            };
            let step = Step {
                at,
                now: left,
                then,
            };
            (vec![step], after)
        }
        (false, false) => {
            let start = at + then.len();
            let after = Other {
                start,
                end: start,
                len,
            };
            let last = Step {
                at: at + left.len() + len,
                now: right,
                then: String::new(),
            };
            let first = Step {
                at,
                now: left,
                then,
            };
            (vec![last, first], after)
        }
    }
}

/// Rebases the changes of one entry. `undo` says that they are in the text now, so they go
/// back from the last to the first.
pub(super) fn rebase_changes(changes: &mut Vec<Change>, mut other: Other, undo: bool) -> Other {
    if other.is_nothing() {
        return other;
    }
    let mut steps = Vec::with_capacity(changes.len());
    let mut rebase_one = |change: Change| {
        let (now, then) = if undo {
            (change.new_text, change.old_text)
        } else {
            (change.old_text, change.new_text)
        };
        let at = change.old_range.start;
        let (rebased, after) = rebase(Step { at, now, then }, other);
        other = after;
        steps.extend(rebased.into_iter().filter(|step| step.now != step.then));
    };
    if undo {
        changes.drain(..).rev().for_each(&mut rebase_one);
    } else {
        changes.drain(..).for_each(&mut rebase_one);
    }
    changes.extend(steps.into_iter().map(|Step { at, now, then }| {
        let (old, new) = if undo { (then, now) } else { (now, then) };
        Change::new(at..at + old.len(), &old, at..at + new.len(), &new)
    }));
    if undo {
        changes.reverse();
    }
    other
}

#[cfg(test)]
mod tests {
    use super::super::undo_manager::{EditIntent, UndoManager};
    use super::*;

    /// A person whose text others change, too.
    struct Person {
        text: String,
        undo: UndoManager,
    }

    impl Person {
        fn new(text: &str) -> Self {
            Self {
                text: text.to_owned(),
                undo: UndoManager::new(),
            }
        }

        fn write(&mut self, start: usize, end: usize, new: &str) {
            let old = self.text[start..end].to_owned();
            self.text.replace_range(start..end, new);
            let change = Change::new(start..end, &old, start..start + new.len(), new);
            self.undo.record_transaction(change, EditIntent::Atomic);
        }

        fn hear(&mut self, start: usize, end: usize, new: &str) {
            self.text.replace_range(start..end, new);
            let len = new.len();
            self.undo.rebase(Other { start, end, len });
        }

        fn replay(&mut self, undo: bool) -> bool {
            let replay = if undo {
                self.undo.undo()
            } else {
                self.undo.redo()
            };
            let Some(replay) = replay else { return false };
            for change in replay.changes {
                let (range, now, then) = if undo {
                    (change.new_range, change.new_text, change.old_text)
                } else {
                    (change.old_range, change.old_text, change.new_text)
                };
                assert_eq!(self.text[range.start..range.end], now);
                self.text.replace_range(range.start..range.end, &then);
            }
            true
        }
    }

    #[test]
    fn undo_leaves_what_others_wrote() {
        let mut me = Person::new("one two");
        me.write(7, 7, " three");
        me.hear(0, 0, "zero ");
        // In the middle of my word.
        me.hear(15, 15, "[x]");
        assert_eq!(me.text, "zero one two th[x]ree");
        assert!(me.replay(true));
        assert_eq!(me.text, "zero one two[x]");
        assert!(!me.replay(true));
        // Both halves come back around it.
        assert!(me.replay(false));
        assert_eq!(me.text, "zero one two th[x]ree");
    }

    #[test]
    fn what_others_deleted_stays_deleted() {
        let mut me = Person::new("one two three");
        me.write(4, 7, "TWO");
        me.hear(5, 8, "");
        assert_eq!(me.text, "one Tthree");
        me.replay(true);
        assert_eq!(me.text, "one twothree");
        let mut me = Person::new("one two three");
        me.write(4, 7, "TWO");
        me.hear(0, 13, "new");
        assert!(!me.replay(true));
        assert_eq!(me.text, "new");
    }

    #[test]
    fn many_changes_of_both_fit_together() {
        let mut chance = 11_u32;
        let mut next = move |below: usize| {
            chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (chance >> 8) as usize % below.max(1)
        };
        for _ in 0..2000 {
            let mut me = Person::new("abcdefghij");
            for _ in 0..12 {
                let start = next(me.text.len() + 1);
                let end = start + next(4).min(me.text.len() - start);
                match next(6) {
                    0 | 1 => me.write(start, end, ["", "X", "XYZ"][next(3)]),
                    2..=3 => me.hear(start, end, ["", "1", "123"][next(3)]),
                    4 => drop(me.replay(true)),
                    _ => drop(me.replay(false)),
                }
            }
            let before = me.text.clone();
            let mut count = 0;
            while me.replay(true) {
                count += 1;
            }
            // Everything of this person is gone, and all comes back.
            assert!(!me.text.contains(['X', 'Y', 'Z']), "{}", me.text);
            for _ in 0..count {
                assert!(me.replay(false));
            }
            let letters = |text: &str| {
                let mut letters: Vec<char> = text.chars().collect();
                letters.sort_unstable();
                letters
            };
            if !me.replay(false) {
                assert_eq!(letters(&me.text), letters(&before));
            }
        }
    }
}
