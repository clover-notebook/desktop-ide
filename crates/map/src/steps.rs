//! The statements of a function in the order of the text.

use tree_sitter::Node;

use crate::read::place;
use crate::{Step, StepKind};

/// So many are enough to understand a function.
const MOST: usize = 2_000;

pub fn read(body: Node, source: usize) -> Vec<Step> {
    let mut steps = Vec::new();
    visit(body, source, 0, &mut steps);
    steps
}

fn visit(node: Node, source: usize, depth: usize, steps: &mut Vec<Step>) {
    if steps.len() >= MOST {
        return;
    }
    let mut add = |kind: StepKind, from: Node, end: usize| {
        let mut place = place(from, source);
        place.end = end;
        steps.push(Step { kind, depth, place });
    };
    let field = |name: &str| node.child_by_field_name(name);
    let whole = node.end_byte();
    match node.kind() {
        "compound_statement" | "translation_unit" | "else_clause" | "declaration_list" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                visit(child, source, depth, steps);
            }
        }
        "if_statement" => {
            let test = field("condition");
            add(StepKind::Test, node, test.map_or(whole, |it| it.end_byte()));
            if let Some(then) = field("consequence") {
                visit(then, source, depth + 1, steps);
            }
            if let Some(other) = field("alternative") {
                let mut place = place(other, source);
                place.end = place.start + "else".len();
                steps.push(Step {
                    kind: StepKind::Else,
                    depth,
                    place,
                });
                visit(other, source, depth + 1, steps);
            }
        }
        "switch_statement" | "while_statement" | "for_statement" | "for_range_loop" => {
            let kind = match node.kind() {
                "switch_statement" => StepKind::Test,
                _ => StepKind::Loop,
            };
            let body = field("body");
            add(kind, node, body.map_or(whole, |it| it.start_byte()));
            if let Some(body) = body {
                visit(body, source, depth + 1, steps);
            }
        }
        "do_statement" => {
            add(StepKind::Loop, node, node.start_byte() + "do".len());
            if let Some(body) = field("body") {
                visit(body, source, depth + 1, steps);
            }
            if let Some(test) = field("condition") {
                let mut place = place(test, source);
                place.end = whole;
                steps.push(Step {
                    kind: StepKind::Test,
                    depth,
                    place,
                });
            }
        }
        "case_statement" | "labeled_statement" => {
            let mut cursor = node.walk();
            let inside: Vec<_> = node.named_children(&mut cursor).collect();
            let is_step =
                |it: &&Node| it.kind().ends_with("statement") || it.kind() == "declaration";
            let first = inside.iter().find(is_step);
            add(
                StepKind::Case,
                node,
                first.map_or(whole, |it| it.start_byte()),
            );
            for child in inside.iter().filter(is_step) {
                visit(*child, source, depth + 1, steps);
            }
        }
        "try_statement" | "catch_clause" => {
            let body = field("body");
            add(
                StepKind::Test,
                node,
                body.map_or(whole, |it| it.start_byte()),
            );
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "compound_statement" => visit(child, source, depth + 1, steps),
                    "catch_clause" => visit(child, source, depth, steps),
                    _ => {}
                }
            }
        }
        "declaration" => add(StepKind::Declare, node, whole),
        "return_statement" | "co_return_statement" => add(StepKind::Return, node, whole),
        "break_statement" | "continue_statement" | "goto_statement" | "throw_statement" => {
            add(StepKind::Jump, node, whole);
        }
        "expression_statement" => {
            let Some(what) = node.named_child(0) else {
                return;
            };
            let kind = match what.kind() {
                "call_expression" => StepKind::Call,
                _ => StepKind::Other,
            };
            add(kind, node, whole);
        }
        // Both ways, because nobody evaluates the condition here.
        "preproc_if" | "preproc_ifdef" | "preproc_else" | "preproc_elif" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                visit(child, source, depth, steps);
            }
        }
        _ => {}
    }
}
