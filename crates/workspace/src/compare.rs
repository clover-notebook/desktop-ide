//! What changed between two texts, line by line.

use std::time::Duration;

use similar::{ChangeTag, TextDiff};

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
