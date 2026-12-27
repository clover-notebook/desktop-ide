//! Edits of whole lines, as functions from text to text.

use std::ops::Range;

/// Replaces `range` with `text` and selects `selection` afterwards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

/// The whole lines that a selection touches, without the last line break. A
/// selection that ends at the start of a line doesn't include that line.
fn lines_of(source: &str, selection: &Range<usize>) -> Range<usize> {
    let mut last = selection.end;
    if last > selection.start && source[..last].ends_with('\n') {
        last -= 1;
    }
    let start = source[..selection.start].rfind('\n').map_or(0, |at| at + 1);
    let end = source[last..]
        .find('\n')
        .map_or(source.len(), |at| last + at);
    start..end
}

/// Comments the lines, or removes the comments if all of them have one.
pub fn toggle_comment(source: &str, selection: Range<usize>, sign: &str) -> Edit {
    let range = lines_of(source, &selection);
    let lines: Vec<&str> = source[range.clone()].split('\n').collect();
    let used = || lines.iter().filter(|line| !line.trim().is_empty());
    let commented = used().count() > 0 && used().all(|line| line.trim_start().starts_with(sign));
    let indent = |line: &str| line.len() - line.trim_start().len();
    let depth = used().map(|line| indent(line)).min().unwrap_or(0);
    let alone = lines.len() == 1;
    // Where the ends of the selection move to, line by line.
    let mut at = range.start;
    let (mut from, mut to) = (selection.start as isize, selection.end as isize);
    let mut changed = Vec::new();
    for line in &lines {
        let (place, removed, added) = if line.trim().is_empty() && !alone {
            (0, 0, "")
        } else if commented {
            let place = indent(line);
            let after = &line[place + sign.len()..];
            (place, sign.len() + usize::from(after.starts_with(' ')), "")
        } else {
            (depth, 0, sign)
        };
        let added = if added.is_empty() {
            String::new()
        } else {
            format!("{added} ")
        };
        let change = added.len() as isize - removed as isize;
        for (end, original) in [(&mut from, selection.start), (&mut to, selection.end)] {
            if original >= at + place + removed {
                *end += change;
            } else if original > at + place {
                *end -= (original - at - place) as isize;
            }
        }
        changed.push(format!(
            "{}{added}{}",
            &line[..place],
            &line[place + removed..]
        ));
        at += line.len() + 1;
    }
    Edit {
        range,
        text: changed.join("\n"),
        selection: from as usize..to as usize,
    }
}

/// Writes the lines a second time below, and moves there.
pub fn duplicate(source: &str, selection: Range<usize>) -> Edit {
    let range = lines_of(source, &selection);
    let text = &source[range.clone()];
    let moved = text.len() + 1;
    Edit {
        text: format!("{text}\n{text}"),
        range,
        selection: selection.start + moved..selection.end + moved,
    }
}

/// Exchanges the lines with the one above or below. `None` at the edge.
pub fn move_lines(source: &str, selection: Range<usize>, down: bool) -> Option<Edit> {
    let range = lines_of(source, &selection);
    let text = &source[range.clone()];
    if down {
        let rest = source[range.end..].strip_prefix('\n')?;
        let below = rest.split('\n').next()?;
        let moved = below.len() + 1;
        Some(Edit {
            range: range.start..range.end + moved,
            text: format!("{below}\n{text}"),
            selection: selection.start + moved..(selection.end + moved).min(source.len()),
        })
    } else {
        let before = source[..range.start].strip_suffix('\n')?;
        let above = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
        let moved = above.len() + 1;
        Some(Edit {
            range: range.start - moved..range.end,
            text: format!("{text}\n{above}"),
            selection: selection.start - moved..selection.end - moved,
        })
    }
}

/// What saving on request changes, if the settings ask for it.
pub fn tidy(source: &str, trim_spaces: bool, final_line: bool) -> String {
    let mut text = if trim_spaces {
        source
            .split('\n')
            .map(|line| line.trim_end_matches([' ', '\t']))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        source.to_owned()
    };
    if final_line && !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// How a file indents: a tab, or a number of spaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indentation {
    Tabs,
    Spaces(usize),
}

