//! A name for a value.

use super::extract::{is_changed, type_there, value};
use super::tree::Tree;
use super::{Edit, Place, Refusal, because, indent_at, line_start, types};
use clover_words::t;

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
    for above in tree.around(part).skip(1) {
        match tree.kind(above) {
            "Compound" => {
                line = Some(below);
                break;
            }
            "For" | "While" | "Do" | "CXXForRange" => {
                return match is_condition(tree, above, below) {
                    true => because(t(
                        "The loop needs this value again each time, so one variable above it isn't the same.",
                    )),
                    false => because(t(
                        "Put braces around the line first, so that there is room for a variable.",
                    )),
                };
            }
            "If" | "Switch" if !is_condition(tree, above, below) => {
                return because(t(
                    "Put braces around the line first, so that there is room for a variable.",
                ));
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
    let is_whole_line = line == Some(part);
    if is_whole_line {
        let end = text[range.end..].starts_with(';').then_some(range.end + 1);
        return Ok(vec![(at..end.unwrap_or(range.end), declared)]);
    }
    Ok(vec![
        (at..at, format!("{declared}{gap}")),
        (range, name.to_owned()),
    ])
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
