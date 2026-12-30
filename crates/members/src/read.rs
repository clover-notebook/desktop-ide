//! Reads the class or structure at a place of a text, and what the text says about its types.

use std::collections::{BTreeSet, HashSet};

use clover_words::t;
use tree_sitter::{Node, Parser};

use crate::c::snake;
use crate::kind::{self, Kind, Names};
use crate::{Field, Type, enums, place};

/// Nested deeper than this, a text isn't written by hand.
const DEEPEST: usize = 1_000;

#[derive(Default)]
struct Found<'t> {
    names: Names,
    /// Each with whether it is inside of a function.
    types: Vec<(Node<'t>, bool)>,
    enums: Vec<(Node<'t>, bool)>,
    functions: HashSet<String>,
    printable: HashSet<String>,
    /// Operators outside of a class, with their parameters.
    operators: Vec<(String, String)>,
    /// All functions with their parameters, and what else has a name of this kind.
    named: Vec<(String, String)>,
    includes: HashSet<String>,
}

/// The one around the cursor. Where a text has only one, the cursor can be anywhere.
pub fn read(text: &str, cursor: usize, is_cpp: bool) -> Result<Type, String> {
    let language = match is_cpp {
        true => tree_sitter_cpp::LANGUAGE,
        false => tree_sitter_c::LANGUAGE,
    };
    let mut parser = Parser::new();
    let is_ready = parser.set_language(&language.into()).is_ok();
    let tree = is_ready.then(|| parser.parse(text, None)).flatten();
    let nothing = || t("Put the cursor in a class, structure or enum first.").to_owned();
    let tree = tree.ok_or_else(nothing)?;
    let mut found = Found::default();
    walk(text, tree.root_node(), is_cpp, false, 0, &mut found);
    let is_around = |node: &Node| node.start_byte() <= cursor && cursor <= end_of(text, *node);
    let mut around = found
        .types
        .iter()
        .chain(&found.enums)
        .filter(|(node, _)| is_around(node));
    let smallest = around
        .by_ref()
        .min_by_key(|(node, _)| node.byte_range().len());
    let (node, is_local) = match (smallest, &found.types[..], &found.enums[..]) {
        (Some(it), _, _) => *it,
        (None, [only], _) | (None, [], [only]) => *only,
        _ => return Err(nothing()),
    };
    if node.has_error() {
        return Err(t("The compiler couldn't read this type yet. Correct it first.").to_owned());
    }
    if node.kind() == "enum_specifier" {
        return read_enum(text, node, is_local, is_cpp, tree.root_node(), found);
    }
    if is_local && !is_cpp {
        return Err(t(
            "C has no functions inside of functions. Move the structure out of it first.",
        )
        .into());
    }
    let name = name_of(text, node, is_cpp).ok_or(t("Give the type a name first."))?;
    let body = node.child_by_field_name("body").ok_or_else(nothing)?;
    let mut all_fields = Vec::new();
    let mut functions = HashSet::new();
    let mut constructors = BTreeSet::new();
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        if child.kind() == "field_declaration" {
            all_fields.extend(fields(text, child, &found.names, is_cpp));
        }
        if is_cpp && let Some(function) = function_in(child) {
            let (called, parameters) = head_of(text, function);
            if called == name {
                constructors.insert(parameters);
            }
            functions.insert(called);
        }
    }
    if all_fields.is_empty() {
        return Err(t("This type has no fields yet, and they decide what can be written.").into());
    }
    let place = match is_cpp {
        true => place::in_class(text, node, body),
        false => place::after(text, node),
    };
    let include_at = place::include_at(text, tree.root_node(), node.start_byte());
    if is_cpp {
        let of_this = found.operators.iter();
        let of_this = of_this.filter(|(_, parameters)| has_word(parameters, &name));
        functions.extend(of_this.map(|(called, _)| called.clone()));
    } else {
        functions = found.functions;
    }
    let is_camel = is_camel(functions.iter().chain(all_fields.iter().map(|it| &it.name)));
    Ok(Type {
        name,
        is_cpp,
        is_local,
        fields: all_fields,
        cases: None,
        functions,
        constructors,
        printable: found.printable,
        place,
        includes: found.includes,
        include_at,
        is_camel,
        joins_left: joins_left(text),
    })
}

