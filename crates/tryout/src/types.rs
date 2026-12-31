//! Which structures, enums and other names for types a program has. The text comes from the
//! compiler, with everything that the file includes, or is the file itself.

use std::collections::HashMap;

use tree_sitter::{Node, Parser, Tree};

/// A type as it is written at one place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Use {
    /// Without `const` and stars. In C, a structure has its word before it: `struct point`.
    pub base: String,
    /// Where names are looked for first, such as `a::b`.
    pub scope: String,
    pub stars: usize,
    pub arrays: usize,
    pub is_const: bool,
    /// How many `&` it has.
    pub ampersands: usize,
    /// A pointer to a function, or something else that nobody can type.
    pub is_odd: bool,
}

#[derive(Clone, Debug)]
pub struct Field {
    /// Empty for a structure without a name, whose fields belong to the one around it.
    pub name: String,
    pub is: Use,
    pub is_private: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Structure {
    pub fields: Vec<Field>,
    /// What each constructor that everyone can call takes, and how many of these it needs.
    pub constructors: Vec<(Vec<Field>, usize)>,
    /// Someone wrote one, so there is none without values by itself.
    pub has_constructor: bool,
    pub bases: Vec<Use>,
    pub is_union: bool,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Structure(Structure),
    /// Its names as code has to write them.
    Enum(Vec<String>),
    Alias(Use),
}

#[derive(Clone, Debug, Default)]
pub struct Types {
    known: HashMap<String, Kind>,
    is_cpp: bool,
}

pub(crate) fn parse(text: &str, is_cpp: bool) -> Option<Tree> {
    let mut parser = Parser::new();
    let language = match is_cpp {
        true => tree_sitter_cpp::LANGUAGE,
        false => tree_sitter_c::LANGUAGE,
    };
    parser.set_language(&language.into()).ok()?;
    parser.parse(text, None)
}

pub(crate) fn joined(scope: &str, name: &str) -> String {
    match scope.is_empty() || name.starts_with("::") {
        true => name.trim_start_matches("::").to_owned(),
        false => format!("{scope}::{name}"),
    }
}

/// The children that are at the top of a file or a namespace, whatever is around them.
pub(crate) fn at_top<'a>(
    node: Node<'a>,
    scope: &str,
    text: &str,
    found: &mut Vec<(Node<'a>, String)>,
) {
    for child in node.named_children(&mut node.walk()) {
        match child.kind() {
            "namespace_definition" => {
                let name = child.child_by_field_name("name");
                let name = name.map_or("", |name| &text[name.byte_range()]);
                let inside = match name {
                    "" => scope.to_owned(),
                    name => joined(scope, name),
                };
                if let Some(body) = child.child_by_field_name("body") {
                    at_top(body, &inside, text, found);
                }
            }
            "linkage_specification" => {
                if let Some(body) = child.child_by_field_name("body") {
                    match body.kind() {
                        "declaration_list" => at_top(body, scope, text, found),
                        _ => found.push((body, scope.to_owned())),
                    }
                }
            }
            "ERROR" | "preproc_if" | "preproc_ifdef" | "preproc_else" | "preproc_elif"
            | "preproc_elifdef" => at_top(child, scope, text, found),
            _ => found.push((child, scope.to_owned())),
        }
    }
}

/// Leaves out the C++ library, which is long and has nothing that we could fill in.
fn without_library(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut is_library = false;
    for line in text.lines() {
        let marker = line
            .strip_prefix("# ")
            .or_else(|| line.strip_prefix("#line "));
        match marker.and_then(|it| it.split_once('"')) {
            Some((_, path)) => {
                is_library = path.contains("/c++/") || path.contains("\\c++\\");
            }
            None if !is_library => {
                kept += line;
                kept.push('\n');
            }
            None => {}
        }
    }
    kept
}

impl Types {
    pub fn read(text: &str, is_cpp: bool) -> Self {
        // The parser takes this old form of `signed` for a type, and the next word for its name.
        let text = without_library(text).replace("__signed__ ", "signed ");
        let mut types = Self {
            known: HashMap::new(),
            is_cpp,
        };
        let Some(tree) = parse(&text, is_cpp) else {
            return types;
        };
        let mut found = Vec::new();
        at_top(tree.root_node(), "", &text, &mut found);
        for (node, scope) in found {
            types.declare(node, &scope, &text);
        }
        types
    }

