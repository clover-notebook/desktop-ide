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

/// Removes the lines. The cursor stays in its column of the line that follows.
pub fn delete_lines(source: &str, selection: Range<usize>) -> Edit {
    let lines = lines_of(source, &selection);
    let (range, next) = if lines.end < source.len() {
        (lines.start..lines.end + 1, lines.end + 1)
    } else {
        // The last line takes the line break before it along.
        let start = lines.start.saturating_sub(1);
        let before = source[..start].rfind('\n').map_or(0, |at| at + 1);
        (start..lines.end, before)
    };
    let line = source[selection.end..].len();
    let own = source[..source.len() - line].rsplit('\n').next();
    let column = own.unwrap_or("").chars().count();
    let next_line = source[next..].split('\n').next().unwrap_or("");
    let ahead: usize = next_line.chars().take(column).map(char::len_utf8).sum();
    let at = if next >= range.end { range.start } else { next } + ahead;
    let at = at.min(source.len() - range.len());
    Edit {
        range,
        text: String::new(),
        selection: at..at,
    }
}

/// Makes one line of the selected ones, or of this one and the next.
pub fn join_lines(source: &str, selection: Range<usize>) -> Option<Edit> {
    let mut range = lines_of(source, &selection);
    if !source[range.clone()].contains('\n') {
        let rest = source[range.end..].strip_prefix('\n')?;
        range.end += 1 + rest.find('\n').unwrap_or(rest.len());
    }
    let mut text = String::new();
    let mut at = range.start;
    for (index, line) in source[range.clone()].split('\n').enumerate() {
        if index == 0 {
            text += line.trim_end();
            continue;
        }
        let line = line.trim();
        at = range.start + text.len();
        let is_tight =
            text.is_empty() || text.ends_with(['(', '[']) || line.starts_with([')', ']', ',', ';']);
        if !line.is_empty() && !is_tight {
            text.push(' ');
        }
        text += line;
    }
    Some(Edit {
        range,
        text,
        selection: at..at,
    })
}

/// Puts the selected lines in order, or turns the order around if they are.
pub fn sort_lines(source: &str, selection: Range<usize>) -> Option<Edit> {
    let range = lines_of(source, &selection);
    let mut lines: Vec<&str> = source[range.clone()].split('\n').collect();
    if lines.len() < 2 {
        return None;
    }
    let key = |line: &&str| line.to_lowercase();
    if lines.is_sorted_by_key(key) {
        lines.reverse();
    } else {
        lines.sort_by_key(key);
    }
    Some(Edit {
        text: lines.join("\n"),
        selection: range.clone(),
        range,
    })
}

/// Large letters, or small ones if all are large already. Without a selection it is
/// the word at the cursor.
pub fn change_case(source: &str, selection: Range<usize>) -> Option<Edit> {
    let is_word = |letter: &char| letter.is_alphanumeric() || *letter == '_';
    let mut range = selection.clone();
    if range.is_empty() {
        let before = source[..range.start].chars().rev().take_while(is_word);
        let after = source[range.end..].chars().take_while(is_word);
        range.start -= before.map(char::len_utf8).sum::<usize>();
        range.end += after.map(char::len_utf8).sum::<usize>();
    }
    let old = &source[range.clone()];
    let large = old.to_uppercase();
    let text = if large == old {
        old.to_lowercase()
    } else {
        large
    };
    if text == old {
        return None;
    }
    let selection = if selection.is_empty() && text.len() == old.len() {
        selection
    } else {
        range.start..range.start + text.len()
    };
    Some(Edit {
        range,
        text,
        selection,
    })
}

/// Puts `/* */` around the selection or the line, or removes it.
pub fn block_comment(source: &str, selection: Range<usize>, signs: (&str, &str)) -> Edit {
    let mut range = selection;
    if range.is_empty() {
        range = lines_of(source, &range);
    }
    let old = &source[range.clone()];
    let text = old.trim();
    range.start += old.len() - old.trim_start().len();
    range.end = range.start + text.len();
    let bare = text.strip_prefix(signs.0);
    let bare = bare.and_then(|text| text.strip_suffix(signs.1));
    let text = match bare {
        Some(bare) => {
            let bare = bare.strip_prefix(' ').unwrap_or(bare);
            bare.strip_suffix(' ').unwrap_or(bare).to_owned()
        }
        None => format!("{} {text} {}", signs.0, signs.1),
    };
    Edit {
        selection: range.start..range.start + text.len(),
        range,
        text,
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
    fn deletes_joins_and_sorts() {
        let deleted = |source: &str, selection: Range<usize>| {
            let edit = delete_lines(source, selection);
            (apply(source, &edit), edit.selection.start)
        };
        assert_eq!(deleted("ab\né2\nc", 5..5), ("ab\nc".into(), 4));
        assert_eq!(deleted("ab\né2\nc", 1..5), ("c".into(), 1));
        assert_eq!(deleted("ab\né2", 6..6), ("ab".into(), 2));
        assert_eq!(deleted("ab", 1..1), (String::new(), 0));
        assert_eq!(deleted("", 0..0), (String::new(), 0));
        assert_eq!(deleted("a\n\nb", 2..2), ("a\nb".into(), 2));

        let edit = join_lines("f(\n    a,\n    b);\nc", 0..12).unwrap();
        assert_eq!(edit.text, "f(a, b);");
        let edit = join_lines("int é  \n  = 2;\nc", 0..0).unwrap();
        assert_eq!((edit.text.as_str(), edit.selection), ("int é = 2;", 6..6));
        assert_eq!(join_lines("a\nb", 3..3), None);

        let edit = sort_lines("b\nA\nc\n", 0..5).unwrap();
        assert_eq!(edit.text, "A\nb\nc");
        assert_eq!(sort_lines("A\nb\nc", 0..5).unwrap().text, "c\nb\nA");
        assert_eq!(sort_lines("b", 0..1), None);
    }

    #[test]
    fn changes_letters_and_comments() {
        let edit = change_case("int max_é;", 6..6).unwrap();
        assert_eq!((edit.text.as_str(), edit.selection), ("MAX_É", 6..6));
        assert_eq!(change_case("MAX", 0..3).unwrap().text, "max");
        assert_eq!(change_case("1 + 2", 2..2), None);

        let signs = ("/*", "*/");
        let edit = block_comment("  a = b;\n", 4..4, signs);
        assert_eq!((edit.range, &*edit.text), (2..8, "/* a = b; */"));
        assert_eq!(block_comment("/* a */", 0..7, signs).text, "a");
        assert_eq!(block_comment("(a) + b", 0..4, signs).text, "/* (a) */");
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
