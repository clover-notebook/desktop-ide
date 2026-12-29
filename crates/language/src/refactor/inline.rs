//! A value in place of the variable that has it.

use super::tree::{Tree, Use};
use super::{Edit, Place, Refusal, because, line_start, types};
use clover_words::t;

pub fn variable(place: &Place, tree: &Tree) -> Result<Vec<Edit>, Refusal> {
    let text = place.text;
    let at = place.selection.start;
    let is_here = |part: usize| {
        tree.range(part)
            .is_some_and(|range| range.start <= at && at <= range.end)
    };
    let all = tree.mentions(0..tree.len());
    let named = all.iter().rev().find(|mention| is_here(mention.part));
    let declared = (0..tree.len())
        .filter(|&part| tree.kind(part) == "Var" && is_here(part))
        .find(|&part| {
            // The cursor has to be on its name and not in its value.
            let range = tree.range(part).unwrap_or_default();
            let name = tree.detail(part);
            let before = &text[range.start..(at + name.len()).min(range.end)];
            before.rfind(name).is_some_and(|start| {
                range.start + start <= at && at <= range.start + start + name.len()
            })
        });
    let variable = named.map(|mention| mention.declaration).or(declared);
    let Some(variable) = variable.filter(|&part| tree.kind(part) == "Var") else {
        return because(t("Put the cursor on a variable of this function first."));
    };
    let name = tree.detail(variable);
    let uses: Vec<usize> = all
        .iter()
        .filter(|mention| mention.declaration == variable)
        .map(|mention| mention.part)
        .collect();
    let value = tree[variable].children.last().copied();
    let Some(value) = value.filter(|&part| tree.is_expression(part)) else {
        return because(t!(
            "“{name}” gets its value later and not where it is declared.",
            name
        ));
    };
    let kind = types::first(tree.arcana(variable)).unwrap_or_default();
    let is_whole = !matches!(
        plain(tree, value).0,
        "InitList" | "CXXConstruct" | "ParenListInit"
    );
    if types::is_array(kind) || kind.ends_with('&') || !is_whole {
        return because(t!("The value of “{name}” can't stand anywhere else.", name));
    }
    if tree.arcana(variable).contains("' static") {
        return because(t!(
            "“{name}” is static, so it keeps its value for the next call.",
            name
        ));
    }
    if uses.is_empty() {
        return because(t!("“{name}” is never used.", name));
    }
    if uses.iter().any(|&part| tree.use_of(part) == Use::Write) {
        return because(t!(
            "“{name}” changes later, so it isn't always this value.",
            name
        ));
    }
    let line = tree[variable].parent.filter(|&line| {
        tree.kind(line) == "Decl"
            && tree[line].children.len() == 1
            && tree[line]
                .parent
                .is_some_and(|above| tree.kind(above) == "Compound")
    });
    let Some(line) = line else {
        return because(t!(
            "“{name}” is declared together with something else.",
            name
        ));
    };
    check_moment(tree, line, value, &uses, name)?;

    let mut edits = vec![(
        whole_line(text, tree.range(line).unwrap_or_default()),
        String::new(),
    )];
    let written = tree.written(value);
    for part in uses {
        if tree.written(part) != name {
            return because(t!(
                "A macro uses “{name}”, so its value can't stand there.",
                name
            ));
        }
        let new = fitting(place, tree, value, part, written, kind);
        edits.push((tree.range(part).unwrap_or_default(), new));
    }
    Ok(edits)
}

