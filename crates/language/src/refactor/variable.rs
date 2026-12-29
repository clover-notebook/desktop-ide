//! A name for a value.

use std::ops::Range;

use super::extract::{is_changed, type_there, value};
use super::tree::Tree;
use super::{
    Edit, Place, Refusal, because, code_of, indent_at, is_brace_below, line_end, line_start, types,
};
use clover_words::{msg, t};

pub fn extract(place: &Place, tree: &Tree, name: &str) -> Result<Vec<Edit>, Refusal> {
    let text = place.text;
    let chosen = &text[place.selection.clone()];
    let start = place.selection.start + chosen.len() - chosen.trim_start().len();
    let range = start..start + chosen.trim().len();
    let Some(part) = value(tree, &range).filter(|_| !range.is_empty()) else {
        return because(t("Select one whole value first, such as “a + b”."));
    };
    let kind = type_there(tree, part)?;
    if kind == "void" || is_changed(tree, part) {
        return because(t("This has no value that a variable could keep."));
    }
    let mut below = part;
    let mut line = None;
    // The loop or choice whose only line this is.
    let mut lacks_braces = None;
    for above in tree.around(part).skip(1) {
        match tree.kind(above) {
            "Compound" => {
                line = Some(below);
                break;
            }
            "For" | "While" | "Do" | "CXXForRange" => {
                if is_condition(tree, above, below) {
                    return because(t(
                        "The loop needs this value again each time, so one variable above it isn't the same.",
                    ));
                }
                (line, lacks_braces) = (Some(below), Some(above));
                break;
            }
            "If" | "Switch" if !is_condition(tree, above, below) => {
                (line, lacks_braces) = (Some(below), Some(above));
                break;
            }
            "Case" | "Default" | "Label" => {
                return because(t(
                    "There is no room for a variable right after a label. Put braces there first.",
                ));
            }
            "Lambda" => return because(t("Values inside of a lambda can't be moved yet.")),
            "ConditionalOperator" | "BinaryOperator"
                if tree.is_fragile(part) && is_only_sometimes(tree, above, below) =>
            {
                return because(t(
                    "This value is only needed sometimes, and asking for it always could do harm.",
                ));
            }
            _ => {}
        }
        below = above;
    }
    let Some(range_of_line) = line.and_then(|line| tree.range(line)) else {
        return because(t("Only values inside of a function can get a variable."));
    };
    let is_new = |mention: &super::tree::Mention| {
        line.is_some_and(|line| tree.inside(line).contains(&mention.declaration))
    };
    if tree.mentions(tree.inside(part)).iter().any(is_new) {
        return because(t("This value needs something that the same line declares."));
    }
    let kind = if place.is_cpp { "auto" } else { kind };
    let declared = format!("{} = {};", types::declare(kind, name), &text[range.clone()]);
    let at = range_of_line.start;
    let is_first = text[line_start(text, at)..at].trim().is_empty();
    let gap = match is_first {
        true => format!("\n{}", indent_at(text, at)),
        false => " ".to_owned(),
    };
    let mut edits = match lacks_braces {
        Some(above) => braces(text, tree, above, &range_of_line)?,
        None => Vec::new(),
    };
    let is_whole_line = line == Some(part);
    if is_whole_line {
        let end = text[range.end..].starts_with(';').then_some(range.end + 1);
        edits.push((at..end.unwrap_or(range.end), declared));
    } else {
        edits.push((at..at, format!("{declared}{gap}")));
        edits.push((range, name.to_owned()));
    }
    edits.sort_by_key(|(range, _)| range.start);
    Ok(edits)
}

/// Braces around the only line of a loop or a choice, in the style of the function.
fn braces(
    text: &str,
    tree: &Tree,
    above: usize,
    line: &Range<usize>,
) -> Result<Vec<Edit>, Refusal> {
    let unclear = msg("Put braces around the line first, so that there is room for a variable.");
    let Some(start) = tree.range(above).map(|range| range.start) else {
        return because(t(unclear));
    };
    // clangd leaves the semicolon out of most lines.
    let rest = &text[line.end..];
    let spaces = rest.len() - rest.trim_start().len();
    let end = match rest[spaces..].starts_with(';') {
        true if !text[..line.end].ends_with(';') => line.end + spaces + 1,
        _ => line.end,
    };
    if !text[..end].ends_with([';', '}']) {
        return because(t(unclear));
    }
    let first = line_start(text, line.start);
    if first == 0 || !text[first..line.start].trim().is_empty() {
        return Ok(vec![
            (line.start..line.start, "{ ".to_owned()),
            (end..end, " }".to_owned()),
        ]);
    }

    let outer = indent_at(text, start);
    let is_below = is_brace_below(text, tree);
    let head = &text[line_start(text, first - 1)..first - 1];
    let is_plain = code_of(head) == head.trim() && !head.trim().is_empty();
    let is_beside = !is_below && is_plain && !head.trim_start().starts_with('#');
    let open = match is_beside {
        true => (
            first - 1 - (head.len() - head.trim_end().len())..first - 1,
            " {".to_owned(),
        ),
        false => (first..first, format!("{outer}{{\n")),
    };

    // A comment after the line stays with it.
    let next = line_end(text, end);
    let comment = text[end..next].trim();
    let is_last = comment.is_empty()
        || comment.starts_with("//")
        || comment.starts_with("/*") && comment.find("*/") == Some(comment.len() - 2);
    let close = if !is_last {
        (end..end, format!("\n{outer}}}"))
    } else if !text[..next].ends_with('\n') {
        (next..next, format!("\n{outer}}}"))
    } else {
        let word = match tree.kind(above) {
            "If" => "else",
            "Do" => "while",
            _ => "",
        };
        let follows = text[next..].trim_start_matches([' ', '\t']);
        match is_beside && !word.is_empty() && follows.starts_with(word) {
            true => (next..text.len() - follows.len(), format!("{outer}}} ")),
            false => (next..next, format!("{outer}}}\n")),
        }
    };
    Ok(vec![open, close])
}

/// Whether it is what a loop or a choice asks, and not what happens then.
fn is_condition(tree: &Tree, above: usize, below: usize) -> bool {
    let children = &tree[above].children;
    match tree.kind(above) {
        "Do" => children.last() == Some(&below),
        "If" | "While" | "Switch" => {
            let first = children.iter().find(|&&child| tree.is_expression(child));
            first == Some(&below) || !tree.is_expression(below) && children.first() == Some(&below)
        }
        _ => children.last() != Some(&below),
    }
}

/// The right side of `&&` and `||`, and both answers of `?`.
fn is_only_sometimes(tree: &Tree, above: usize, below: usize) -> bool {
    let is_first = tree[above].children.first() == Some(&below);
    let is_choice =
        tree.kind(above) == "ConditionalOperator" || matches!(tree.detail(above), "&&" | "||");
    is_choice && !is_first
}
