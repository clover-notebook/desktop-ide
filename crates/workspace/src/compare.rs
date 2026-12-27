//! What changed between two texts, line by line.

use std::ops::Range;
use std::time::Duration;

use similar::{ChangeTag, DiffTag, TextDiff};

/// Two long texts with little in common take very long to compare well. After
/// this, the comparison is still right but shows more lines than needed.
const PATIENCE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub added: usize,
    pub removed: usize,
}

/// How many lines the second text has more, and how many it lacks.
pub fn count(before: &str, after: &str) -> Change {
    let (before, after) = (lines(before), lines(after));
    let mut change = Change::default();
    for line in compare(&before, &after).iter_all_changes() {
        match line.tag() {
            ChangeTag::Insert => change.added += 1,
            ChangeTag::Delete => change.removed += 1,
            ChangeTag::Equal => {}
        }
    }
    change
}

/// The changes in the form that Git uses, with all lines that stay the same.
/// Nothing for equal texts.
pub fn patch(before: &str, after: &str) -> Option<String> {
    if before == after {
        return None;
    }
    let (before, after) = (lines(before), lines(after));
    let patch = compare(&before, &after)
        .unified_diff()
        .context_radius(before.len().max(after.len()))
        .header("a/file", "b/file")
        .to_string();
    Some(patch)
}

/// Lines that differ in one place. Both ranges count from 0, and one of them is
/// empty where lines are only new or only gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub before: Range<usize>,
    pub after: Range<usize>,
}

/// Every place where two texts differ, from the top.
pub fn parts(before: &str, after: &str) -> Vec<Part> {
    let (before, after) = (lines(before), lines(after));
    let mut parts: Vec<Part> = Vec::new();
    for change in compare(&before, &after).ops() {
        let (tag, before, after) = change.as_tag_tuple();
        if tag == DiffTag::Equal {
            continue;
        }
        match parts.last_mut() {
            Some(last) if last.before.end == before.start && last.after.end == after.start => {
                last.before.end = before.end;
                last.after.end = after.end;
            }
            _ => parts.push(Part { before, after }),
        }
    }
    parts
}

/// The first text with only some of the changes that lead to the second.
pub fn with_parts(before: &str, after: &str, wanted: impl Fn(&Part) -> bool) -> String {
    let parts = parts(before, after);
    let (before, after) = (lines(before), lines(after));
    let mut text = String::new();
    let mut at = 0;
    for part in parts.iter().filter(|part| wanted(part)) {
        text.extend(before[at..part.before.start].iter().copied());
        text.extend(after[part.after.clone()].iter().copied());
        at = part.before.end;
    }
    text.extend(before[at..].iter().copied());
    text
}

/// Whether two ranges of lines in the same text are about the same place. An empty
/// one is between two lines and belongs to both.
pub fn meet(one: &Range<usize>, other: &Range<usize>) -> bool {
    if one.is_empty() || other.is_empty() {
        one.start <= other.end && other.start <= one.end
    } else {
        one.start < other.end && other.start < one.end
    }
}

/// `similar` would also end a line at a single `\r`, which patches can't express.
fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

fn compare<'a>(before: &'a [&'a str], after: &'a [&'a str]) -> TextDiff<'a, 'a, 'a, str> {
    TextDiff::configure()
        .newline_terminated(true)
        .timeout(PATIENCE)
        .diff_slices(before, after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_lines() {
        let change = |added, removed| Change { added, removed };
        assert_eq!(count("a\nb\nc\n", "a\nB\nc\nd\n"), change(2, 1));
        assert_eq!(count("a\n", "a\n"), change(0, 0));
        assert_eq!(count("", "a\nb"), change(2, 0));
        // Only the end of the last line is new.
        assert_eq!(count("a", "a\n"), change(1, 1));
    }

    #[test]
    fn writes_patches() {
        assert_eq!(patch("a\n", "a\n"), None);
        assert_eq!(
            patch("a\nb\nc\n", "a\nB\nc").unwrap(),
            "--- a/file\n+++ b/file\n@@ -1,3 +1,3 @@\n a\n-b\n-c\n+B\n+c\n\\ No newline at end of file\n"
        );
        assert_eq!(
            patch("a\rb\n", "a\rc\n").unwrap(),
            "--- a/file\n+++ b/file\n@@ -1 +1 @@\n-a\rb\n+a\rc\n"
        );
    }

    #[test]
    fn finds_the_places_that_differ() {
        let part = |before, after| Part { before, after };
        assert_eq!(parts("a\n", "a\n"), []);
        assert_eq!(
            parts("a\nb\nc\nd\ne\n", "new\na\nB\nB2\nc\nd"),
            [part(0..0, 0..1), part(1..2, 2..4), part(3..5, 5..6)]
        );
        // The last line only lost its end.
        assert_eq!(parts("a\nb\n", "a\nb"), [part(1..2, 1..2)]);
        assert_eq!(parts("", "a\n"), [part(0..0, 0..1)]);
    }

    #[test]
    fn takes_some_of_the_changes() {
        let (before, after) = ("a\nb\nc\nd\ne", "new\na\nB\nc\ne\nf\n");
        assert_eq!(with_parts(before, after, |_| false), before);
        assert_eq!(with_parts(before, after, |_| true), after);
        let one = |line| with_parts(before, after, |part| part.after.start == line);
        assert_eq!(one(0), "new\na\nb\nc\nd\ne");
        assert_eq!(one(2), "a\nB\nc\nd\ne");
        assert_eq!(one(4), "a\nb\nc\ne\nf\n");
    }

    #[test]
    fn knows_what_is_in_the_same_place() {
        assert!(meet(&(2..4), &(3..9)));
        assert!(!meet(&(2..4), &(4..9)));
        assert!(meet(&(4..4), &(4..9)));
        assert!(meet(&(2..4), &(4..4)));
        assert!(!meet(&(2..4), &(5..5)));
    }

    #[test]
    fn does_not_take_forever() {
        let text = |step: usize| -> String {
            (0..30_000)
                .map(|line| format!("{}\n", line * step % 7919))
                .collect()
        };
        let start = std::time::Instant::now();
        let change = count(&text(3), &text(5));
        assert_eq!(change.added, change.removed);
        assert!(start.elapsed() < Duration::from_secs(20));
    }
}