/// The value may only be asked for later if it is still the same then.
fn check_moment(
    tree: &Tree,
    line: usize,
    value: usize,
    uses: &[usize],
    name: &str,
) -> Result<(), Refusal> {
    let last = uses.iter().max().copied().unwrap_or(line);
    let after = tree.inside(line).end;
    if tree.is_fragile(value) {
        let block = tree[line].parent.map(|block| &tree[block].children);
        let next = block.and_then(|lines| {
            let place = lines.iter().position(|&other| other == line)?;
            lines.get(place + 1).copied()
        });
        let is_next = next.is_some_and(|next| tree.inside(next).contains(&last));
        let is_repeated = tree
            .around(last)
            .take_while(|&part| Some(part) != tree[line].parent)
            .any(|part| {
                matches!(
                    tree.kind(part),
                    "For" | "While" | "Do" | "CXXForRange" | "Lambda"
                )
            });
        let is_alone = next.is_some_and(|next| {
            let others = tree
                .inside(next)
                .filter(|part| !tree.around(last).any(|it| it == *part));
            !others.into_iter().any(|part| {
                matches!(
                    tree.kind(part),
                    "Call"
                        | "CXXMemberCall"
                        | "CXXOperatorCall"
                        | "CompoundAssignOperator"
                        | "CXXConstruct"
                ) || tree.kind(part) == "UnaryOperator" && matches!(tree.detail(part), "++" | "--")
            })
        });
        if uses.len() > 1 || !is_next || is_repeated || !is_alone {
            return because(t!(
                "The value of “{name}” could be another one where it is used, because it comes from a function or from memory that can change.",
                name
            ));
        }
        return Ok(());
    }
    let mut parts = tree.mentions(tree.inside(value)).into_iter();
    let changed = parts.find(|part| {
        let same = |other: &super::tree::Mention| {
            other.declaration == part.declaration
                && other.part >= after
                && tree.use_of(other.part) == Use::Write
        };
        let changes = tree.mentions(0..tree.len());
        let mut changes = changes.iter().filter(|other| same(other));
        // In a loop, what comes after a use can happen before the next one.
        let is_repeated = |part: usize| {
            let around = tree
                .around(part)
                .take_while(|&it| Some(it) != tree[line].parent);
            around
                .into_iter()
                .any(|it| matches!(tree.kind(it), "For" | "While" | "Do" | "CXXForRange"))
        };
        changes.any(|change| change.part <= last || is_repeated(change.part))
    });
    match changed {
        Some(part) => because(t!(
            "“{detail}” changes before “{name}” is used, so its value would be another one.",
            detail = tree.detail(part.declaration),
            name
        )),
        None => Ok(()),
    }
}

/// What is written there, without what the compiler and parentheses add.
fn plain<'a>(tree: &Tree<'a>, mut part: usize) -> (&'a str, usize) {
    while matches!(tree.kind(part), "ImplicitCast" | "ExprWithCleanups") {
        match tree[part].children.first() {
            Some(&child) => part = child,
            None => break,
        }
    }
    (tree.kind(part), part)
}

/// The value as it has to be written in this place.
fn fitting(
    place: &Place,
    tree: &Tree,
    value: usize,
    there: usize,
    written: &str,
    kind: &str,
) -> String {
    let converts = [
        "IntegralToFloating",
        "FloatingToIntegral",
        "IntegralCast",
        "FloatingCast",
        "IntegralToBoolean",
        "FloatingToBoolean",
        "PointerToBoolean",
        "BitCast",
    ];
    let (inner, _) = plain(tree, value);
    if tree
        .inside(value)
        .any(|part| tree.is_cast(part, &converts) && tree.range(part) == tree.range(value))
    {
        let kind = types::without_const(kind);
        return match place.is_cpp {
            true => format!("static_cast<{kind}>({written})"),
            false if is_word(written) => format!("({kind}){written}"),
            false => format!("({kind})({written})"),
        };
    }
    let is_one = !matches!(
        inner,
        "BinaryOperator"
            | "ConditionalOperator"
            | "CStyleCast"
            | "UnaryOperator"
            | "CompoundAssignOperator"
            | "Lambda"
    );
    let mut above = tree.around(there).skip(1);
    let above = above.find(|&part| tree.kind(part) != "ImplicitCast");
    let has_room = above.is_some_and(|above| {
        let is_right = tree[above]
            .children
            .first()
            .is_none_or(|&first| !tree.inside(first).contains(&there));
        match tree.kind(above) {
            "Paren" | "Return" | "Var" | "InitList" | "If" | "While" | "Compound" => true,
            "Call" | "CXXMemberCall" | "ArraySubscript" | "CompoundAssignOperator" => is_right,
            "BinaryOperator" => is_right && tree.detail(above) == "=",
            _ => false,
        }
    });
    match is_one || has_room {
        true => written.to_owned(),
        false => format!("({written})"),
    }
}

fn is_word(text: &str) -> bool {
    text.chars()
        .all(|letter| letter.is_alphanumeric() || letter == '_' || letter == '.')
}

/// The declaration with its line, if nothing else is on it.
fn whole_line(text: &str, range: std::ops::Range<usize>) -> std::ops::Range<usize> {
    let start = line_start(text, range.start);
    let rest = &text[range.end..];
    let end = rest
        .find('\n')
        .map_or(text.len(), |end| range.end + end + 1);
    let is_alone =
        text[start..range.start].trim().is_empty() && text[range.end..end].trim().is_empty();
    match is_alone {
        true => start..end,
        // The spaces behind it would stay in front of what comes next.
        false => range.start..range.end + rest.len() - rest.trim_start_matches(' ').len(),
    }
}
