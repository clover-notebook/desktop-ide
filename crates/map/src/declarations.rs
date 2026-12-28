//! What stands in a declaration: its name, its type and the comment beside it.

use tree_sitter::Node;

/// The name inside of something like `*(*names[3])(int)`.
pub struct Declared<'a> {
    /// Several for `auto [a, b]`.
    pub names: Vec<Node<'a>>,
    /// A function itself, not a pointer to one.
    pub parameters: Option<Node<'a>>,
    /// The sizes of arrays.
    pub sizes: Vec<Node<'a>>,
}

pub fn declared(declarator: Node) -> Option<Declared> {
    let mut node = declarator;
    let mut sizes = Vec::new();
    let mut parameters = None;
    loop {
        let inner = node
            .child_by_field_name("declarator")
            .or_else(|| match node.kind() {
                "reference_declarator" | "parenthesized_declarator" | "attributed_declarator" => {
                    node.named_child(0)
                }
                _ => None,
            });
        match node.kind() {
            "identifier"
            | "field_identifier"
            | "type_identifier"
            | "qualified_identifier"
            | "destructor_name"
            | "operator_name"
            | "template_function"
            | "operator_cast" => {
                return Some(Declared {
                    names: vec![node],
                    parameters,
                    sizes,
                });
            }
            "structured_binding_declarator" => {
                let mut cursor = node.walk();
                let names = node.named_children(&mut cursor);
                return Some(Declared {
                    names: names.filter(|it| it.kind() == "identifier").collect(),
                    parameters: None,
                    sizes,
                });
            }
            "function_declarator" => parameters = node.child_by_field_name("parameters"),
            // In `int (f)(void)` they change nothing.
            "parenthesized_declarator" | "init_declarator" | "attributed_declarator" => {}
            "array_declarator" => {
                sizes.extend(node.child_by_field_name("size"));
                parameters = None;
            }
            _ => parameters = None,
        }
        node = inner?;
    }
}

/// What a function takes.
pub struct Parameters {
    /// How many arguments, at least and at most.
    pub arguments: (usize, Option<usize>),
    /// The types without names, spaces and defaults, to compare two declarations.
    pub signature: String,
}

pub fn parameters(list: Node, text: &str, is_cpp: bool) -> Parameters {
    let (mut least, mut most) = (0, Some(0));
    let mut signature = String::new();
    let mut is_empty = true;
    let mut cursor = list.walk();
    for child in list.children(&mut cursor) {
        let written = &text[child.byte_range()];
        match child.kind() {
            "parameter_declaration" if written == "void" => {
                is_empty = false;
                continue;
            }
            "parameter_declaration" => {
                least += 1;
                most = most.map(|most| most + 1);
            }
            "optional_parameter_declaration" => most = most.map(|most| most + 1),
            "..." | "variadic_parameter" | "variadic_parameter_declaration" => most = None,
            _ => continue,
        }
        is_empty = false;
        let name = child.child_by_field_name("declarator").and_then(declared);
        let name = name.and_then(|it| it.names.first().map(|name| name.byte_range()));
        let end = child.child_by_field_name("default_value");
        let end = end.map_or(child.end_byte(), |value| value.start_byte());
        let type_name = match name {
            Some(name) => {
                format!(
                    "{}{}",
                    &text[child.start_byte()..name.start],
                    &text[name.end..end]
                )
            }
            None => text[child.start_byte()..end].to_owned(),
        };
        signature.extend(
            type_name
                .chars()
                .filter(|it| !it.is_whitespace() && *it != '='),
        );
        signature.push(',');
    }
    // In C before C23, `f()` says nothing about its arguments.
    if is_empty && !is_cpp {
        most = None;
    }
    Parameters {
        arguments: (least, most),
        signature,
    }
}

/// A comment right above, or behind on the same line.
pub fn documentation(node: Node, text: &str) -> Option<String> {
    let mut node = node;
    while let Some(parent) = node
        .parent()
        .filter(|it| it.kind() == "template_declaration")
    {
        node = parent;
    }
    let mut first = node.start_position().row;
    let mut above = Vec::new();
    let mut before = node.prev_sibling();
    while let Some(comment) = before.filter(|it| it.kind() == "comment") {
        let is_near = comment.end_position().row + 1 >= first;
        // One behind other code belongs to that.
        let line = text[..comment.start_byte()]
            .rfind('\n')
            .map_or(0, |at| at + 1);
        let is_alone = text[line..comment.start_byte()].trim().is_empty();
        if !is_near || !is_alone {
            break;
        }
        above.push(&text[comment.byte_range()]);
        first = comment.start_position().row;
        before = comment.prev_sibling();
    }
    above.reverse();
    if above.is_empty() {
        let behind = node.next_sibling().filter(|it| it.kind() == "comment")?;
        let is_same_line = behind.start_position().row == node.end_position().row;
        above.extend(is_same_line.then(|| &text[behind.byte_range()]));
    }
    let lines = above.iter().flat_map(|comment| {
        let inside = comment.trim_start_matches("/*").trim_end_matches("*/");
        inside.lines().map(|line| {
            let line = line.trim();
            let line = line
                .trim_start_matches("//")
                .trim_start_matches(['/', '!', '*', '<']);
            line.trim()
        })
    });
    let text = lines.collect::<Vec<_>>().join("\n");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
