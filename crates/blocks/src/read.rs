//! Turns a text into blocks. What has no block of its own becomes one with its code, so
//! nothing is hidden or lost.

use clover_words::msg;
use std::ops::Range;

use tree_sitter::{Language, Node, Parser};

use crate::{Block, Control, Field, Home, Kind, List, Part, Program, Role, TooLarge, operators};

/// More than this can't be looked at.
const MOST: usize = 100_000;
/// What is nested deeper stays code.
const DEEPEST: usize = 150;

pub fn read(text: &str, is_cpp: bool, role: Role) -> Result<Program, TooLarge> {
    let language: Language = match is_cpp {
        true => tree_sitter_cpp::LANGUAGE.into(),
        false => tree_sitter_c::LANGUAGE.into(),
    };
    let mut parser = Parser::new();
    let tree = parser
        .set_language(&language)
        .ok()
        .and_then(|()| parser.parse(text.as_bytes(), None))
        .ok_or(TooLarge)?;
    let mut reader = Reader {
        text,
        depth: 0,
        program: Program {
            text: text.to_owned(),
            is_cpp,
            blocks: Vec::new(),
            lists: Vec::new(),
            mistakes: 0,
        },
    };
    let root = tree.root_node();
    reader.program.mistakes = mistakes(root);
    reader.lines(role, "", 0..text.len(), true, None, &children(root));
    let program = reader.program;
    if program.blocks.len() > MOST {
        return Err(TooLarge);
    }
    Ok(program)
}

fn mistakes(root: Node) -> usize {
    let mut found = 0;
    let mut waiting = vec![root];
    while let Some(node) = waiting.pop() {
        if !node.has_error() && !node.is_missing() {
            continue;
        }
        found += usize::from(node.is_error() || node.is_missing());
        let mut cursor = node.walk();
        waiting.extend(node.children(&mut cursor));
    }
    found
}

fn children<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

/// Without comments, which can be anywhere.
fn inside<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    let mut children = children(node);
    children.retain(|child| child.kind() != "comment");
    children
}

/// The name that a declarator is about, unless it is a function or a pointer to one.
fn simple_name<'a>(node: Node<'a>) -> Option<Node<'a>> {
    match node.kind() {
        "identifier" | "field_identifier" => Some(node),
        "pointer_declarator" | "array_declarator" | "init_declarator" => {
            simple_name(node.child_by_field_name("declarator")?)
        }
        "reference_declarator" => inside(node).into_iter().find_map(simple_name),
        _ => None,
    }
}

fn function_of<'a>(node: Node<'a>) -> Option<Node<'a>> {
    match node.kind() {
        "function_declarator" => Some(node),
        "pointer_declarator" => function_of(node.child_by_field_name("declarator")?),
        "reference_declarator" => inside(node).into_iter().find_map(function_of),
        _ => None,
    }
}

struct Reader<'a> {
    text: &'a str,
    depth: usize,
    program: Program,
}

