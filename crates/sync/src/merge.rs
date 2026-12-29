//! What has to happen with each file. Nothing is ever dropped: a changed file wins over
//! a deleted one, and when both sides changed a file, both versions stay.

use std::collections::{BTreeMap, BTreeSet};

use crate::folder::Found;
use crate::state::Known;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Both sides are the same, or gone.
    Settle,
    /// Take GitHub's version.
    Receive,
    /// Deleted on another computer, and not touched here.
    Remove,
    /// Put GitHub's version beside the one here.
    KeepBoth,
    /// Changed, new or deleted only here, or changed here and deleted there.
    Send,
}

/// `there` are the names in Git of the files in the repository.
pub fn plan(
    here: &BTreeMap<String, Found>,
    known: &BTreeMap<String, Known>,
    there: &BTreeMap<String, String>,
) -> BTreeMap<String, Step> {
    let paths: BTreeSet<&String> = here
        .keys()
        .chain(known.keys())
        .chain(there.keys())
        .collect();
    let decide = |path: &String| {
        let (mine, theirs) = (here.get(path).map(|it| &it.sha), there.get(path));
        let before = known.get(path);
        let is_mine_new = mine != before.map(|it| &it.here);
        let is_theirs_new = theirs != before.map(|it| &it.there);
        match (mine, theirs) {
            (None, None) => Some(Step::Settle),
            _ if !is_mine_new && !is_theirs_new => None,
            (Some(mine), Some(theirs)) if mine == theirs => Some(Step::Settle),
            _ if !is_theirs_new => Some(Step::Send),
            (Some(_), None) if is_mine_new => Some(Step::Send),
            (_, None) => Some(Step::Remove),
            (Some(_), Some(_)) if is_mine_new => Some(Step::KeepBoth),
            _ => Some(Step::Receive),
        }
    };
    paths
        .into_iter()
        .filter_map(|path| Some((path.clone(), decide(path)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One letter for each version, a dot for none: here, known, there.
    fn step(words: &str) -> Option<Step> {
        let mut letters = words
            .chars()
            .map(|letter| (letter != '.').then(|| letter.to_string()));
        let path = || "a.c".to_owned();
        let mut next = || letters.next().unwrap();
        let here = next().map(|sha| {
            let can_start = false;
            (path(), Found { sha, can_start })
        });
        let known = next().map(|sha| {
            let (here, there) = (sha.clone(), sha);
            (path(), Known { here, there })
        });
        let there = next().map(|sha| (path(), sha));
        let mut steps = plan(
            &here.into_iter().collect(),
            &known.into_iter().collect(),
            &there.into_iter().collect(),
        );
        steps.remove("a.c")
    }

    #[test]
    fn decides_every_case() {
        for (words, expected) in [
            ("aaa", None),
            ("a..", Some(Step::Send)),
            ("..a", Some(Step::Receive)),
            ("a.a", Some(Step::Settle)),
            ("a.b", Some(Step::KeepBoth)),
            ("baa", Some(Step::Send)),
            ("aab", Some(Step::Receive)),
            ("bab", Some(Step::Settle)),
            ("bac", Some(Step::KeepBoth)),
            (".aa", Some(Step::Send)),
            ("aa.", Some(Step::Remove)),
            (".a.", Some(Step::Settle)),
            // One side changed what the other deleted.
            ("ba.", Some(Step::Send)),
            (".ab", Some(Step::Receive)),
        ] {
            assert_eq!(step(words), expected, "{words}");
        }
    }

    #[test]
    fn a_notebook_in_another_form_is_no_change() {
        let path = || "notes.ccnb".to_owned();
        let found = Found {
            sha: "ours".into(),
            can_start: false,
        };
        let known = Known {
            here: "ours".into(),
            there: "theirs".into(),
        };
        let steps = plan(
            &BTreeMap::from([(path(), found)]),
            &BTreeMap::from([(path(), known)]),
            &BTreeMap::from([(path(), "theirs".to_owned())]),
        );
        assert!(steps.is_empty());
    }
}
