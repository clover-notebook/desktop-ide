//! The start of a function that is called but doesn't exist yet.

use super::extract::result_of;
use super::tree::Tree;
use super::{Edit, Place, Refusal, because, parameters, start_of, types, unit};
use clover_words::t;

pub fn function(place: &Place, tree: &Tree) -> Result<Vec<Edit>, Refusal> {
    let at = place.selection.start;
    let is_here = |part: &usize| {
        tree.range(*part)
            .is_some_and(|range| range.start <= at && at <= range.end)
    };
    let is_call = |part: &usize| matches!(tree.kind(*part), "Call" | "Recovery");
    let mut calls = (0..tree.len()).filter(is_call).filter(is_here);
    // The name of an inner call can be a part of an outer one.
    let call = calls.rfind(|&call| name_of(tree, call).is_some_and(|(_, end)| at <= end));
    let Some((call, (name, _))) = call.and_then(|call| Some((call, name_of(tree, call)?))) else {
        return because(t(
            "Put the cursor on the name of a function that is missing.",
        ));
    };
    let mut names: Vec<String> = Vec::new();
    let mut declared = Vec::new();
    for part in arguments(tree, call) {
        let line = tree.arcana(part);
        let kind = types::first(line)
            .map(types::without_const)
            .unwrap_or_default();
        let inner = plain(tree, part);
        let kind = match tree.kind(inner) {
            "StringLiteral" => "const char *".to_owned(),
            _ if types::is_array(kind) => types::without_first_size(kind),
            _ => kind.to_owned(),
        };
        if !types::can_be_written(&kind) {
            return because(t!(
                "The type of “{name}” isn't known, so the function can't be written yet.",
                name = tree.written(part)
            ));
        }
        let is_object =
            place.is_cpp && !types::is_small(line) && !kind.ends_with('*') && !kind.contains('[');
        let kind = if is_object {
            format!("const {kind} &")
        } else {
            kind
        };
        let name = free_name(&names, suggested(tree, inner, &kind));
        declared.push(types::declare(&kind, &name));
        names.push(name);
    }
    let result = expected(place, tree, call);
    if !types::can_be_written(&result) {
        return because(t(
            "The type of its result isn't known, so the function can't be written yet.",
        ));
    }
    let outer = tree
        .range(0)
        .map_or("", |range| super::indent_at(place.text, range.start));
    let base = format!("{outer}{}", unit(place.text, tree));
    let last = match (result.as_str(), place.is_cpp) {
        ("void", _) => String::new(),
        (_, true) => format!("{base}return {{}};"),
        (kind, false) if types::is_small(&format!("'{kind}'")) => format!("{base}return 0;"),
        (kind, false) if is_number(kind) => format!("{base}return 0;"),
        (kind, false) => format!("{base}return ({kind}){{ 0 }};"),
    };
    let head = types::declare(
        &result,
        &format!("{name}({})", parameters(place, &declared)),
    );
    let head = format!("{}{head}", start_of(place));
    Ok(vec![super::whole_function(place, tree, &head, &last)])
}

/// Names such as `size_t` for numbers, which C can't tell from a structure here.
fn is_number(kind: &str) -> bool {
    kind.ends_with("_t")
}

/// The name of the called function and where it ends.
fn name_of<'a>(tree: &Tree<'a>, call: usize) -> Option<(&'a str, usize)> {
    let range = tree.range(call)?;
    let written = &tree.text[range.clone()];
    let end = written.find(|letter: char| !(letter.is_alphanumeric() || letter == '_'))?;
    let is_call = written[end..].trim_start().starts_with('(');
    (end > 0 && is_call).then(|| (&written[..end], range.start + end))
}

fn arguments(tree: &Tree, call: usize) -> Vec<usize> {
    let name_end = name_of(tree, call).map_or(0, |(_, end)| end);
    let children = tree[call].children.iter().copied();
    children
        .filter(|&part| {
            tree.range(part)
                .is_some_and(|range| range.start >= name_end)
        })
        .collect()
}

fn plain(tree: &Tree, mut part: usize) -> usize {
    while matches!(
        tree.kind(part),
        "ImplicitCast"
            | "Paren"
            | "UnaryOperator"
            | "CXXConstruct"
            | "MaterializeTemporary"
            | "CXXBindTemporary"
    ) {
        match tree[part].children.first() {
            Some(&child) => part = child,
            None => break,
        }
    }
    part
}

fn suggested(tree: &Tree, part: usize, kind: &str) -> String {
    match tree.kind(part) {
        "DeclRef" | "Member" if !tree.detail(part).is_empty() => tree.detail(part).to_owned(),
        "StringLiteral" => "text".to_owned(),
        _ if kind.contains('*') => "data".to_owned(),
        _ => "value".to_owned(),
    }
}

fn free_name(names: &[String], wanted: String) -> String {
    let mut name = wanted.clone();
    let mut number = 2;
    while names.contains(&name) {
        name = format!("{wanted}{number}");
        number += 1;
    }
    name
}

/// What the place of the call does with the result.
fn expected(place: &Place, tree: &Tree, call: usize) -> String {
    let mut above = tree.around(call).skip(1);
    let above = above.find(|&part| {
        !matches!(
            tree.kind(part),
            "ImplicitCast" | "Paren" | "ExprWithCleanups" | "Recovery"
        )
    });
    let Some(above) = above else {
        return "void".to_owned();
    };
    let first = tree[above].children.first().copied();
    let is_first = first.is_some_and(|first| tree.inside(first).contains(&call));
    let other = tree[above].children.iter().copied();
    let mut other = other.filter(|&part| !tree.inside(part).contains(&call));
    let truth = if place.is_cpp { "bool" } else { "int" };
    let kind = match tree.kind(above) {
        "Var" => types::first(tree.arcana(above)).filter(|kind| !kind.contains("auto")),
        "Return" => types::first(tree.arcana(0)).and_then(result_of),
        "BinaryOperator" if matches!(tree.detail(above), "&&" | "||") => Some(truth),
        "BinaryOperator" | "CompoundAssignOperator" => {
            other.next().and_then(|part| tree.type_of(part))
        }
        "If" | "While" | "Do" if is_first || tree.kind(above) == "Do" => Some(truth),
        "UnaryOperator" if tree.detail(above) == "!" => Some(truth),
        _ if !tree.is_expression(above) => Some("void"),
        _ => None,
    };
    types::without_const(kind.unwrap_or("int"))
        .trim_end_matches([' ', '&'])
        .to_owned()
}
