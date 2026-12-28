//! Chapters: a Markdown cell with a heading can hide everything up to the next
//! heading that is as large.

use crate::file::Kind;

/// How large the first heading of a Markdown text is, from 1 to 6. A `#` inside a
/// block of code or a quote isn't a heading.
pub fn heading(source: &str) -> Option<usize> {
    let mut fence: Option<(char, usize)> = None;
    for line in source.lines() {
        let words = line.trim_start_matches(' ');
        if line.len() - words.len() > 3 || line.starts_with('\t') {
            continue;
        }
        let sign = words.chars().next().unwrap_or(' ');
        let count = words.chars().take_while(|&char| char == sign).count();
        match fence {
            Some((open, length)) => {
                if sign == open && count >= length && words[count..].trim().is_empty() {
                    fence = None;
                }
            }
            None if matches!(sign, '`' | '~') && count >= 3 => fence = Some((sign, count)),
            None if sign == '#' && count <= 6 => {
                let rest = &words[count..];
                if rest.is_empty() || rest.starts_with([' ', '\t']) {
                    return Some(count);
                }
            }
            None => {}
        }
    }
    None
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// For a cell that starts a chapter, the cells that belong to it.
    pub inside: usize,
    /// The closed chapters around it, by the place of their first cell. A cell with
    /// any isn't shown.
    pub hidden_by: Vec<usize>,
}

/// `cells` are the kind of each cell, its text and whether its chapter is closed.
pub fn places<'a>(cells: impl Iterator<Item = (Kind, &'a str, bool)>) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    let mut open: Vec<(usize, usize, bool)> = Vec::new();
    for (index, (kind, source, is_closed)) in cells.enumerate() {
        let level = match kind {
            Kind::Markdown => heading(source),
            _ => None,
        };
        if let Some(level) = level {
            while let Some(&(first, _, _)) = open.last().filter(|chapter| chapter.1 >= level) {
                places[first].inside = index - first - 1;
                open.pop();
            }
        }
        let hidden_by = open
            .iter()
            .filter(|chapter| chapter.2)
            .map(|chapter| chapter.0);
        places.push(Place {
            inside: 0,
            hidden_by: hidden_by.collect(),
        });
        if let Some(level) = level {
            open.push((index, level, is_closed));
        }
    }
    let count = places.len();
    for (first, _, _) in open {
        places[first].inside = count - first - 1;
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_headings() {
        assert_eq!(heading("text\n## Été\n# Other"), Some(2));
        assert_eq!(heading("```c\n# define\n```\n### After"), Some(3));
        assert_eq!(heading("> # quoted\n    # code\n#tag\n####### seven"), None);
        assert_eq!(heading("#"), Some(1));
    }

    #[test]
    fn chapters_end_at_a_heading_as_large() {
        use Kind::{Code, Markdown};
        let cells = [
            (Markdown, "# One", false),
            (Code, "# no heading", false),
            (Markdown, "## Inside", true),
            (Code, "", false),
            (Markdown, "plain", false),
            (Markdown, "# Two", true),
            (Code, "", false),
        ];
        let places = places(cells.into_iter());
        let inside: Vec<_> = places.iter().map(|place| place.inside).collect();
        assert_eq!(inside, [4, 0, 2, 0, 0, 1, 0]);
        let hidden: Vec<_> = places.iter().map(|place| place.hidden_by.clone()).collect();
        assert_eq!(hidden[3..], [vec![2], vec![2], vec![], vec![5]]);
        assert!(hidden[..3].iter().all(Vec::is_empty));
    }
}