impl<'a> Reader<'a> {
    fn words(&self, node: Node) -> &'a str {
        &self.text[node.byte_range()]
    }

    /// Without the spaces around it.
    fn trim(&self, range: Range<usize>) -> Range<usize> {
        let words = &self.text[range.clone()];
        let start = range.start + (words.len() - words.trim_start().len());
        start..start + words.trim().len()
    }

    fn start(&mut self, kind: Kind, range: Range<usize>, line: usize, home: Home) -> usize {
        self.program.blocks.push(Block {
            kind,
            range,
            line,
            parts: Vec::new(),
            home,
        });
        self.program.blocks.len() - 1
    }

    fn add_field(
        &mut self,
        block: usize,
        label: &'static str,
        range: Range<usize>,
        control: Control,
    ) {
        let range = self.trim(range);
        let field = Field {
            label,
            range,
            control,
        };
        self.program.blocks[block].parts.push(Part::Field(field));
    }

    fn add_value(&mut self, block: usize, label: &'static str, node: Node) {
        let value = self.value(node, Home::Input(block));
        let part = Part::Input { label, value };
        self.program.blocks[block].parts.push(part);
    }

    /// The value between round brackets, which aren't a part of it.
    fn add_test(&mut self, block: usize, node: Node) {
        let found = inside(node);
        let is_value = |node: &Node| {
            !node.kind().ends_with("declaration") && !node.kind().ends_with("statement")
        };
        match found.as_slice() {
            [value] if is_value(value) => self.add_value(block, msg("Condition"), *value),
            _ => {
                let range = node.start_byte() + 1..node.end_byte().saturating_sub(1);
                let range = range.start..range.end.max(range.start);
                self.add_field(block, msg("Condition"), range, Control::Plain);
            }
        }
    }

    fn list(
        &mut self,
        role: Role,
        label: &'static str,
        range: Range<usize>,
        is_braced: bool,
        owner: Option<usize>,
    ) -> usize {
        self.program.lists.push(List {
            role,
            label,
            range,
            is_braced,
            owner,
            items: Vec::new(),
        });
        let list = self.program.lists.len() - 1;
        if let Some(owner) = owner {
            self.program.blocks[owner].parts.push(Part::List(list));
        }
        list
    }

    fn lines(
        &mut self,
        role: Role,
        label: &'static str,
        range: Range<usize>,
        is_braced: bool,
        owner: Option<usize>,
        nodes: &[Node],
    ) {
        let list = self.list(role, label, range.clone(), is_braced, owner);
        for node in nodes {
            let mut place = self.trim(node.byte_range());
            place.end = place.end.min(range.end);
            if place.is_empty() || place.start < range.start {
                continue;
            }
            // These don't have their last sign.
            let rest = &self.text[place.end..range.end];
            let last = match node.kind() {
                "access_specifier" => ":",
                kind if kind.ends_with("_specifier") || kind == "template_declaration" => ";",
                _ => "",
            };
            if !last.is_empty() && rest.trim_start_matches([' ', '\t']).starts_with(last) {
                place.end += rest.find(last).unwrap_or(0) + 1;
            }
            let home = Home::List(list, self.program.lists[list].items.len());
            let block = self.statement(*node, place, home);
            self.program.lists[list].items.push(block);
        }
    }

    /// What belongs to a loop, a condition or a function.
    fn body(&mut self, label: &'static str, owner: usize, node: Node) {
        let is_braced = self.words(node).starts_with('{') && self.words(node).ends_with('}');
        let is_group = matches!(
            node.kind(),
            "compound_statement" | "field_declaration_list" | "declaration_list"
        );
        if !(is_braced && is_group) {
            self.lines(
                Role::Steps,
                label,
                node.byte_range(),
                false,
                Some(owner),
                &[node],
            );
            return;
        }
        let nodes = children(node);
        let role = match node.kind() {
            "field_declaration_list" => Role::Members,
            "declaration_list" => Role::File,
            _ if nodes.iter().any(|node| node.kind() == "case_statement") => Role::Cases,
            _ => Role::Steps,
        };
        let range = node.start_byte() + 1..node.end_byte() - 1;
        self.lines(role, label, range, true, Some(owner), &nodes);
    }

    /// Values with commas between them.
    fn values(&mut self, label: &'static str, owner: usize, node: Node) {
        let range = node.start_byte() + 1..node.end_byte().saturating_sub(1);
        let range = range.start..range.end.max(range.start);
        let list = self.list(Role::Arguments, label, range, true, Some(owner));
        for (index, child) in inside(node).into_iter().enumerate() {
            let value = self.value(child, Home::List(list, index));
            self.program.lists[list].items.push(value);
        }
    }

    fn parameters(&mut self, owner: usize, node: Node) {
        let range = node.start_byte() + 1..node.end_byte() - 1;
        let is_empty = self.text[range.clone()].trim() == "void";
        let list = self.list(
            Role::Parameters,
            msg("Parameters"),
            range,
            true,
            Some(owner),
        );
        if is_empty {
            return;
        }
        for (index, child) in inside(node).into_iter().enumerate() {
            let line = child.start_position().row + 1;
            let home = Home::List(list, index);
            let block = self.start(Kind::Parameter, child.byte_range(), line, home);
            let name = child
                .child_by_field_name("declarator")
                .and_then(simple_name);
            match name {
                Some(name) => {
                    let before = child.start_byte()..name.start_byte();
                    self.add_field(block, msg("Type"), before, Control::Type);
                    self.add_field(block, msg("Name"), name.byte_range(), Control::Name);
                }
                None => self.add_field(block, msg("Type"), child.byte_range(), Control::Plain),
            }
            self.program.lists[list].items.push(block);
        }
    }

    fn code(&mut self, block: usize) {
        let it = &mut self.program.blocks[block];
        let is_value = it.kind.is_value();
        it.kind = match is_value {
            true => Kind::Expression,
            false => Kind::Code,
        };
        it.parts.clear();
        let range = it.range.clone();
        let control = match is_value {
            true => Control::Value,
            false => Control::Code,
        };
        self.add_field(block, msg("Code"), range, control);
    }

    fn statement(&mut self, node: Node, place: Range<usize>, home: Home) -> usize {
        let line = node.start_position().row + 1;
        let block = self.start(Kind::Code, place, line, home);
        let is_known = self.depth < DEEPEST && self.program.blocks.len() <= MOST && {
            self.depth += 1;
            let is_known = self.fill(node, block).is_some();
            self.depth -= 1;
            is_known
        };
        if !is_known {
            // Blocks that were made for its parts have no home then.
            self.program.blocks.truncate(block + 1);
            self.program.lists.retain(|list| list.owner != Some(block));
            let blocks = self.program.blocks.len();
            self.program
                .lists
                .retain(|list| list.owner.is_none_or(|owner| owner < blocks));
            self.code(block);
        }
        block
    }

    fn set(&mut self, block: usize, kind: Kind) {
        self.program.blocks[block].kind = kind;
    }

    /// Finds the parts of a statement, or nothing if it has no block of its own. Then no
    /// part may have been added before that is known.
    fn fill(&mut self, node: Node, block: usize) -> Option<()> {
        let field = |name: &str| node.child_by_field_name(name);
        let has_lines = matches!(
            node.kind(),
            "function_definition"
                | "if_statement"
                | "for_statement"
                | "for_range_loop"
                | "while_statement"
                | "do_statement"
                | "switch_statement"
                | "case_statement"
                | "compound_statement"
                | "struct_specifier"
                | "union_specifier"
                | "class_specifier"
                | "namespace_definition"
                | "linkage_specification"
                | "template_declaration"
                | "type_definition"
                | "preproc_if"
                | "preproc_ifdef"
                | "preproc_else"
                | "preproc_elif"
                | "preproc_elifdef"
        );
        if node.has_error() && !has_lines {
            return None;
        }
        match node.kind() {
            "comment" => {
                self.set(block, Kind::Comment);
                self.add_field(block, msg("Comment"), node.byte_range(), Control::Code);
            }
            "preproc_include" => {
                let path = field("path")?;
                self.set(block, Kind::Include);
                self.add_field(block, msg("Header"), path.byte_range(), Control::Plain);
            }
            "preproc_def" => {
                let (name, value) = (field("name")?, field("value")?);
                self.set(block, Kind::Define);
                self.add_field(block, msg("Name"), name.byte_range(), Control::Name);
                self.add_field(block, msg("Value"), value.byte_range(), Control::Plain);
            }
            "preproc_if" | "preproc_ifdef" | "preproc_elif" | "preproc_elifdef"
            | "preproc_else" => self.condition(node, block)?,
            "template_declaration" => {
                let target = inside(node).pop()?;
                if !matches!(
                    target.kind(),
                    "function_definition" | "class_specifier" | "struct_specifier"
                ) {
                    return None;
                }
                return self.fill(target, block);
            }
            "function_definition" => self.function(node, block)?,
            "struct_specifier" | "union_specifier" | "class_specifier" => {
                self.record(node, field("name"), block)?;
            }
            "enum_specifier" => {
                let (name, body) = (field("name")?, field("body")?);
                self.set(block, Kind::Enum);
                self.add_field(block, msg("Name"), name.byte_range(), Control::Name);
                self.values(msg("Items"), block, body);
            }
            "type_definition" => {
                let (of, name) = (field("type")?, field("declarator")?);
                if name.kind() != "type_identifier" {
                    return None;
                }
                match of.kind() {
                    "enum_specifier" => {
                        let body = of.child_by_field_name("body")?;
                        self.set(block, Kind::Enum);
                        self.add_field(block, msg("Name"), name.byte_range(), Control::Name);
                        self.values(msg("Items"), block, body);
                    }
                    "struct_specifier" | "union_specifier" => {
                        self.record(of, Some(name), block)?;
                    }
                    _ => return None,
                }
            }
            "namespace_definition" => {
                let body = field("body")?;
                self.set(block, Kind::Namespace);
                if let Some(name) = field("name") {
                    self.add_field(block, msg("Name"), name.byte_range(), Control::Name);
                }
                self.body("", block, body);
            }
            "linkage_specification" => {
                let (value, body) = (field("value")?, field("body")?);
                if body.kind() != "declaration_list" {
                    return None;
                }
                self.set(block, Kind::Namespace);
                self.add_field(block, msg("Language"), value.byte_range(), Control::Plain);
                self.body("", block, body);
            }
            "declaration" | "field_declaration" => self.declaration(node, block)?,
            "expression_statement" => self.expression(node, block)?,
            "return_statement" => {
                self.set(block, Kind::Return);
                if let Some(value) = inside(node).first() {
                    self.add_value(block, msg("Value"), *value);
                }
            }
            "break_statement" => self.set(block, Kind::Break),
            "continue_statement" => self.set(block, Kind::Continue),
            "compound_statement" => {
                self.set(block, Kind::Scope);
                self.body("", block, node);
            }
            "if_statement" => {
                let (test, then) = (field("condition")?, field("consequence")?);
                self.set(block, Kind::If);
                self.add_test(block, test);
                self.body(msg("Then"), block, then);
                if let Some(other) = field("alternative") {
                    let other = match other.kind() {
                        "else_clause" => inside(other).pop()?,
                        _ => other,
                    };
                    self.body(msg("Else"), block, other);
                }
            }
            "while_statement" | "switch_statement" => {
                let (test, body) = (field("condition")?, field("body")?);
                let kind = match node.kind() {
                    "while_statement" => Kind::While,
                    _ => Kind::Switch,
                };
                self.set(block, kind);
                self.add_test(block, test);
                self.body("", block, body);
            }
            "do_statement" => {
                let (body, test) = (field("body")?, field("condition")?);
                self.set(block, Kind::Do);
                self.body("", block, body);
                self.add_test(block, test);
            }
            "case_statement" => self.case(node, block)?,
            "for_statement" => self.count(node, block)?,
            "for_range_loop" => {
                let (name, right) = (field("declarator")?, field("right")?);
                let name = simple_name(name)?;
                let (first, body) = (field("type")?, field("body")?);
                if field("initializer").is_some() {
                    return None;
                }
                let open = self.text[node.start_byte()..first.start_byte()].rfind('(')?;
                let kind = node.start_byte() + open + 1..name.start_byte();
                self.set(block, Kind::Each);
                self.add_field(block, msg("Type"), kind, Control::Type);
                self.add_field(block, msg("Name"), name.byte_range(), Control::Name);
                self.add_value(block, msg("In"), right);
                self.body("", block, body);
            }
            _ => return None,
        }
        Some(())
    }

    fn condition(&mut self, node: Node, block: usize) -> Option<()> {
        let field = |name: &str| node.child_by_field_name(name);
        let first = &self.text[node.byte_range()];
        let head = first.lines().next()?;
        // A line that goes on in the next one is rare here.
        if head.ends_with('\\') {
            return None;
        }
        let start = node.start_byte();
        let words = start..start + head.len();
        let end = match field("alternative") {
            Some(other) => other.start_byte(),
            None => start + first.rfind("#endif").unwrap_or(first.len()),
        };
        let known = ["name", "condition", "alternative"].map(field);
        let nodes: Vec<_> = children(node)
            .into_iter()
            .filter(|child| {
                !known.contains(&Some(*child))
                    && child.start_byte() >= words.end
                    && child.end_byte() <= end + 1
            })
            .collect();
        let role = match self.program.blocks[block].home {
            Home::List(list, _) => self.program.lists[list].role,
            Home::Input(_) => return None,
        };
        self.set(block, Kind::Condition);
        self.add_field(block, msg("Condition"), words.clone(), Control::Plain);
        self.lines(role, "", words.end..end, true, Some(block), &nodes);
        if let Some(other) = field("alternative") {
            let range = other.start_byte()..other.end_byte();
            self.lines(role, msg("Else"), range, false, Some(block), &[other]);
        }
        Some(())
    }

    fn function(&mut self, node: Node, block: usize) -> Option<()> {
        let body = node.child_by_field_name("body")?;
        let whole = function_of(node.child_by_field_name("declarator")?)?;
        let name = whole.child_by_field_name("declarator")?;
        let parameters = whole.child_by_field_name("parameters")?;
        if whole.has_error() || body.kind() != "compound_statement" {
            return None;
        }
        // A template begins before the function.
        let start = self.program.blocks[block].range.start;
        self.set(block, Kind::Function);
        if !self.text[start..name.start_byte()].trim().is_empty() {
            self.add_field(
                block,
                msg("Returns"),
                start..name.start_byte(),
                Control::Type,
            );
        }
        let control = match name.kind() {
            "identifier" | "field_identifier" => Control::Name,
            _ => Control::Plain,
        };
        self.add_field(block, msg("Name"), name.byte_range(), control);
        self.parameters(block, parameters);
        let rest = self.trim(parameters.end_byte()..body.start_byte());
        if !rest.is_empty() {
            self.add_field(block, msg("Also"), rest, Control::Plain);
        }
        self.body("", block, body);
        Some(())
    }

    fn record(&mut self, node: Node, name: Option<Node>, block: usize) -> Option<()> {
        let (name, body) = (name?, node.child_by_field_name("body")?);
        self.set(block, Kind::Record);
        let word =
            node.start_byte()..node.start_byte() + self.words(node).find([' ', '{', '\n'])?;
        self.add_field(block, msg("Kind"), word, Control::Plain);
        self.add_field(block, msg("Name"), name.byte_range(), Control::Name);
        let rest = match name.end_byte() < body.start_byte() {
            true => self.trim(name.end_byte()..body.start_byte()),
            false => 0..0,
        };
        if !rest.is_empty() {
            self.add_field(block, msg("Also"), rest, Control::Plain);
        }
        self.body("", block, body);
        Some(())
    }

    fn declaration(&mut self, node: Node, block: usize) -> Option<()> {
        let mut cursor = node.walk();
        let mut declarators = node.children_by_field_name("declarator", &mut cursor);
        let whole = declarators.next()?;
        if declarators.next().is_some() {
            return None;
        }
        let name = simple_name(whole)?;
        let kind = self.trim(node.start_byte()..name.start_byte());
        if kind.is_empty() || self.text[kind.clone()].contains(['{', ';', '(']) {
            return None;
        }
        let mut sizes = Vec::new();
        let mut part = whole;
        while let Some(inner) = part.child_by_field_name("declarator") {
            if part.kind() == "array_declarator" {
                sizes.push(inner.end_byte()..part.end_byte());
            }
            part = inner;
        }
        sizes.reverse();
        for size in &mut sizes {
            let words = &self.text[size.clone()];
            let open = size.start + words.find('[')? + 1;
            *size = open..size.end - 1;
        }
        self.set(
            block,
            match sizes.is_empty() {
                true => Kind::Variable,
                false => Kind::Array,
            },
        );
        self.add_field(block, msg("Type"), kind, Control::Type);
        self.add_field(block, msg("Name"), name.byte_range(), Control::Name);
        for size in sizes {
            self.add_field(block, msg("Size"), size, Control::Plain);
        }
        let value = match whole.kind() {
            "init_declarator" => whole.child_by_field_name("value"),
            _ => node.child_by_field_name("default_value"),
        };
        match value {
            Some(value) if value.kind() == "argument_list" => {
                self.values(msg("Values"), block, value);
            }
            Some(value) => self.add_value(block, msg("Value"), value),
            None => {}
        }
        // Something such as the bits of a field.
        let end = value.map_or(whole.end_byte(), |value| value.end_byte());
        let rest = self.program.blocks[block].range.end;
        let rest = self.trim(end..rest.max(end));
        if !matches!(&self.text[rest.clone()], "" | ";") {
            let rest = rest.start..rest.end - usize::from(self.text[rest.clone()].ends_with(';'));
            self.add_field(block, msg("Also"), rest, Control::Plain);
        }
        Some(())
    }

    /// What is changed: a whole expression, or an item of an array.
    fn target(&mut self, block: usize, node: Node) {
        if let Some((array, index)) = self.item(node) {
            self.add_value(block, msg("Array"), array);
            self.add_value(block, msg("Item"), index);
        } else {
            self.add_field(block, msg("Target"), node.byte_range(), Control::Plain);
        }
    }

    fn item<'b>(&self, node: Node<'b>) -> Option<(Node<'b>, Node<'b>)> {
        if node.kind() != "subscript_expression" {
            return None;
        }
        let array = node.child_by_field_name("argument")?;
        let index = node
            .child_by_field_name("index")
            .or_else(|| node.child_by_field_name("indices"))?;
        if index.kind() != "subscript_argument_list" {
            return Some((array, index));
        }
        match inside(index).as_slice() {
            [index] => Some((array, *index)),
            _ => None,
        }
    }

    fn expression(&mut self, node: Node, block: usize) -> Option<()> {
        let what = *inside(node).first()?;
        let field = |name: &str| what.child_by_field_name(name);
        match what.kind() {
            "call_expression" => {
                let (name, values) = (field("function")?, field("arguments")?);
                if values.kind() != "argument_list" {
                    return None;
                }
                let kind = match self.words(name) {
                    "printf" | "puts" | "std::printf" | "std::puts" => Kind::Print,
                    "scanf" | "std::scanf" => Kind::Read,
                    _ => Kind::Call,
                };
                self.set(block, kind);
                self.add_field(block, msg("Function"), name.byte_range(), Control::Plain);
                self.values(msg("Values"), block, values);
            }
            "assignment_expression" => {
                let (left, operator, right) = (field("left")?, field("operator")?, field("right")?);
                self.set(block, Kind::Assign);
                self.target(block, left);
                self.add_field(
                    block,
                    msg("Operator"),
                    operator.byte_range(),
                    Control::Operator,
                );
                self.add_value(block, msg("Value"), right);
            }
            "update_expression" => {
                let (target, operator) = (field("argument")?, field("operator")?);
                self.set(block, Kind::Change);
                self.target(block, target);
                self.add_field(
                    block,
                    msg("Operator"),
                    operator.byte_range(),
                    Control::Operator,
                );
            }
            "binary_expression" => self.stream(what, block)?,
            _ => return None,
        }
        Some(())
    }

    /// `std::cout << a << b;`
    fn stream(&mut self, node: Node, block: usize) -> Option<()> {
        let sign = self.words(node.child_by_field_name("operator")?);
        let mut values = Vec::new();
        let mut from = node;
        while from.kind() == "binary_expression"
            && self.words(from.child_by_field_name("operator")?) == sign
        {
            values.push(from.child_by_field_name("right")?);
            from = from.child_by_field_name("left")?;
        }
        values.reverse();
        let name = self.words(from).trim_start_matches("std::");
        let kind = match (name, sign) {
            ("cout" | "cerr" | "clog", "<<") => Kind::Print,
            ("cin", ">>") => Kind::Read,
            _ => return None,
        };
        self.set(block, kind);
        self.add_field(block, msg("Stream"), from.byte_range(), Control::Plain);
        let range = values[0].start_byte()..values[values.len() - 1].end_byte();
        let list = self.list(Role::Stream, msg("Values"), range, true, Some(block));
        for (index, value) in values.into_iter().enumerate() {
            let value = self.value(value, Home::List(list, index));
            self.program.lists[list].items.push(value);
        }
        Some(())
    }

    fn case(&mut self, node: Node, block: usize) -> Option<()> {
        let value = node.child_by_field_name("value");
        let from = value.map_or(node.start_byte(), |value| value.end_byte());
        let colon = from + self.text[from..node.end_byte()].find(':')? + 1;
        self.set(block, Kind::Case);
        if let Some(value) = value {
            self.add_value(block, msg("Value"), value);
        }
        let nodes: Vec<_> = children(node)
            .into_iter()
            .filter(|child| child.start_byte() >= colon)
            .collect();
        let range = colon..node.end_byte();
        self.lines(Role::Steps, "", range, true, Some(block), &nodes);
        Some(())
    }

    fn count(&mut self, node: Node, block: usize) -> Option<()> {
        let field = |name: &str| node.child_by_field_name(name);
        let body = field("body")?;
        let open = node.start_byte() + self.text[node.byte_range()].find('(')? + 1;
        let close = open + self.text[open..body.start_byte()].rfind(')')?;
        let (first, test, next) = (field("initializer"), field("condition"), field("update"));
        let counter = first
            .filter(|first| first.kind() == "declaration")
            .and_then(|first| {
                let mut cursor = first.walk();
                let mut all = first.children_by_field_name("declarator", &mut cursor);
                let whole = all.next().filter(|it| it.kind() == "init_declarator")?;
                if all.next().is_some() {
                    return None;
                }
                let name = whole.child_by_field_name("declarator")?;
                let value = whole.child_by_field_name("value")?;
                (name.kind() == "identifier").then_some((first, name, value))
            });
        let step = next
            .filter(|next| next.kind() == "update_expression")
            .and_then(|next| {
                Some((
                    next.child_by_field_name("argument")?,
                    next.child_by_field_name("operator")?,
                ))
            });
        self.set(block, Kind::For);
        if let (Some((first, name, value)), Some(test), Some((target, step))) =
            (counter, test, step)
            && self.words(name) == self.words(target)
        {
            let kind = first.start_byte()..name.start_byte();
            self.add_field(block, msg("Type"), kind, Control::Type);
            self.add_field(block, msg("Name"), name.byte_range(), Control::Name);
            self.add_value(block, msg("From"), value);
            self.add_value(block, msg("While"), test);
            self.add_field(block, msg("Operator"), step.byte_range(), Control::Operator);
        } else {
            self.add_field(block, msg("Loop"), open..close, Control::Plain);
        }
        self.body("", block, body);
        Some(())
    }

    fn value(&mut self, node: Node, home: Home) -> usize {
        let line = node.start_position().row + 1;
        let block = self.start(Kind::Expression, node.byte_range(), line, home);
        self.depth += 1;
        let is_simple = self.depth < DEEPEST && !node.has_error();
        if !is_simple || self.fill_value(node, block).is_none() {
            self.code(block);
        }
        self.depth -= 1;
        block
    }

    /// Only adds parts once it is clear that the value has a block of its own.
    fn fill_value(&mut self, node: Node, block: usize) -> Option<()> {
        let field = |name: &str| node.child_by_field_name(name);
        let whole = node.byte_range();
        match node.kind() {
            "number_literal" | "true" | "false" => {
                self.set(block, Kind::Number);
                self.add_field(block, msg("Number"), whole, Control::Value);
            }
            "string_literal" if self.words(node).starts_with('"') && whole.len() > 1 => {
                self.set(block, Kind::Text);
                // Spaces at its ends are a part of it.
                self.program.blocks[block].parts.push(Part::Field(Field {
                    label: msg("Text"),
                    range: whole.start + 1..whole.end - 1,
                    control: Control::Text,
                }));
            }
            "identifier" | "qualified_identifier" | "field_expression" | "this" => {
                self.set(block, Kind::Name);
                self.add_field(block, msg("Name"), whole, Control::Value);
            }
            "parenthesized_expression" => match inside(node).as_slice() {
                [value] => return self.fill_value(*value, block),
                _ => return None,
            },
            "call_expression" => {
                let (name, values) = (field("function")?, field("arguments")?);
                if values.kind() != "argument_list" {
                    return None;
                }
                self.set(block, Kind::Result);
                self.add_field(block, msg("Function"), name.byte_range(), Control::Plain);
                self.values(msg("Values"), block, values);
            }
            "initializer_list" => {
                self.set(block, Kind::List);
                self.values(msg("Items"), block, node);
            }
            "binary_expression" => {
                let (left, operator, right) = (field("left")?, field("operator")?, field("right")?);
                let sign = self.words(operator);
                let kinds = [Kind::Compare, Kind::Logic, Kind::Operation];
                let kind = kinds
                    .into_iter()
                    .find(|&kind| operators(kind).contains(&sign))?;
                self.set(block, kind);
                self.add_value(block, msg("Left"), left);
                self.add_field(
                    block,
                    msg("Operator"),
                    operator.byte_range(),
                    Control::Operator,
                );
                self.add_value(block, msg("Right"), right);
            }
            "unary_expression" | "pointer_expression" => {
                let (operator, value) = (field("operator")?, field("argument")?);
                if !operators(Kind::Unary).contains(&self.words(operator)) {
                    return None;
                }
                self.set(block, Kind::Unary);
                self.add_field(
                    block,
                    msg("Operator"),
                    operator.byte_range(),
                    Control::Operator,
                );
                self.add_value(block, msg("Value"), value);
            }
            "subscript_expression" => {
                let (array, index) = self.item(node)?;
                self.set(block, Kind::Lookup);
                self.add_value(block, msg("Array"), array);
                self.add_value(block, msg("Item"), index);
            }
            "conditional_expression" => {
                let (test, yes, no) = (
                    field("condition")?,
                    field("consequence")?,
                    field("alternative")?,
                );
                self.set(block, Kind::Choose);
                self.add_value(block, msg("If"), test);
                self.add_value(block, msg("Yes"), yes);
                self.add_value(block, msg("No"), no);
            }
            _ => return None,
        }
        Some(())
    }
}