    /// Everything that this declaration gives a name.
    fn declare(&mut self, node: Node, scope: &str, text: &str) {
        match node.kind() {
            "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier" => {
                self.specifier(node, None, scope, text);
            }
            "type_definition" => {
                let Some(kind) = node.child_by_field_name("type") else {
                    return;
                };
                let mut cursor = node.walk();
                let declarators: Vec<_> = node
                    .children_by_field_name("declarator", &mut cursor)
                    .collect();
                // One without a name of its own is known by this one.
                let first = declarators.iter().find(|it| it.kind() == "type_identifier");
                let first = first.map(|it| &text[it.byte_range()]);
                let base = self.base(kind, first, scope, text);
                for declarator in declarators {
                    let (name, mut is) = declared(Some(declarator), text);
                    let Some(name) = name else { continue };
                    let name = joined(scope, &name);
                    if name == base {
                        continue;
                    }
                    is.base.clone_from(&base);
                    is.scope = scope.to_owned();
                    is.is_const = has_const(node, text);
                    self.known.entry(name).or_insert(Kind::Alias(is));
                }
            }
            "alias_declaration" => {
                let name = node.child_by_field_name("name");
                let descriptor = node.child_by_field_name("type");
                let kind = descriptor.and_then(|it| it.child_by_field_name("type"));
                if let (Some(name), Some(descriptor), Some(kind)) = (name, descriptor, kind) {
                    let (_, mut is) = declared(descriptor.child_by_field_name("declarator"), text);
                    is.base = self.base(kind, None, scope, text);
                    is.scope = scope.to_owned();
                    is.is_const = has_const(descriptor, text);
                    let name = joined(scope, &text[name.byte_range()]);
                    self.known.entry(name).or_insert(Kind::Alias(is));
                }
            }
            "declaration" | "field_declaration" => {
                if let Some(kind) = node.child_by_field_name("type") {
                    self.base(kind, None, scope, text);
                }
            }
            _ => {}
        }
    }

    /// How a type is called. One that is declared right here becomes known.
    fn base(&mut self, kind: Node, alias: Option<&str>, scope: &str, text: &str) -> String {
        match kind.kind() {
            "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier" => {
                self.specifier(kind, alias, scope, text)
            }
            _ => plain(&text[kind.byte_range()]),
        }
    }

    fn specifier(&mut self, node: Node, alias: Option<&str>, scope: &str, text: &str) -> String {
        let word = match node.kind() {
            "union_specifier" => "union ",
            "enum_specifier" => "enum ",
            _ => "struct ",
        };
        let name = node.child_by_field_name("name");
        let name = name.map(|it| plain(&text[it.byte_range()]));
        let body = node.child_by_field_name("body");
        if let (Some(name), None) = (&name, body) {
            // Only its name, which is looked up later.
            return match self.is_cpp {
                true => name.clone(),
                false => format!("{word}{name}"),
            };
        }
        let key = match (&name, alias, self.is_cpp) {
            (Some(name), _, true) => joined(scope, name),
            (Some(name), _, false) => format!("{word}{name}"),
            (None, Some(alias), _) => joined(scope, alias),
            (None, None, _) => format!("#{}", node.start_byte()),
        };
        let Some(body) = body else { return key };
        let kind = match node.kind() {
            "enum_specifier" => {
                let is_scoped = node
                    .children(&mut node.walk())
                    .any(|it| matches!(it.kind(), "class" | "struct"));
                let around = if is_scoped { &key } else { scope };
                let around = if self.is_cpp { around } else { "" };
                let mut cursor = body.walk();
                let names = body.named_children(&mut cursor);
                let names = names.filter_map(|it| it.child_by_field_name("name"));
                let names = names.map(|it| joined(around, &text[it.byte_range()]));
                Kind::Enum(names.collect())
            }
            _ => Kind::Structure(self.structure(node, body, &key, text)),
        };
        self.known.entry(key.clone()).or_insert(kind);
        key
    }