fn read_enum(
    text: &str,
    node: Node,
    is_local: bool,
    is_cpp: bool,
    root: Node,
    found: Found,
) -> Result<Type, String> {
    if is_local {
        return Err(
            t("Functions can't be inside of functions. Move the enum out of it first.").into(),
        );
    }
    let name = name_of(text, node, is_cpp).ok_or(t("Give the type a name first."))?;
    let (place, is_member) = place::after_enum(text, node, is_cpp);
    let (fields, cases) = enums::cases(text, node, is_member)?;
    let is_camel = is_camel(found.named.iter().map(|(called, _)| called));
    let named = found.named.into_iter();
    // In C, a name can be there only once.
    let functions = named.filter(|(_, about)| !is_cpp || has_word(about, &name));
    Ok(Type {
        functions: functions.map(|(called, _)| called).collect(),
        name,
        is_cpp,
        is_local,
        fields,
        cases: Some(cases),
        constructors: BTreeSet::new(),
        printable: found.printable,
        place,
        includes: found.includes,
        include_at: place::include_at(text, root, node.start_byte()),
        is_camel,
        joins_left: joins_left(text),
    })
}

/// Whether people here rather write `getName` than `get_name`.
fn is_camel<'a>(names: impl Iterator<Item = &'a String>) -> bool {
    let (mut camel, mut snake) = (0, 0);
    for name in names.filter(|name| !name.starts_with("operator")) {
        let inner = name.trim_matches('_').trim_start_matches("m_");
        snake += usize::from(inner.contains('_'));
        let mut letters = inner.chars();
        let is_small = letters.next().is_some_and(char::is_lowercase);
        camel += usize::from(is_small && letters.any(char::is_uppercase));
    }
    camel > snake
}

/// With the name behind it that `typedef` gives, and the semicolon.
fn end_of(text: &str, node: Node) -> usize {
    let end = node.end_byte();
    text[end..]
        .find([';', '\n'])
        .map_or(text.len(), |at| end + at + 1)
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|char: char| !char.is_alphanumeric() && char != '_')
        .any(|it| it == word)
}

fn child_of<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .find(|child| child.kind() == kind)
}

fn walk<'t>(
    text: &str,
    node: Node<'t>,
    is_cpp: bool,
    is_local: bool,
    depth: usize,
    found: &mut Found<'t>,
) {
    let words = |node: Node| text[node.byte_range()].to_owned();
    let field = |name: &str| node.child_by_field_name(name);
    let mut is_local = is_local;
    match node.kind() {
        "struct_specifier" | "class_specifier" => {
            if let Some(name) = field("name") {
                let name = words(name);
                let short = if is_cpp { name.clone() } else { snake(&name) };
                found.names.structures.insert(name, short);
            }
            if field("body").is_some() {
                found.types.push((node, is_local));
            }
        }
        "enum_specifier" => {
            if let Some(name) = field("name") {
                let is_class = child_of(node, "class")
                    .or(child_of(node, "struct"))
                    .is_some();
                found.names.enums.insert(words(name), is_class);
            }
            if field("body").is_some() {
                found.enums.push((node, is_local));
            }
        }
        "type_definition" => named(text, node, is_cpp, found),
        "alias_declaration" => {
            if let (Some(name), Some(of)) = (field("name"), field("type")) {
                found.names.others.insert(words(name), words(of));
            }
        }
        "preproc_include" => {
            if let Some(path) = field("path") {
                let path = words(path);
                found
                    .includes
                    .insert(path.trim_matches(['<', '>', '"', ' ']).to_owned());
            }
        }
        "function_declarator" => {
            let (name, _) = head_of(text, node);
            let parameters = field("parameters").map(words).unwrap_or_default();
            found.named.push((name.clone(), parameters.clone()));
            if name == "operator<<" {
                let inner = parameters.split(|char: char| !char.is_alphanumeric() && char != '_');
                found.printable.extend(inner.map(str::to_owned));
            }
            if name.starts_with("operator") && !is_member(node) {
                found.operators.push((name, parameters));
            } else {
                found.functions.insert(name);
            }
        }
        "array_declarator" => {
            let type_name = node.parent().and_then(|it| it.parent());
            let type_name = type_name.and_then(|it| it.child_by_field_name("type"));
            if let Some(name) = field("declarator") {
                let about = type_name.map(words).unwrap_or_default();
                found.named.push((words(name), about));
            }
        }
        "compound_statement" | "lambda_expression" => is_local = true,
        _ => {}
    }
    if depth < DEEPEST {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            walk(text, child, is_cpp, is_local, depth + 1, found);
        }
    }
}

