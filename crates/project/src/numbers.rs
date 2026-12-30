//! Counts the lines of a project: code, comments and empty ones.

use std::path::{Path, PathBuf};

use clover_toolchain::language::{self, Language};

use crate::todos::Comments;

/// In the order in which they are shown when they have as many lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    C,
    Cpp,
    Headers,
    Notebooks,
    /// Files for CMake, Make and Meson.
    Builds,
}

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        match language::of_source(path) {
            Some(Language::C) => return Some(Self::C),
            Some(Language::Cpp) => return Some(Self::Cpp),
            None => {}
        }
        if language::is_header(path) {
            return Some(Self::Headers);
        }
        Comments::of(path).map(|_| Self::Builds)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    pub code: usize,
    /// Lines with nothing but a comment.
    pub comments: usize,
    pub empty: usize,
}

impl Lines {
    /// Without comments of its own, a text is only for people, such as the notes between
    /// cells, and counts as one.
    pub fn of(text: &str, comments: Option<Comments>) -> Self {
        let mut ranges = comments
            .map(|comments| comments.ranges(text))
            .unwrap_or_default()
            .into_iter()
            .peekable();
        let mut lines = Self::default();
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let end = start + line.len();
            // What is on the line outside of comments.
            let mut at = start;
            let (mut has_code, mut has_comment) = (false, false);
            while let Some(range) = ranges.peek().filter(|range| range.start < end) {
                has_comment = true;
                has_code |= !text[at..range.start.max(at)].trim().is_empty();
                at = range.end.clamp(at, end);
                if range.end > end {
                    break;
                }
                ranges.next();
            }
            has_code |= !text[at..end].trim().is_empty();
            if has_code && comments.is_some() {
                lines.code += 1;
            } else if (has_comment || comments.is_none()) && !line.trim().is_empty() {
                lines.comments += 1;
            } else {
                lines.empty += 1;
            }
            start = end;
        }
        lines
    }

    pub fn all(self) -> usize {
        self.code + self.comments + self.empty
    }

    pub fn add(&mut self, other: Self) {
        self.code += other.code;
        self.comments += other.comments;
        self.empty += other.empty;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    pub files: usize,
    pub lines: Lines,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbers {
    /// Those with the most lines first.
    pub groups: Vec<Group>,
    /// Every file, the largest first.
    pub files: Vec<(PathBuf, Kind, Lines)>,
}

impl Numbers {
    pub fn of(mut files: Vec<(PathBuf, Kind, Lines)>) -> Self {
        files.sort_by(|a, b| b.2.all().cmp(&a.2.all()).then_with(|| a.0.cmp(&b.0)));
        let mut groups: Vec<Group> = Vec::new();
        for (_, kind, lines) in &files {
            let place = groups.iter().position(|group| group.kind == *kind);
            let place = place.unwrap_or_else(|| {
                groups.push(Group {
                    kind: *kind,
                    files: 0,
                    lines: Lines::default(),
                });
                groups.len() - 1
            });
            groups[place].files += 1;
            groups[place].lines.add(*lines);
        }
        groups.sort_by_key(|group| (std::cmp::Reverse(group.lines.all()), group.kind));
        Self { groups, files }
    }

    pub fn whole(&self) -> Lines {
        let mut whole = Lines::default();
        self.groups.iter().for_each(|group| whole.add(group.lines));
        whole
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(code: usize, comments: usize, empty: usize) -> Lines {
        Lines {
            code,
            comments,
            empty,
        }
    }

    #[test]
    fn counts_lines() {
        let count = |text: &str| Lines::of(text, Some(Comments::C));
        assert_eq!(count(""), lines(0, 0, 0));
        assert_eq!(count("int a;"), lines(1, 0, 0));
        assert_eq!(count("int a; // one\n\n  // two é\n"), lines(1, 1, 1));
        assert_eq!(
            count("/* a\n\n b */ int c;\n/* d */ /* e */\n"),
            lines(1, 2, 1)
        );
        assert_eq!(
            count("char *a = \"// no\";\r\n\r\n/*\r\n*/\r\n"),
            lines(1, 2, 1)
        );
        assert_eq!(count("/* never closed\nint a;"), lines(0, 2, 0));
        let make = Lines::of("# a\nall: b # c\n", Some(Comments::Hash));
        assert_eq!(make, lines(1, 1, 0));
        assert_eq!(Lines::of("# Title\n\nText", None), lines(0, 2, 1));
    }

    #[test]
    fn groups_files() {
        let file = |name: &str, kind, code| (PathBuf::from(name), kind, lines(code, 1, 0));
        let numbers = Numbers::of(vec![
            file("a.c", Kind::C, 3),
            file("b.h", Kind::Headers, 9),
            file("c.c", Kind::C, 4),
        ]);
        let names: Vec<_> = numbers.files.iter().map(|file| file.0.to_str()).collect();
        assert_eq!(names, [Some("b.h"), Some("c.c"), Some("a.c")]);
        assert_eq!(numbers.groups[0].kind, Kind::Headers);
        assert_eq!(
            (numbers.groups[1].files, numbers.groups[1].lines),
            (2, lines(7, 2, 0))
        );
        assert_eq!(numbers.whole(), lines(16, 3, 0));
    }

    #[test]
    fn knows_kinds() {
        let kind = |name: &str| Kind::of(Path::new(name));
        assert_eq!(kind("a.c"), Some(Kind::C));
        assert_eq!(kind("a.cpp"), Some(Kind::Cpp));
        assert_eq!(kind("a.hpp"), Some(Kind::Headers));
        assert_eq!(kind("CMakeLists.txt"), Some(Kind::Builds));
        assert_eq!(kind("README.md"), None);
        assert_eq!(kind("a.png"), None);
    }
}
