//! Which files are selected. One of them is where the keyboard is.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Picked {
    /// Where the keyboard is, and what a command for one file is about.
    lead: Option<PathBuf>,
    /// Where a selection with Shift starts.
    anchor: Option<PathBuf>,
    all: HashSet<PathBuf>,
}

impl Picked {
    pub fn lead(&self) -> Option<&PathBuf> {
        self.lead.as_ref()
    }

    pub fn has(&self, path: &Path) -> bool {
        self.all.contains(path)
    }

    pub fn count(&self) -> usize {
        self.all.len()
    }

    /// Selects this one and nothing else.
    pub fn only(&mut self, path: Option<PathBuf>) {
        self.all = path.iter().cloned().collect();
        self.anchor = path.clone();
        self.lead = path;
    }

    pub fn set(&mut self, paths: Vec<PathBuf>) {
        self.only(paths.last().cloned());
        self.all.extend(paths);
    }

    /// A click with Ctrl, or Cmd on a Mac.
    pub fn toggle(&mut self, path: &Path) {
        if self.all.remove(path) {
            if self.lead.as_deref() == Some(path) {
                self.lead = self.all.iter().next().cloned();
            }
        } else {
            self.all.insert(path.to_owned());
            self.lead = Some(path.to_owned());
        }
        self.anchor = Some(path.to_owned());
    }

    /// A click with Shift: everything from the last click without it to here. With
    /// `keep`, what was selected before stays.
    pub fn reach<'a>(
        &mut self,
        path: &Path,
        keep: bool,
        order: impl Iterator<Item = &'a PathBuf> + Clone,
    ) {
        let place = |path: &Path| order.clone().position(|it| it == path);
        let start = self.anchor.as_deref().and_then(place);
        let Some((start, end)) = start.zip(place(path)) else {
            return self.only(Some(path.to_owned()));
        };
        if !keep {
            self.all.clear();
        }
        let (first, last) = (start.min(end), start.max(end));
        let between = order.clone().skip(first).take(last - first + 1);
        self.all.extend(between.cloned());
        self.lead = Some(path.to_owned());
    }

    /// In the order of the tree and without those inside of a selected folder, which go
    /// with it anyway.
    pub fn roots<'a>(&self, order: impl Iterator<Item = &'a PathBuf>) -> Vec<PathBuf> {
        let is_root = |path: &&PathBuf| {
            self.has(path) && !path.ancestors().skip(1).any(|folder| self.has(folder))
        };
        order.filter(is_root).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn tree() -> Vec<PathBuf> {
        ["a", "a/1", "a/2", "b", "c"].map(PathBuf::from).to_vec()
    }

    #[test]
    fn shift_selects_everything_between() {
        let order = tree();
        let mut picked = Picked::default();
        picked.only(Some("b".into()));
        picked.reach(Path::new("a/1"), false, order.iter());
        assert_eq!(picked.count(), 3);
        // It turns around where it started.
        picked.reach(Path::new("c"), false, order.iter());
        assert_eq!(picked.roots(order.iter()), ["b", "c"].map(PathBuf::from));
        assert_eq!(picked.lead(), Some(&"c".into()));
        // Without a start it is like any other click.
        let mut picked = Picked::default();
        picked.reach(Path::new("c"), false, order.iter());
        assert_eq!(picked.count(), 1);
    }

    #[test]
    fn single_ones_can_be_added_and_taken_away() {
        let order = tree();
        let mut picked = Picked::default();
        picked.only(Some("a/2".into()));
        picked.toggle(Path::new("c"));
        picked.toggle(Path::new("a/2"));
        assert_eq!(picked.roots(order.iter()), ["c"].map(PathBuf::from));
        picked.toggle(Path::new("c"));
        assert_eq!((picked.count(), picked.lead()), (0, None));
    }

    #[test]
    fn a_folder_takes_what_is_in_it_along() {
        let order = tree();
        let mut picked = Picked::default();
        picked.set(order.clone());
        assert_eq!(
            picked.roots(order.iter()),
            ["a", "b", "c"].map(PathBuf::from)
        );
    }
}