/// Whether a function belongs to a class, so that it isn't about another one.
fn is_member(node: Node) -> bool {
    let mut parent = node.parent();
    while let Some(node) = parent {
        match node.kind() {
            "field_declaration_list" => return true,
            "friend_declaration" | "translation_unit" => return false,
            _ => parent = node.parent(),
        }
    }
    false
}

/// What a `typedef` says.
fn named(text: &str, node: Node, is_cpp: bool, found: &mut Found) {
    let Some(of) = node.child_by_field_name("type") else {
        return;
    };
    let mut cursor = node.walk();
    for declarator in node.children_by_field_name("declarator", &mut cursor) {
        let whole = &text[declarator.byte_range()];
        let name = whole.trim_start_matches(['*', ' ']).to_owned();
        let is_plain = declarator.kind() == "type_identifier";
        match of.kind() {
            "struct_specifier" | "class_specifier" if is_plain => {
                let short = if is_cpp { name.clone() } else { snake(&name) };
                found.names.structures.insert(name, short);
            }
            "enum_specifier" if is_plain => {
                found.names.enums.insert(name, false);
            }
            _ if is_plain => {
                let of = text[of.byte_range()].to_owned();
                found.names.others.insert(name, of);
            }
            _ if declarator.kind() == "pointer_declarator" => {
                let sign = &whole[..whole.len() - name.len()];
                let of = format!("{} {}", &text[of.byte_range()], sign.trim());
                found.names.others.insert(name, of);
            }
            _ => {}
        }
    }
}

fn name_of(text: &str, node: Node, is_cpp: bool) -> Option<String> {
    let own = node.child_by_field_name("name");
    let own = own.map(|name| text[name.byte_range()].to_owned());
    let definition = node.parent().filter(|it| it.kind() == "type_definition");
    let given = definition.and_then(|definition| {
        let mut cursor = definition.walk();
        let mut names = definition.children_by_field_name("declarator", &mut cursor);
        let name = names.find(|it| it.kind() == "type_identifier")?;
        Some(text[name.byte_range()].to_owned())
    });
    match is_cpp {
        true => own.or(given),
        false => given.or(own.map(|name| match node.kind() {
            "enum_specifier" => format!("enum {name}"),
            _ => format!("struct {name}"),
        })),
    }
}

/// The function that a member of a class declares or defines.
fn function_in(node: Node) -> Option<Node> {
    if node.kind() == "function_declarator" {
        return Some(node);
    }
    let is_around = matches!(
        node.kind(),
        "field_declaration"
            | "function_definition"
            | "declaration"
            | "template_declaration"
            | "friend_declaration"
            | "pointer_declarator"
            | "reference_declarator"
    );
    if !is_around {
        return None;
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor).find_map(function_in)
}