/// Finds it from the first lines that are indented. `None` if there are none, or if
/// they don't agree.
pub fn indentation(source: &str) -> Option<Indentation> {
    let mut widths = [0usize; 9];
    let (mut tabs, mut before) = (0, 0);
    for line in source.lines().take(2000) {
        if line.starts_with('\t') {
            tabs += 1;
        }
        let width = line.len() - line.trim_start_matches(' ').len();
        let text = &line[width..];
        // Lines of a comment block are one space off.
        if text.is_empty() || text.starts_with('*') || text.starts_with('\t') {
            continue;
        }
        if (2..=8).contains(&width.saturating_sub(before)) {
            widths[width - before] += 1;
        }
        before = width;
    }
    let votes = tabs + widths.iter().sum::<usize>();
    let agree = |count: usize| count * 2 > votes;
    if agree(tabs) {
        return Some(Indentation::Tabs);
    }
    // Nobody indents by 6 on purpose.
    [2, 3, 4, 8]
        .into_iter()
        .find(|width| agree(widths[*width]))
        .map(Indentation::Spaces)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn apply(source: &str, edit: &Edit) -> String {
        let mut text = source.to_owned();
        text.replace_range(edit.range.clone(), &edit.text);
        assert!(text.is_char_boundary(edit.selection.start));
        assert!(text.is_char_boundary(edit.selection.end));
        text
    }

    #[test]
    fn an_untidy_file_has_no_indentation() {
        let untidy = "f() {\n      a;\n}\ng() {\n    b;\n}\nh() {\n  c;\n}\n";
        assert_eq!(indentation(untidy), None);
        assert_eq!(indentation("f() {\n      a;\n}\n"), None);
        assert_eq!(
            indentation("f() {\n  a;\n  b(1,\n      2);\n  if (c) {\n    d;\n  }\n}\n"),
            Some(Indentation::Spaces(2))
        );
    }

    #[test]
    fn comments_and_back() {
        let source = "int é;\n\n    if (x)\n        y();\nz";
        let selection = 3..source.len() - 2;
        let edit = toggle_comment(source, selection, "//");
        let commented = apply(source, &edit);
        assert_eq!(commented, "// int é;\n\n//     if (x)\n//         y();\nz");
        let back = toggle_comment(&commented, edit.selection, "//");
        assert_eq!(apply(&commented, &back), source);
        assert_eq!(back.selection, 3..source.len() - 2);

        let edit = toggle_comment("    call();", 6..6, "#");
        assert_eq!(edit.text, "    # call();");
        assert_eq!(edit.selection, 8..8);
        let edit = toggle_comment("//x", 1..1, "//");
        assert_eq!((edit.text.as_str(), edit.selection), ("x", 0..0));
    }

    #[test]
    fn duplicates_and_moves() {
        let source = "a\nbé\nc";
        let edit = duplicate(source, 3..3);
        assert_eq!(apply(source, &edit), "a\nbé\nbé\nc");
        assert_eq!(edit.selection, 7..7);
        let down = move_lines(source, 2..2, true).unwrap();
        assert_eq!(apply(source, &down), "a\nc\nbé");
        assert_eq!(down.selection, 4..4);
        let up = move_lines(source, 2..5, false).unwrap();
        assert_eq!(apply(source, &up), "bé\na\nc");
        assert_eq!(up.selection, 0..3);
        assert_eq!(move_lines(source, 0..0, false), None);
        assert_eq!(move_lines(source, 6..6, true), None);
        // A selection up to the start of the next line is still one line.
        let edit = duplicate(source, 0..2);
        assert_eq!(apply(source, &edit), "a\na\nbé\nc");
    }

    #[test]
    fn tidies_and_finds_the_indentation() {
        assert_eq!(tidy("a  \n\tb\t", true, true), "a\n\tb\n");
        assert_eq!(tidy("a  ", false, false), "a  ");
        assert_eq!(tidy("", true, true), "");
        assert_eq!(
            indentation("a\n  b\n    c\nd"),
            Some(Indentation::Spaces(2))
        );
        assert_eq!(
            indentation("a\n    b\n        c"),
            Some(Indentation::Spaces(4))
        );
        assert_eq!(indentation("a\n\tb\n\t\tc"), Some(Indentation::Tabs));
        assert_eq!(indentation("a\nb"), None);
    }
}