    fn structure(&mut self, node: Node, body: Node, key: &str, text: &str) -> Structure {
        let scope = if self.is_cpp { key } else { "" };
        let own = key.rsplit("::").next().unwrap_or(key);
        let mut read = Structure {
            is_union: node.kind() == "union_specifier",
            ..Structure::default()
        };
        let is_class = node.kind() == "class_specifier";
        for clause in node.named_children(&mut node.walk()) {
            if clause.kind() == "base_class_clause" {
                let mut cursor = clause.walk();
                let names = clause.named_children(&mut cursor);
                let names = names.filter(|it| {
                    matches!(
                        it.kind(),
                        "type_identifier" | "qualified_identifier" | "template_type"
                    )
                });
                read.bases.extend(names.map(|it| Use {
                    base: plain(&text[it.byte_range()]),
                    scope: scope.to_owned(),
                    ..Use::default()
                }));
            }
        }
        let mut is_private = is_class;
        for child in body.named_children(&mut body.walk()) {
            match child.kind() {
                "access_specifier" => is_private = &text[child.byte_range()] != "public",
                "field_declaration" => {
                    let is_static = child
                        .children(&mut child.walk())
                        .any(|it| &text[it.byte_range()] == "static");
                    if !is_static {
                        self.fields(child, scope, is_private, text, &mut read.fields);
                    }
                }
                "declaration" | "function_definition" => {
                    let declarator = child.child_by_field_name("declarator");
                    let Some(declarator) = declarator.filter(|it| {
                        let name = it.child_by_field_name("declarator");
                        it.kind() == "function_declarator"
                            && name.is_some_and(|name| &text[name.byte_range()] == own)
                    }) else {
                        self.declare(child, scope, text);
                        continue;
                    };
                    let given = self.taken(declarator, scope, text);
                    let copies = |field: &Field| {
                        field.is.ampersands > 0 && field.is.base.rsplit("::").next() == Some(own)
                    };
                    match given {
                        Some((given, _)) if matches!(&given[..], [one] if copies(one)) => {}
                        given => {
                            read.has_constructor = true;
                            let is_gone = text[child.byte_range()].ends_with("= delete;");
                            if !is_private && !is_gone {
                                read.constructors.extend(given);
                            }
                        }
                    }
                }
                _ => self.declare(child, scope, text),
            }
        }
        read
    }

    fn fields(
        &mut self,
        node: Node,
        scope: &str,
        is_private: bool,
        text: &str,
        fields: &mut Vec<Field>,
    ) {
        let Some(kind) = node.child_by_field_name("type") else {
            return;
        };
        let base = self.base(kind, None, scope, text);
        let mut cursor = node.walk();
        let declarators: Vec<_> = node
            .children_by_field_name("declarator", &mut cursor)
            .collect();
        let is_const = has_const(node, text);
        let mut add = |name: String, is: Use| {
            fields.push(Field {
                name,
                is: Use {
                    base: base.clone(),
                    scope: scope.to_owned(),
                    is_const,
                    ..is
                },
                is_private,
            });
        };
        if declarators.is_empty() && base.starts_with('#') {
            add(String::new(), Use::default());
        }
        for declarator in declarators {
            if declarator.kind() == "function_declarator" && !is_pointer(declarator) {
                // A function of the class.
                continue;
            }
            if let (Some(name), is) = declared(Some(declarator), text)
                && !is_function(declarator)
            {
                add(name, is);
            }
        }
    }

    /// What a constructor takes. Nothing if it can take any number.
    fn taken(&mut self, declarator: Node, scope: &str, text: &str) -> Option<(Vec<Field>, usize)> {
        let list = declarator.child_by_field_name("parameters")?;
        let mut given = Vec::new();
        let mut needed = 0;
        for child in list.named_children(&mut list.walk()) {
            match child.kind() {
                "parameter_declaration" | "optional_parameter_declaration" => {
                    let (name, is) = parameter(child, scope, text)?;
                    let number = given.len() + 1;
                    given.push(Field {
                        name: name.unwrap_or_else(|| format!("#{number}")),
                        is,
                        is_private: false,
                    });
                    if child.kind() == "parameter_declaration" {
                        needed = given.len();
                    }
                }
                "comment" => {}
                _ => return None,
            }
        }
        Some((given, needed))
    }

    /// What this name means there, and its whole name.
    fn look_up(&self, name: &str, scope: &str) -> Option<(String, &Kind)> {
        let mut scope = scope;
        loop {
            let full = joined(scope, name);
            if let Some(kind) = self.known.get(&full) {
                return Some((full, kind));
            }
            scope = match scope.rsplit_once("::") {
                Some((around, _)) => around,
                None if scope.is_empty() => return None,
                None => "",
            };
        }
    }

