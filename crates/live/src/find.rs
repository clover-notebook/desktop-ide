//! Finds the numbers of a file that a program could read again and again, and leaves out
//! those that the compiler has to know, such as the size of an array.

use std::ops::Range;

use tree_sitter::{Node, Parser};

use crate::literal::Literal;

#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    /// Where it is written, with its sign.
    pub range: Range<usize>,
    pub literal: Literal,
    pub(crate) role: Role,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Role {
    /// A part of a calculation, whose place something else can take.
    /// What it is the value of, if a declaration has it.
    Used(Option<String>),
    /// The text of a macro with this name.
    Macro(String),
    /// The value of a constant, outside of all functions. Its name then stands for the
    /// number that is on the board.
    Constant {
        name: String,
        /// Such as `float`, which the number may not have itself.
        of_type: String,
        /// Where the line of its declaration ends.
        end: usize,
    },
}

impl Number {
    /// By which other lines ask for it.
    pub(crate) fn name(&self) -> Option<&str> {
        match &self.role {
            Role::Used(name) => name.as_deref(),
            Role::Macro(name) | Role::Constant { name, .. } => Some(name),
        }
    }
}

/// Data and not code, which nobody moves by hand.
const LARGEST: usize = 1_000_000;

pub fn find(text: &str, is_cpp: bool) -> Vec<Number> {
    if text.len() > LARGEST {
        return Vec::new();
    }
    let language = match is_cpp {
        true => tree_sitter_cpp::LANGUAGE.into(),
        false => tree_sitter_c::LANGUAGE.into(),
    };
    let mut parser = Parser::new();
    parser
        .set_language(&language)
        .expect("made for this version of Tree-sitter");
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut open = vec![(tree.root_node(), false)];
    while let Some((node, is_running)) = open.pop() {
        if is_for_compiler(node, text) {
            continue;
        }
        match node.kind() {
            "preproc_def" => {
                found.extend(of_macro(node, text));
                continue;
            }
            "number_literal" if is_running => {
                found.extend(used(node, text));
                continue;
            }
            "declaration" if !is_running => {
                found.extend(of_constant(node, text));
            }
            _ => {}
        }
        // Outside of functions, values are worked out before the program starts.
        let runs = is_running
            || matches!(node.kind(), "compound_statement" | "lambda_expression")
            || (node.kind() == "field_declaration" && is_cpp);
        let mut cursor = node.walk();
        let inside: Vec<_> = node
            .children(&mut cursor)
            .enumerate()
            .filter(|(index, _)| {
                let field = node.field_name_for_child(*index as u32);
                !matches!(
                    (node.kind(), field),
                    ("array_declarator", Some("size")) | ("case_statement", Some("value"))
                )
            })
            .map(|(_, child)| (child, runs))
            .collect();
        open.extend(inside);
    }
    found.sort_by_key(|number| number.range.start);
    found
}

/// Whether the compiler has to know everything in it.
fn is_for_compiler(node: Node, text: &str) -> bool {
    let says = |words: &[&str]| {
        let mut cursor = node.walk();
        let mut inside = node.children(&mut cursor);
        inside.any(|child| {
            let is_word = matches!(
                child.kind(),
                "storage_class_specifier" | "type_qualifier" | "constexpr" | "consteval"
            );
            is_word && words.contains(&&text[child.byte_range()])
        })
    };
    match node.kind() {
        "enumerator"
        | "bitfield_clause"
        | "static_assert_declaration"
        | "template_argument_list"
        | "template_parameter_list"
        | "attribute_specifier"
        | "attribute_declaration"
        | "alignas_qualifier"
        | "alignas_specifier"
        | "sizeof_expression"
        | "alignof_expression"
        | "decltype"
        | "initializer_pair_index"
        | "subscript_designator"
        | "requires_clause"
        | "concept_definition"
        | "noexcept"
        // The place in a list. Another one could be outside of it.
        | "subscript_argument_list"
        | "preproc_include"
        | "preproc_function_def"
        | "preproc_call"
        | "comment"
        | "string_literal"
        | "gnu_asm_expression" => true,
        // It gets its value once, before anything moves it.
        "declaration" => {
            // Outside of functions, `of_constant` looks at it.
            node.parent().is_some_and(|it| it.kind() == "compound_statement")
                && says(&["static", "constexpr", "constinit", "thread_local", "_Thread_local"])
        }
        "field_declaration" => says(&["static", "constexpr"]),
        "function_definition" => says(&["constexpr", "consteval"]),
        _ => false,
    }
}

