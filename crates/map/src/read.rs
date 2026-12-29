//! Reads what each source declares and uses. `link.rs` finds out later what a name of
//! another source means.

use clover_words::t;
use std::collections::HashMap;
use std::path::PathBuf;

use tree_sitter::{Language, Node, Parser};

use crate::declarations::{declared, documentation, parameters};
use crate::{Kind, LinkKind, Place, Source, Step, one_line, steps};

/// Nested deeper than this, a text isn't written by hand.
const DEEPEST: usize = 1_500;
/// A larger map would fill the memory before anyone could look at it.
const MOST: usize = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Shown(Kind),
    /// Only to find out what a call means.
    Field,
    Type,
}

#[derive(Debug)]
pub struct Declaration {
    /// With its namespaces and classes.
    pub name: String,
    pub what: What,
    pub place: Place,
    pub text: String,
    pub documentation: Option<String>,
    pub owner: Option<usize>,
    /// `static`, so other files can't mean it.
    pub is_internal: bool,
    /// `extern`, so it is somewhere else.
    pub is_external: bool,
    /// What a variable is or a function returns. For `using A = B`, it is B.
    pub type_name: Option<String>,
    pub value: Option<Value>,
    pub bases: Vec<String>,
    pub parameters: Vec<usize>,
    /// How many arguments it takes, at least and at most.
    pub arguments: (usize, Option<usize>),
    /// The types of its parameters, to tell functions of one name apart.
    pub signature: String,
    pub lambda: Option<usize>,
    pub steps: Vec<Step>,
}

/// An expression, as far as its type can be found.
#[derive(Clone, Debug)]
pub enum Value {
    Local(usize),
    Name(String),
    /// The object of a method.
    This,
    Member(Box<Value>, String, bool),
    Call(Box<Value>),
    Element(Box<Value>),
    Typed(String),
}

#[derive(Debug)]
pub enum Target {
    Known(usize),
    Name(String),
    /// Of an object, with whether it is a pointer.
    Member(Value, String, bool),
    /// The constructor of this type, if it has one.
    Constructor(String),
    /// Something that only a run shows.
    Expression(String),
}

#[derive(Debug)]
pub struct Use {
    pub from: usize,
    pub target: Target,
    pub kind: LinkKind,
    pub place: Place,
    pub arguments: Vec<Place>,
    /// The namespaces and classes around it.
    pub prefix: String,
}

#[derive(Debug, Default)]
pub struct Found {
    pub declarations: Vec<Declaration>,
    pub uses: Vec<Use>,
    /// For each source, what it includes.
    pub includes: Vec<Vec<String>>,
    /// For each source, the namespaces that it uses.
    pub usings: Vec<Vec<String>>,
    /// Sources of the same number are one text, like the cells of a notebook.
    pub groups: Vec<usize>,
    pub paths: Vec<PathBuf>,
    pub is_incomplete: bool,
}

pub fn place(node: Node, source: usize) -> Place {
    Place {
        source,
        start: node.start_byte(),
        end: node.end_byte(),
        line: node.start_position().row as u32 + 1,
    }
}

pub fn read(sources: &[Source]) -> Found {
    let mut found = Found {
        includes: vec![Vec::new(); sources.len()],
        usings: vec![Vec::new(); sources.len()],
        groups: vec![0; sources.len()],
        paths: sources.iter().map(|source| source.path.clone()).collect(),
        ..Found::default()
    };
    let mut parser = Parser::new();
    let mut notebooks: HashMap<&PathBuf, Vec<usize>> = HashMap::new();
    for (index, source) in sources.iter().enumerate() {
        found.groups[index] = index;
        match &source.cell {
            Some(cell) => notebooks.entry(&cell.notebook).or_default().push(index),
            None => read_group(&[index], sources, &mut parser, &mut found),
        }
    }
    let mut notebooks: Vec<_> = notebooks.into_values().collect();
    notebooks.sort();
    for mut cells in notebooks {
        let first = cells[0];
        for &cell in &cells {
            found.groups[cell] = first;
        }
        let order = |&index: &usize| {
            let cell = sources[index].cell.as_ref();
            cell.map(|cell| (!cell.declares, cell.number))
        };
        cells.sort_by_key(order);
        read_group(&cells, sources, &mut parser, &mut found);
    }
    found
}