/// The name of a function without spaces, and how many parameters it has.
fn head_of(text: &str, node: Node) -> (String, usize) {
    let name = node.child_by_field_name("declarator");
    let name = name.map(|name| {
        let words = text[name.byte_range()].split_whitespace();
        words.collect::<String>()
    });
    let parameters = node.child_by_field_name("parameters").map_or(0, |list| {
        let mut cursor = list.walk();
        let all = list.named_children(&mut cursor);
        all.filter(|it| it.kind().contains("parameter") && &text[it.byte_range()] != "void")
            .count()
    });
    (name.unwrap_or_default(), parameters)
}

/// `int *a, b[3];` as two fields. Functions and what has no name of its own are left out.
fn fields(text: &str, node: Node, names: &Names, is_cpp: bool) -> Vec<Field> {
    let mut cursor = node.walk();
    let declarators = node.children_by_field_name("declarator", &mut cursor);
    let declarators: Vec<_> = declarators.collect();
    let Some(first) = declarators.first() else {
        return Vec::new();
    };
    let mut words = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.start_byte() >= first.start_byte() {
            break;
        }
        let word = &text[child.byte_range()];
        match child.kind() {
            "storage_class_specifier" if word == "static" => return Vec::new(),
            "storage_class_specifier" | "attribute_specifier" | "attribute_declaration" => {}
            "ms_declspec_modifier" | "comment" => {}
            _ if matches!(word, "mutable" | "inline") => {}
            "struct_specifier" | "union_specifier" | "enum_specifier" | "class_specifier"
                if child.child_by_field_name("body").is_some() =>
            {
                return Vec::new();
            }
            _ => words.push(word),
        }
    }
    let base = words.join(" ");
    let base = base.split_whitespace().collect::<Vec<_>>().join(" ");
    let one = |declarator: &Node| field(text, *declarator, &base, names, is_cpp);
    declarators.iter().filter_map(one).collect()
}

fn field(text: &str, node: Node, base: &str, names: &Names, is_cpp: bool) -> Option<Field> {
    let mut node = node;
    let mut sign = String::new();
    let mut sizes = Vec::new();
    let mut is_const = base.split(' ').any(|word| word == "const");
    let mut is_reference = false;
    let name = loop {
        match node.kind() {
            "field_identifier" | "identifier" => break text[node.byte_range()].to_owned(),
            "pointer_declarator" => {
                sign.push('*');
                is_const = child_of(node, "type_qualifier")
                    .is_some_and(|it| &text[it.byte_range()] == "const");
                node = node.child_by_field_name("declarator")?;
            }
            "reference_declarator" => {
                let words = &text[node.byte_range()];
                if words.starts_with("&&") {
                    return None;
                }
                sign.push('&');
                is_reference = true;
                let last = node.named_child_count().checked_sub(1)?;
                node = node.named_child(last as _)?;
            }
            "array_declarator" => {
                let size = node.child_by_field_name("size");
                let size = size.map(|size| text[size.byte_range()].to_owned());
                sizes.insert(0, size.unwrap_or_default());
                node = node.child_by_field_name("declarator")?;
            }
            _ => return None,
        }
    };
    let type_name = match sign.is_empty() {
        true => base.to_owned(),
        false => format!("{base} {sign}"),
    };
    let mut kind = kind::of(&type_name, names, is_cpp);
    if is_reference && matches!(kind, Kind::Pointer | Kind::Text { is_pointer: true }) {
        kind = Kind::Pointer;
    }
    Some(Field {
        name,
        type_name,
        kind,
        sizes,
        is_const,
        is_reference,
    })
}

/// Whether the text rather has `int* a` than `int *a`.
fn joins_left(text: &str) -> bool {
    let letters: Vec<char> = text.chars().collect();
    let (mut left, mut right) = (0, 0);
    for around in letters.windows(3) {
        let is_letter = |char: char| char.is_alphanumeric() || matches!(char, '_' | '>');
        if let [before, '*' | '&', after] = around {
            left += usize::from(is_letter(*before) && *after == ' ');
            right += usize::from(*before == ' ' && (is_letter(*after)));
        }
    }
    left > right
}