/// A number with the sign before it.
fn used(node: Node, text: &str) -> Option<Number> {
    let parent = node.parent()?;
    let is = |kind| parent.kind() == kind;
    if is("subscript_expression") || is("preproc_if") || is("preproc_elif") {
        return None;
    }
    let is_negative = is("unary_expression") && text[parent.byte_range()].starts_with('-');
    let range = if is_negative {
        parent.byte_range()
    } else {
        node.byte_range()
    };
    let literal = Literal::read(&text[range.clone()])?;
    // The answer of main, or of a function that found nothing.
    if is("return_statement") && matches!(literal.value.as_real(), 0. | 1.) {
        return None;
    }
    Some(Number {
        range,
        literal,
        role: Role::Used(declared(node, text)),
    })
}

/// The variable that a number is for, also as a part of a calculation.
fn declared(node: Node, text: &str) -> Option<String> {
    let mut above = std::iter::successors(node.parent(), Node::parent);
    let declarator = above
        .by_ref()
        .take_while(|it| !it.kind().ends_with("statement"))
        .find(|it| it.kind() == "init_declarator")?;
    let mut name = declarator.child_by_field_name("declarator")?;
    while let Some(inside) = name.child_by_field_name("declarator") {
        name = inside;
    }
    Some(text[name.byte_range()].to_owned())
}

/// Such as `#define GRAVITY 9.81f`. The text of a macro is only read where it is used, so
/// the number in it is like every other.
fn of_macro(node: Node, text: &str) -> Option<Number> {
    let name = &text[node.child_by_field_name("name")?.byte_range()];
    let value = node.child_by_field_name("value")?;
    let written = &text[value.byte_range()];
    let end = ["//", "/*"]
        .iter()
        .filter_map(|sign| written.find(sign))
        .min();
    let written = written[..end.unwrap_or(written.len())].trim_end();
    let start = value.start_byte() + written.len() - written.trim_start().len();
    let written = written.trim_start();
    let literal = Literal::read(written)?;
    Some(Number {
        range: start..start + written.len(),
        literal,
        role: Role::Macro(name.to_owned()),
    })
}

/// Such as `static const float gravity = 9.81f;`.
fn of_constant(node: Node, text: &str) -> Option<Number> {
    let mut cursor = node.walk();
    let words: Vec<_> = node
        .children(&mut cursor)
        .filter(|child| {
            matches!(
                child.kind(),
                "type_qualifier" | "storage_class_specifier" | "constexpr"
            )
        })
        .map(|child| &text[child.byte_range()])
        .collect();
    let is_constant = words.iter().any(|it| matches!(*it, "const" | "constexpr"));
    if !is_constant || words.contains(&"extern") {
        return None;
    }
    let of_type = node.child_by_field_name("type")?;
    if !matches!(of_type.kind(), "primitive_type" | "sized_type_specifier") {
        return None;
    }
    let mut cursor = node.walk();
    let mut names = node.children_by_field_name("declarator", &mut cursor);
    let declarator = names.next()?;
    if names.next().is_some() || declarator.kind() != "init_declarator" {
        return None;
    }
    let name = declarator.child_by_field_name("declarator")?;
    let value = declarator.child_by_field_name("value")?;
    if name.kind() != "identifier" {
        return None;
    }
    // Something else could be in the same line.
    let end = node.end_byte();
    let rest = text[end..].lines().next().unwrap_or("").trim_start();
    if !rest.is_empty() && !rest.starts_with("//") {
        return None;
    }
    let line_end = text[end..].find('\n').map_or(text.len(), |it| end + it);
    Some(Number {
        range: value.byte_range(),
        literal: Literal::read(&text[value.byte_range()])?,
        role: Role::Constant {
            name: text[name.byte_range()].to_owned(),
            of_type: text[of_type.byte_range()].to_owned(),
            end: line_end,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(text: &str, is_cpp: bool) -> Vec<&str> {
        let found = find(text, is_cpp).into_iter();
        found.map(|number| &text[number.range]).collect()
    }

    #[test]
    fn finds_what_a_program_uses_while_it_runs() {
        let text = "
#define SPEED 4.5f // fast
#define SIZE (-20)
#define TWO 1 + 1
static const float gravity = 900.0f;
int lives = 3;
enum { A = 7 };
int main(void) {
    static int once = 8;
    int list[16] = {5};
    float x = -2.5f, y = x - 6;
    switch (list[2]) { case 9: break; }
    draw(x * 0.5, 0xff00);
    return 0;
}
";
        assert_eq!(
            numbers(text, false),
            [
                "4.5f", "(-20)", "900.0f", "5", "-2.5f", "6", "0.5", "0xff00"
            ]
        );
    }

    #[test]
    fn leaves_out_what_cpp_needs_early() {
        let text = "
constexpr int size = 5;
struct Ball { float speed = 3.5f; static const int most = 4; int bits : 3; };
constexpr int twice(int x) { return x * 2; }
int main() {
    std::array<int, 6> list;
    constexpr int here = 7;
    auto f = [](float t) { return t * 8.f; };
    return 5;
}
";
        assert_eq!(numbers(text, true), ["5", "3.5f", "8.f", "5"]);
    }
}