fn read_group(group: &[usize], sources: &[Source], parser: &mut Parser, found: &mut Found) {
    let mut scopes = vec![HashMap::new()];
    for &index in group {
        let source = &sources[index];
        let language: Language = match source.is_cpp {
            true => tree_sitter_cpp::LANGUAGE.into(),
            false => tree_sitter_c::LANGUAGE.into(),
        };
        let tree = parser
            .set_language(&language)
            .ok()
            .and_then(|()| parser.parse(source.text.as_bytes(), None));
        let Some(tree) = tree else {
            found.is_incomplete = true;
            continue;
        };
        let root = tree.root_node();
        found.is_incomplete |= root.has_error();
        let mut reader = Reader {
            text: &source.text,
            source: index,
            is_cpp: source.is_cpp,
            found,
            scopes,
            owner: None,
            prefix: String::new(),
            depth: 0,
        };
        if let Some(cell) = source.cell.as_ref().filter(|cell| !cell.declares) {
            reader.start_cell(cell.number, root);
        }
        reader.visit_children(root);
        // Later cells see the variables of this one.
        scopes = reader.scopes;
    }
}

struct Reader<'a> {
    text: &'a str,
    source: usize,
    is_cpp: bool,
    found: &'a mut Found,
    /// The names that are known here, from the outermost block.
    scopes: Vec<HashMap<String, usize>>,
    owner: Option<usize>,
    prefix: String,
    depth: usize,
}

fn children<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn fields<'a>(node: Node<'a>, name: &str) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.children_by_field_name(name, &mut cursor).collect()
}

fn child_of_kind<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    children(node)
        .into_iter()
        .find(|child| child.kind() == kind)
}

/// Without what changes nothing about which class it is.
fn plain_type(text: &str) -> String {
    let words = text.split_whitespace();
    let is_noise = |word: &&str| {
        !matches!(
            *word,
            "const" | "struct" | "class" | "union" | "enum" | "static" | "volatile" | "typename"
        )
    };
    let text: Vec<_> = words.filter(is_noise).collect();
    text.join(" ")
}