    /// The type behind all its other names, and what is known about it.
    pub fn resolve(&self, is: &Use) -> (Use, Option<&Kind>) {
        let mut is = is.clone();
        // More than this many names for one type can only go around in a circle.
        for _ in 0..32 {
            // In C++, `struct point` and `point` are the same.
            let name = match self.is_cpp {
                true => without_word(&is.base),
                false => &is.base,
            };
            match self.look_up(name, &is.scope) {
                Some((_, Kind::Alias(other))) => {
                    is = Use {
                        base: other.base.clone(),
                        scope: other.scope.clone(),
                        stars: is.stars + other.stars,
                        arrays: is.arrays + other.arrays,
                        is_const: is.is_const || (other.is_const && other.stars == 0),
                        ampersands: is.ampersands.max(other.ampersands),
                        is_odd: is.is_odd || other.is_odd,
                    };
                }
                Some((full, kind)) => {
                    is.base = full;
                    return (is, Some(kind));
                }
                None => return (is, None),
            }
        }
        (is, None)
    }

    pub fn is_cpp(&self) -> bool {
        self.is_cpp
    }
}

/// A type without `const`, with one space between its words.
fn plain(text: &str) -> String {
    let words = text.split_whitespace();
    words.collect::<Vec<_>>().join(" ")
}

pub(crate) fn without_word(name: &str) -> &str {
    let words = ["struct ", "class ", "union ", "enum ", "typename "];
    let found = words.iter().find_map(|word| name.strip_prefix(word));
    found.unwrap_or(name)
}

fn has_const(node: Node, text: &str) -> bool {
    node.children(&mut node.walk())
        .any(|it| it.kind() == "type_qualifier" && text[it.byte_range()].starts_with("const"))
}

/// The declarator inside of another one, such as the name in `*name[3]`.
pub(crate) fn inner(node: Node) -> Option<Node> {
    node.child_by_field_name("declarator")
        .or_else(|| match node.kind() {
            "reference_declarator" | "parenthesized_declarator" => node.named_child(0),
            _ => None,
        })
}

/// `(*name)(int)` is a pointer to a function, and `name(int)` is one.
fn is_pointer(declarator: Node) -> bool {
    let name = declarator.child_by_field_name("declarator");
    name.is_some_and(|it| it.kind() == "parenthesized_declarator")
}

/// `*name(int)` is a function too.
fn is_function(declarator: Node) -> bool {
    let mut at = Some(declarator);
    while let Some(node) = at {
        if node.kind() == "function_declarator" {
            return !is_pointer(node);
        }
        at = inner(node);
    }
    false
}

/// The name in a declarator and what is around it.
fn declared(declarator: Option<Node>, text: &str) -> (Option<String>, Use) {
    let mut is = Use::default();
    let mut name = None;
    let mut at = declarator;
    while let Some(node) = at {
        match node.kind() {
            "identifier" | "field_identifier" | "type_identifier" | "primitive_type" => {
                name = Some(text[node.byte_range()].to_owned());
            }
            "pointer_declarator" | "abstract_pointer_declarator" => is.stars += 1,
            "array_declarator" | "abstract_array_declarator" => is.arrays += 1,
            "reference_declarator" | "abstract_reference_declarator" => {
                let written = &text[node.byte_range()];
                is.ampersands = written.bytes().take_while(|it| *it == b'&').count();
            }
            "parenthesized_declarator"
            | "abstract_parenthesized_declarator"
            | "init_declarator" => {}
            _ => is.is_odd = true,
        }
        // An array without a size at the end of a structure has none.
        let has_no_size =
            node.kind() == "array_declarator" && node.child_by_field_name("size").is_none();
        is.is_odd |= has_no_size
            && node
                .parent()
                .is_some_and(|it| it.kind() == "field_declaration");
        at = inner(node);
    }
    (name, is)
}

/// The name and the type of a parameter.
pub(crate) fn parameter(node: Node, scope: &str, text: &str) -> Option<(Option<String>, Use)> {
    let kind = node.child_by_field_name("type")?;
    let (name, mut is) = declared(node.child_by_field_name("declarator"), text);
    is.base = plain(&text[kind.byte_range()]);
    is.scope = scope.to_owned();
    is.is_const = has_const(node, text);
    // In a call, an array is only its place.
    if is.arrays > 0 {
        is.arrays -= 1;
        is.stars += 1;
    }
    Some((name, is))
}