impl<'a> Reader<'a> {
    fn str(&self, node: Node) -> &'a str {
        &self.text[node.byte_range()]
    }

    fn name(&self, node: Node) -> String {
        self.str(node).split_whitespace().collect()
    }

    fn storage(&self, node: Node, word: &str) -> bool {
        let mut words = children(node).into_iter();
        words.any(|it| it.kind() == "storage_class_specifier" && self.str(it) == word)
    }

    fn local(&self, name: &str) -> Option<usize> {
        let scopes = self.scopes.iter().rev();
        scopes.filter_map(|scope| scope.get(name)).next().copied()
    }

    fn declare(&mut self, what: What, name: String, at: Node, text: String) -> usize {
        self.found.declarations.push(Declaration {
            name,
            what,
            place: place(at, self.source),
            text,
            documentation: None,
            owner: None,
            is_internal: false,
            is_external: false,
            type_name: None,
            value: None,
            bases: Vec::new(),
            parameters: Vec::new(),
            arguments: (0, None),
            signature: String::new(),
            lambda: None,
            steps: Vec::new(),
        });
        self.found.declarations.len() - 1
    }

    fn start_cell(&mut self, number: usize, root: Node) {
        let what = What::Shown(Kind::Cell);
        let cell = self.declare(what, t!("Cell {number}", number), root, String::new());
        let declaration = &mut self.found.declarations[cell];
        declaration.place.end = declaration.place.start;
        declaration.steps = steps::read(root, self.source);
        self.owner = Some(cell);
        self.scopes.push(HashMap::new());
    }

    /// Reads something with an own block of names.
    fn nested(&mut self, read: impl FnOnce(&mut Self)) {
        let depth = self.scopes.len();
        self.scopes.push(HashMap::new());
        read(self);
        self.scopes.truncate(depth);
    }

    /// Reads something that belongs to another function, class or namespace.
    fn inside(&mut self, owner: Option<usize>, prefix: String, read: impl FnOnce(&mut Self)) {
        let before = (self.owner, std::mem::replace(&mut self.prefix, prefix));
        self.owner = owner;
        read(self);
        (self.owner, self.prefix) = before;
    }

    fn visit_children(&mut self, node: Node) {
        for child in children(node) {
            self.visit(child);
        }
    }

    fn visit(&mut self, node: Node) {
        if self.depth > DEEPEST || self.found.uses.len() + self.found.declarations.len() > MOST {
            self.found.is_incomplete = true;
            return;
        }
        self.depth += 1;
        self.visit_known(node);
        self.depth -= 1;
    }

    fn visit_known(&mut self, node: Node) {
        let field = |name: &str| node.child_by_field_name(name);
        match node.kind() {
            "preproc_include" => {
                if let Some(path) = field("path") {
                    let path = self.str(path).trim_matches(['<', '>', '"']).to_owned();
                    self.found.includes[self.source].push(path);
                }
            }
            "preproc_def" | "preproc_function_def" => {
                if let Some(name) = field("name") {
                    let text = one_line(self.str(node));
                    let what = What::Shown(Kind::Macro);
                    let it = self.declare(what, self.name(name), name, text);
                    self.found.declarations[it].documentation = documentation(node, self.text);
                }
            }
            "preproc_if" | "preproc_ifdef" | "preproc_elif" | "preproc_elifdef" => {
                let skipped = [field("condition"), field("name")];
                for child in children(node) {
                    if !skipped.contains(&Some(child)) {
                        self.visit(child);
                    }
                }
            }
            "namespace_definition" => {
                let name = field("name").map(|name| self.name(name) + "::");
                let prefix = self.prefix.clone() + &name.unwrap_or_default();
                if let Some(body) = field("body") {
                    self.inside(self.owner, prefix, |this| this.visit_children(body));
                }
            }
            "using_declaration" => {
                let is_space = self.str(node).contains("namespace");
                if let Some(name) = node.named_child(0).filter(|_| is_space) {
                    let name = self.name(name);
                    self.found.usings[self.source].push(name);
                }
            }
            "alias_declaration" => {
                if let Some((name, value)) = field("name").zip(field("type")) {
                    let alias = self.prefix.clone() + &self.name(name);
                    let text = one_line(self.str(node));
                    let it = self.declare(What::Type, alias, name, text);
                    let value = plain_type(self.str(value));
                    self.found.declarations[it].type_name = Some(value);
                }
            }
            "class_specifier" | "struct_specifier" | "union_specifier" => {
                self.read_class(node, None);
            }
            "type_definition" => self.read_typedef(node),
            "function_definition" => self.read_function(node),
            "declaration" | "field_declaration" => self.read_declaration(node),
            "lambda_expression" => {
                let lambda = self.read_lambda(node, None);
                self.add(Target::Known(lambda), LinkKind::Use, node, Vec::new());
            }
            "compound_statement" | "for_statement" | "if_statement" | "while_statement"
            | "switch_statement" => self.nested(|this| this.visit_children(node)),
            "for_range_loop" => self.nested(|this| {
                if let Some(right) = field("right") {
                    this.visit(right);
                }
                this.read_declaration(node);
                if let Some(body) = field("body") {
                    this.visit(body);
                }
            }),
            "catch_clause" => self.nested(|this| {
                for parameter in field("parameters").map(children).unwrap_or_default() {
                    this.read_declaration(parameter);
                }
                if let Some(body) = field("body") {
                    this.visit(body);
                }
            }),
            "call_expression" => self.read_call(node),
            "new_expression" => {
                if let Some(name) = field("type") {
                    let target = Target::Constructor(plain_type(self.str(name)));
                    let arguments = field("arguments").map(|it| self.arguments(it));
                    self.add(target, LinkKind::Call, name, arguments.unwrap_or_default());
                }
                if let Some(arguments) = field("arguments") {
                    self.visit(arguments);
                }
            }
            "compound_literal_expression" => {
                if let Some(name) = field("type").filter(|_| self.is_cpp) {
                    let target = Target::Constructor(plain_type(self.str(name)));
                    self.add(target, LinkKind::Call, name, Vec::new());
                }
                if let Some(value) = field("value") {
                    self.visit(value);
                }
            }
            "field_expression" => {
                if let Some(object) = field("argument") {
                    self.visit(object);
                }
            }
            "identifier" | "qualified_identifier" | "template_function" => {
                let kind = access(node, self);
                let target = self.target(node);
                self.add(target, kind, node, Vec::new());
            }
            // Nothing in them runs, or nobody could say what they mean.
            "comment"
            | "parameter_list"
            | "template_parameter_list"
            | "type_descriptor"
            | "enum_specifier"
            | "attribute_declaration"
            | "attribute_specifier"
            | "concept_definition"
            | "requires_clause"
            | "string_literal"
            | "char_literal"
            | "preproc_call"
            | "friend_declaration" => {}
            _ => self.visit_children(node),
        }
    }

    fn target(&self, node: Node) -> Target {
        let node = match node.kind() {
            "template_function" => node.child_by_field_name("name").unwrap_or(node),
            _ => node,
        };
        let name = without_template(&self.name(node));
        match self.local(&name) {
            Some(local) => Target::Known(local),
            None => Target::Name(name),
        }
    }

    fn add(&mut self, target: Target, kind: LinkKind, at: Node, arguments: Vec<Place>) {
        let Some(from) = self.owner else { return };
        self.found.uses.push(Use {
            from,
            target,
            kind,
            place: place(at, self.source),
            arguments,
            prefix: self.prefix.clone(),
        });
    }

    fn arguments(&self, list: Node) -> Vec<Place> {
        let all = children(list).into_iter();
        let all = all.filter(|it| it.kind() != "comment");
        all.map(|it| place(it, self.source)).collect()
    }

    fn read_call(&mut self, node: Node) {
        let list = node.child_by_field_name("arguments");
        let arguments = list.map(|list| self.arguments(list)).unwrap_or_default();
        let Some(mut called) = node.child_by_field_name("function") else {
            return self.visit_children(node);
        };
        // `(*run)(1)` and `table[2](1)` lead to the variable.
        let mut is_direct = true;
        loop {
            let inner = match called.kind() {
                "parenthesized_expression" => called.named_child(0),
                "pointer_expression" => {
                    is_direct = false;
                    called.child_by_field_name("argument")
                }
                "subscript_expression" => {
                    is_direct = false;
                    if let Some(index) = called
                        .child_by_field_name("indices")
                        .or(called.child_by_field_name("index"))
                    {
                        self.visit(index);
                    }
                    called.child_by_field_name("argument")
                }
                _ => None,
            };
            match inner {
                Some(inner) => called = inner,
                None => break,
            }
        }
        let kind = match is_direct {
            true => LinkKind::Call,
            false => LinkKind::PointerCall,
        };
        match called.kind() {
            "identifier" | "qualified_identifier" | "template_function" => {
                let target = self.target(called);
                self.add(target, kind, called, arguments);
            }
            "field_expression" => {
                let field = called.child_by_field_name("field");
                let object = called.child_by_field_name("argument");
                if let Some((field, object)) = field.zip(object) {
                    let name = without_template(&self.name(field));
                    let is_pointer = self.is_arrow(called);
                    let target = match self.value(object) {
                        Some(object) => Target::Member(object, name, is_pointer),
                        None => Target::Expression(name),
                    };
                    self.add(target, kind, field, arguments);
                    self.visit(object);
                }
            }
            "lambda_expression" => {
                let lambda = self.read_lambda(called, None);
                self.add(Target::Known(lambda), LinkKind::Call, called, arguments);
            }
            "primitive_type" | "type_identifier" | "sized_type_specifier" => {}
            _ => {
                let target = Target::Expression(one_line(self.str(called)));
                self.add(target, LinkKind::PointerCall, called, arguments);
                self.visit(called);
            }
        }
        if let Some(list) = list {
            self.visit(list);
        }
    }

    fn is_arrow(&self, field_expression: Node) -> bool {
        let operator = field_expression.child_by_field_name("operator");
        operator.is_some_and(|it| self.str(it) == "->")
    }

    /// What is needed to find the type of an expression later.
    fn value(&self, node: Node) -> Option<Value> {
        let field = |name: &str| node.child_by_field_name(name);
        Some(match node.kind() {
            "identifier" | "qualified_identifier" | "template_function" => {
                match self.target(node) {
                    Target::Known(local) => Value::Local(local),
                    Target::Name(name) => Value::Name(name),
                    _ => return None,
                }
            }
            "this" => Value::This,
            "field_expression" => {
                let object = self.value(field("argument")?)?;
                let name = self.name(field("field")?);
                Value::Member(Box::new(object), name, self.is_arrow(node))
            }
            "call_expression" => Value::Call(Box::new(self.value(field("function")?)?)),
            "subscript_expression" => Value::Element(Box::new(self.value(field("argument")?)?)),
            "parenthesized_expression" => self.value(node.named_child(0)?)?,
            "pointer_expression" => self.value(field("argument")?)?,
            "cast_expression" | "new_expression" | "compound_literal_expression" => {
                Value::Typed(plain_type(self.str(field("type")?)))
            }
            _ => return None,
        })
    }

    fn read_class(&mut self, node: Node, other_name: Option<String>) {
        let name = node.child_by_field_name("name");
        let Some(body) = node.child_by_field_name("body") else {
            return;
        };
        let own = name.map(|name| without_template(&self.name(name)));
        let Some(name_text) = own.or(other_name) else {
            // Without a name, nobody can call its functions by it.
            return;
        };
        let full = self.prefix.clone() + &name_text;
        let text = one_line(&self.text[node.start_byte()..body.start_byte()]);
        let class = self.declare(What::Type, full.clone(), name.unwrap_or(node), text);
        let bases = child_of_kind(node, "base_class_clause");
        let bases = bases.map(children).unwrap_or_default().into_iter();
        let bases = bases.filter(|it| {
            matches!(
                it.kind(),
                "type_identifier" | "qualified_identifier" | "template_type"
            )
        });
        let bases = bases.map(|it| self.name(it)).collect();
        self.found.declarations[class].bases = bases;
        // Variables of the function around it aren't known inside.
        let scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
        self.inside(None, full + "::", |this| this.visit_children(body));
        self.scopes = scopes;
    }

    fn read_typedef(&mut self, node: Node) {
        let Some(inner) = node.child_by_field_name("type") else {
            return;
        };
        let names = fields(node, "declarator").into_iter();
        let names: Vec<_> = names.filter_map(declared).collect();
        let first = names.first().and_then(|it| it.names.first());
        let first = first.map(|name| self.name(*name));
        let has_name = inner.child_by_field_name("name").is_some();
        if inner.child_by_field_name("body").is_some() {
            self.read_class(inner, first.clone());
        }
        for name in names.iter().flat_map(|it| &it.names) {
            let own = self.name(*name);
            if !has_name && Some(&own) == first.as_ref() {
                continue;
            }
            let target = inner.child_by_field_name("name").unwrap_or(inner);
            let target = plain_type(self.str(target));
            if target == own {
                continue;
            }
            let full = self.prefix.clone() + &own;
            let it = self.declare(What::Type, full, *name, one_line(self.str(node)));
            self.found.declarations[it].type_name = Some(target);
        }
    }

    fn type_of(&mut self, node: Node) -> Option<String> {
        let node = node.child_by_field_name("type")?;
        self.visit(node);
        let name = node.child_by_field_name("name");
        let is_class = node.kind().ends_with("_specifier");
        let node = name.filter(|_| is_class).unwrap_or(node);
        Some(plain_type(self.str(node)))
    }

    fn read_declaration(&mut self, node: Node) {
        let is_field = node.kind() == "field_declaration";
        let is_parameter = node.kind().contains("parameter_declaration");
        let type_name = self.type_of(node);
        let is_internal = self.storage(node, "static");
        let is_external = self.storage(node, "extern");
        for child in fields(node, "declarator") {
            let Some(it) = declared(child) else { continue };
            for size in &it.sizes {
                self.visit(*size);
            }
            // `Ship ship(crew);` looks like a function until someone knows `crew`.
            let is_variable = self.owner.is_some()
                && it.parameters.is_some_and(|parameters| {
                    let known = children(parameters);
                    let is_known = |it: &Node| self.local(&self.name(*it)).is_some();
                    !known.is_empty() && known.iter().all(is_known)
                });
            let head = &self.text[node.start_byte()..child.start_byte()];
            let head = head
                .rsplit_once('(')
                .filter(|_| node.kind() == "for_range_loop");
            let head = match head {
                Some((_, head)) => head,
                None => &self.text[node.start_byte()..child.start_byte()],
            };
            let head = match node.child_by_field_name("type") {
                // The members of a class aren't a part of what is declared here.
                Some(class) if class.child_by_field_name("body").is_some() => {
                    type_name.clone().unwrap_or_default() + " "
                }
                _ => head.to_owned(),
            };
            let text = one_line(&(head + self.str(child)));
            for name in &it.names {
                let own = self.name(*name);
                if let Some(list) = it.parameters.filter(|_| !is_variable) {
                    let full = self.prefix.clone() + &own;
                    let what = What::Shown(Kind::Prototype);
                    let prototype = self.declare(what, full, *name, text.clone());
                    let note = documentation(node, self.text);
                    let takes = parameters(list, self.text, self.is_cpp);
                    let declaration = &mut self.found.declarations[prototype];
                    declaration.documentation = note;
                    declaration.type_name = type_name.clone();
                    declaration.is_internal = is_internal && !is_field;
                    declaration.arguments = takes.arguments;
                    declaration.signature = takes.signature;
                    continue;
                }
                let owner = self.owner.filter(|_| !is_field && !is_external);
                let what = match owner {
                    _ if is_field => What::Field,
                    None => What::Shown(Kind::Global),
                    Some(_) if is_parameter => What::Shown(Kind::Parameter),
                    Some(_) => What::Shown(Kind::Local),
                };
                let full = match owner {
                    Some(_) => own.clone(),
                    None => self.prefix.clone() + &own,
                };
                let variable = self.declare(what, full, *name, text.clone());
                let note = documentation(node, self.text);
                let declaration = &mut self.found.declarations[variable];
                declaration.documentation = note;
                declaration.owner = owner;
                declaration.is_internal = is_internal && !is_field;
                declaration.type_name = type_name.clone();
                let value = child
                    .child_by_field_name("value")
                    .or(node.child_by_field_name("default_value"));
                declaration.is_external = is_external && value.is_none();
                if node.kind() == "for_range_loop" {
                    let all = node.child_by_field_name("right");
                    let all = all.and_then(|all| self.value(all));
                    let one = all.map(|all| Value::Element(Box::new(all)));
                    self.found.declarations[variable].value = one;
                }
                if let Some(owner) = owner.filter(|_| is_parameter) {
                    self.found.declarations[owner].parameters.push(variable);
                }
                self.read_value(variable, value, child, owner, is_field, is_parameter);
                if owner.is_some()
                    && let Some(scope) = self.scopes.last_mut()
                {
                    scope.insert(own, variable);
                }
            }
        }
    }

    /// What a new variable starts with.
    fn read_value(
        &mut self,
        variable: usize,
        value: Option<Node>,
        declarator: Node,
        owner: Option<usize>,
        is_field: bool,
        is_parameter: bool,
    ) {
        // What a global variable starts with belongs to nobody else.
        let from = match owner {
            _ if is_field => None,
            Some(owner) => Some(owner),
            None => Some(variable),
        };
        let type_name = self.found.declarations[variable].type_name.clone();
        let is_object = matches!(declarator.kind(), "identifier" | "init_declarator");
        self.inside(from, self.prefix.clone(), |this| {
            if this.is_cpp && is_object && !is_parameter {
                let list = value.filter(|it| it.kind().ends_with("_list"));
                let arguments = list.map(|list| this.arguments(list)).unwrap_or_default();
                let is_new = value.is_none() || list.is_some();
                if let Some(type_name) = type_name.filter(|it| is_new && it != "auto") {
                    let target = Target::Constructor(type_name);
                    this.add(target, LinkKind::Call, declarator, arguments);
                }
            }
            let Some(value) = value else { return };
            if value.kind() == "lambda_expression" {
                let name = this.found.declarations[variable].name.clone();
                // It can call itself in C++23.
                let lambda = this.read_lambda(value, Some(name));
                this.found.declarations[variable].lambda = Some(lambda);
                this.add(Target::Known(lambda), LinkKind::Use, value, Vec::new());
                return;
            }
            this.found.declarations[variable].value = this.value(value);
            this.visit(value);
        });
    }

    fn read_function(&mut self, node: Node) {
        let type_name = self.type_of(node);
        let it = node.child_by_field_name("declarator").and_then(declared);
        let Some((name, list)) = it.and_then(|it| it.names.first().copied().zip(it.parameters))
        else {
            // A macro around it can hide what it is.
            self.found.is_incomplete = true;
            return self.visit_children(node);
        };
        let body = node
            .child_by_field_name("body")
            .or(child_of_kind(node, "try_statement"));
        let end = body.map_or(node.end_byte(), |body| body.start_byte());
        let text = one_line(&self.text[node.start_byte()..end]);
        let full = self.prefix.clone() + &without_template(&self.name(name));
        let around = full.rfind("::").map_or("", |at| &full[..at + 2]).to_owned();
        let function = self.declare(What::Shown(Kind::Function), full, name, text);
        let is_internal = self.storage(node, "static") && self.prefix.is_empty();
        let note = documentation(node, self.text);
        let steps = body.map(|body| steps::read(body, self.source));
        let takes = parameters(list, self.text, self.is_cpp);
        let declaration = &mut self.found.declarations[function];
        declaration.is_internal = is_internal;
        declaration.type_name = type_name;
        declaration.documentation = note;
        declaration.steps = steps.unwrap_or_default();
        declaration.arguments = takes.arguments;
        declaration.signature = takes.signature;
        let scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
        self.inside(Some(function), around, |this| {
            for parameter in children(list) {
                this.read_declaration(parameter);
            }
            for list in children(node) {
                if list.kind() == "field_initializer_list" {
                    this.visit_children(list);
                }
            }
            if let Some(body) = body {
                this.visit(body);
            }
        });
        self.scopes = scopes;
    }

    /// Its code runs somewhere else, so it is a function of its own.
    fn read_lambda(&mut self, node: Node, name: Option<String>) -> usize {
        let body = node.child_by_field_name("body");
        let end = body.map_or(node.end_byte(), |body| body.start_byte());
        let text = one_line(&self.text[node.start_byte()..end]);
        let line = node.start_position().row + 1;
        let name = name.unwrap_or_else(|| format!("lambda, line {line}"));
        let lambda = self.declare(What::Shown(Kind::Lambda), name, node, text);
        let declaration = &mut self.found.declarations[lambda];
        declaration.place.end = declaration.place.start + (end - node.start_byte());
        if let Some(body) = body {
            self.found.declarations[lambda].steps = steps::read(body, self.source);
        }
        if let Some(captures) = node.child_by_field_name("captures") {
            self.visit_children(captures);
        }
        let parameters = node
            .child_by_field_name("declarator")
            .and_then(|it| it.child_by_field_name("parameters"));
        self.nested(|this| {
            this.inside(Some(lambda), this.prefix.clone(), |this| {
                for parameter in parameters.map(children).unwrap_or_default() {
                    this.read_declaration(parameter);
                }
                if let Some(body) = body {
                    this.visit(body);
                }
            });
        });
        lambda
    }
}

/// `list<int>::add<3>` is found as `list::add`.
pub fn without_template(name: &str) -> String {
    if name.contains("operator") {
        return name.to_owned();
    }
    let mut depth = 0_usize;
    let mut plain = String::new();
    for letter in name.chars() {
        match letter {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            letter if depth == 0 => plain.push(letter),
            _ => {}
        }
    }
    plain
}

/// What happens to a variable where it is named.
fn access(node: Node, reader: &Reader) -> LinkKind {
    let mut node = node;
    while let Some(parent) = node.parent() {
        let is = |field: &str| parent.child_by_field_name(field) == Some(node);
        match parent.kind() {
            "parenthesized_expression" => {}
            "subscript_expression" | "field_expression" if is("argument") => {}
            "pointer_expression" => {
                let operator = parent.child_by_field_name("operator");
                if operator.is_some_and(|it| reader.str(it) == "&") {
                    return LinkKind::Address;
                }
            }
            "assignment_expression" if is("left") => return LinkKind::Write,
            "update_expression" => return LinkKind::Write,
            _ => return LinkKind::Use,
        }
        node = parent;
    }
    LinkKind::Use
}
