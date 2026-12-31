//! Finds the function at a place and what it takes.

use clover_words::t;
use tree_sitter::Node;

use crate::types::{Field, Kind, Structure, Types, Use, at_top, inner, joined, parameter, parse};

/// More lines than this nobody wants to fill in.
const MOST_LEAVES: usize = 24;
/// An enum with more names is a number.
const MOST_NAMES: usize = 24;
/// So deep can structures be inside of each other.
const DEPTH: usize = 8;
/// A larger number in a comparison says nothing about usual values.
const LARGEST: f64 = 1e6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKind {
    Pointer,
    String,
    /// `char name[20]` inside of a structure.
    Array,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Pointer,
    Vector,
    /// As many as its type says.
    Array,
}

/// What a person gives for a parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Number {
        type_name: String,
        is_real: bool,
        is_unsigned: bool,
    },
    /// True or false.
    Truth {
        type_name: String,
    },
    /// One of these names, as code has to write them.
    Choice {
        type_name: String,
        names: Vec<String>,
    },
    Text(TextKind),
    /// Values one after the other.
    List {
        /// Of the whole list, or of what the pointer leads to.
        type_name: String,
        element: String,
        kind: ListKind,
    },
    Structure {
        type_name: String,
        is_pointer: bool,
        /// Its fields, or what its constructor takes.
        parts: Vec<(String, Shape)>,
        is_constructed: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub is: Use,
    pub shape: Shape,
    /// The function frees what it gets.
    pub is_freed: bool,
}

impl Parameter {
    /// The function can change what it gets, so that the caller sees it.
    pub fn can_change(&self) -> bool {
        let is_place = match &self.shape {
            Shape::Text(kind) => *kind == TextKind::Pointer,
            Shape::List { kind, .. } => *kind == ListKind::Pointer,
            Shape::Structure { is_pointer, .. } => *is_pointer,
            _ => false,
        };
        (is_place || self.is.ampersands == 1) && !self.is.is_const && !self.is_freed
    }
}

/// One value that a person gives. A structure has several.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    /// Such as `p.center.x`.
    pub name: String,
    pub shape: Shape,
    /// The numbers that the function compares it with.
    pub compared: Vec<Compared>,
    /// Which of the values in structures it is.
    inside: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Compared {
    pub number: f64,
    /// The function asks whether it is less.
    pub is_less: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    /// With its namespaces.
    pub full_name: String,
    pub returns: Use,
    pub parameters: Vec<Parameter>,
    pub leaves: Vec<Leaf>,
    /// Parts of structures that nobody can type. They begin as zero.
    pub empty: Vec<String>,
    /// Every word in it, to know which types it uses.
    pub(crate) words: Vec<String>,
}

/// Where a function is, also after the text around it changed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub full_name: String,
    /// In C++, several functions can have one name.
    number: usize,
}

/// The function that someone is in. Otherwise what to tell them.
pub fn place_at(text: &str, is_cpp: bool, offset: usize) -> Result<Place, String> {
    let nothing = || t("Put the cursor inside of a function first.").to_owned();
    let tree = parse(text, is_cpp).ok_or_else(nothing)?;
    let offset = offset.min(text.len());
    let mut at = tree.root_node().descendant_for_byte_range(offset, offset);
    let mut function = None;
    while let Some(node) = at {
        match node.kind() {
            "function_definition" if function.is_none() => function = Some(node),
            "class_specifier" | "struct_specifier" if function.is_some() => {
                return Err(t(
                    "A function of a class needs an object, so it can't be tried alone.",
                )
                .to_owned());
            }
            "template_declaration" if function.is_some() => {
                return Err(
                    t("A template is no function yet. Try a function that uses it.").to_owned(),
                );
            }
            _ => {}
        }
        at = node.parent();
    }
    let function = function.ok_or_else(nothing)?;
    let all = functions(tree.root_node(), text);
    let found = all.iter().find(|(node, _)| node.id() == function.id());
    let (_, place) = found.ok_or_else(nothing)?;
    if place.full_name == "main" {
        return Err(t("The main function is the whole program. Choose Run for it.").to_owned());
    }
    Ok(place.clone())
}

/// What the function at this place takes. Nothing if it is gone.
pub fn function(text: &str, place: &Place, types: &Types) -> Option<Result<Function, String>> {
    let tree = parse(text, types.is_cpp())?;
    let all = functions(tree.root_node(), text);
    let (node, _) = all.into_iter().find(|(_, it)| it == place)?;
    Reader {
        text,
        types,
        empty: Vec::new(),
    }
    .function(node, place)
}

/// All functions that can be called from anywhere.
fn functions<'a>(root: Node<'a>, text: &str) -> Vec<(Node<'a>, Place)> {
    let mut found = Vec::new();
    at_top(root, "", text, &mut found);
    let mut places: Vec<(Node, Place)> = Vec::new();
    for (node, scope) in found {
        if node.kind() != "function_definition" {
            continue;
        }
        let Some(name) = declarator(node).and_then(|(it, _)| it.child_by_field_name("declarator"))
        else {
            continue;
        };
        let full_name = joined(&scope, &text[name.byte_range()]);
        let before = places.iter().filter(|(_, it)| it.full_name == full_name);
        let number = before.count();
        places.push((node, Place { full_name, number }));
    }
    places
}

/// The part with the name and the parameters, and how many stars are before it.
fn declarator(function: Node) -> Option<(Node, usize)> {
    let mut at = function.child_by_field_name("declarator")?;
    let mut stars = 0;
    while at.kind() != "function_declarator" {
        stars += usize::from(at.kind() == "pointer_declarator");
        at = inner(at)?;
    }
    Some((at, stars))
}

impl Function {
    /// What to begin with, so that the first call already says something.
    pub fn beginning(&self, index: usize) -> String {
        let leaf = &self.leaves[index];
        let before = &self.leaves[..index];
        let has_list = before
            .iter()
            .any(|it| matches!(it.shape, Shape::List { .. }));
        let name = leaf.name.to_lowercase();
        let ends = |words: &[&str]| words.iter().any(|word| name.ends_with(word));
        let is_count = ends(&["n", "count", "size", "len", "length", "num"]);
        let has_pointer = self.parameters.iter().any(|it| {
            matches!(
                it.shape,
                Shape::Structure {
                    is_pointer: true,
                    ..
                }
            )
        });
        let words = match (&leaf.shape, leaf.inside) {
            (Shape::Structure { .. }, _) => "",
            (Shape::Text(_), _) => "hello",
            (
                Shape::List {
                    kind: ListKind::Array,
                    ..
                },
                _,
            ) => "1, 2, 3",
            (Shape::List { .. }, _) => "5, 2, 8, 1, 9, 3",
            (Shape::Choice { .. }, _) => "0",
            (Shape::Truth { .. }, _) => "1",
            // Two points at the same place would say little about their distance.
            (Shape::Number { .. }, Some(number)) => return (number + 1).to_string(),
            (Shape::Number { .. }, _) if has_list => {
                if ends(&["last", "right", "high", "hi", "end"]) {
                    "5"
                } else if ends(&["first", "left", "low", "lo", "start"]) {
                    "0"
                } else {
                    "6"
                }
            }
            (Shape::Number { is_real: true, .. }, _) => "1.5",
            // There is only one of them.
            (Shape::Number { .. }, _) if has_pointer && is_count => "1",
            (Shape::Number { .. }, _) => "5",
        };
        words.to_owned()
    }
}

struct Reader<'a> {
    text: &'a str,
    types: &'a Types,
    empty: Vec<String>,
}

impl Reader<'_> {
    fn words(&self, node: Node) -> &str {
        &self.text[node.byte_range()]
    }

    fn function(mut self, function: Node, place: &Place) -> Option<Result<Function, String>> {
        let (declarator, stars) = declarator(function)?;
        let scope = place.full_name.rsplit_once("::").map_or("", |it| it.0);
        let list = declarator.child_by_field_name("parameters")?;
        let body = function.child_by_field_name("body");
        let body_text = body.map_or("", |it| self.words(it)).to_owned();
        let mut parameters = Vec::new();
        for child in list.named_children(&mut list.walk()) {
            let written = self.words(child).to_owned();
            match child.kind() {
                "parameter_declaration" if written == "void" => {}
                "parameter_declaration" | "optional_parameter_declaration" => {
                    let (name, is) = parameter(child, scope, self.text)?;
                    let number = parameters.len() + 1;
                    let name = name.unwrap_or_else(|| format!("#{number}"));
                    let is = self.types.resolve(&is).0;
                    match self.shape(&is, &name, Around::Function, 0) {
                        Ok(Some(shape)) => parameters.push(Parameter {
                            is_freed: is_freed(&body_text, &name),
                            name,
                            is,
                            shape,
                        }),
                        Ok(None) => return Some(Err(nobody_can(&written))),
                        Err(why) => return Some(Err(why)),
                    }
                }
                "comment" => {}
                _ => {
                    let words = t("A function that takes any number of values can't be tried yet.");
                    return Some(Err(words.to_owned()));
                }
            }
        }
        let mut leaves = Vec::new();
        let mut inside = 0;
        for parameter in &parameters {
            flatten(
                &parameter.name,
                &parameter.shape,
                None,
                &mut inside,
                &mut leaves,
            );
        }
        if leaves.len() > MOST_LEAVES {
            let words = t!(
                "This function takes {count} values with all parts of its structures. That is too many to try.",
                count = leaves.len()
            );
            return Some(Err(words));
        }
        if let Some(body) = body {
            self.comparisons(body, &mut leaves);
        }
        let returns = function.child_by_field_name("type");
        let returns = Use {
            base: returns.map_or("", |it| self.words(it)).to_owned(),
            scope: scope.to_owned(),
            stars,
            ..Use::default()
        };
        let words = self.words(function);
        let words = words.split(|it: char| !(it.is_alphanumeric() || it == '_' || it == ':'));
        let mut words: Vec<_> = words
            .filter(|it| it.starts_with(|it: char| it.is_alphabetic() || it == '_'))
            .map(str::to_owned)
            .collect();
        words.sort_unstable();
        words.dedup();
        Some(Ok(Function {
            name: place.full_name.rsplit("::").next()?.to_owned(),
            full_name: place.full_name.clone(),
            returns,
            parameters,
            leaves,
            empty: self.empty,
            words,
        }))
    }

    /// What someone has to give for a value of this type. Nothing if nobody can type one.
    fn shape(
        &mut self,
        is: &Use,
        name: &str,
        around: Around,
        depth: usize,
    ) -> Result<Option<Shape>, String> {
        let (is, kind) = self.types.resolve(is);
        let is_inside = around == Around::Structure;
        if is.is_odd || depth > DEPTH || (is.stars > 0 && is.arrays > 0) {
            return Ok(None);
        }
        let bare = is.base.strip_prefix("std::").unwrap_or(&is.base);
        let is_pointer = is.stars == 1;
        if is.stars > 1 || (is.arrays > 0 && !is_inside) {
            return Ok(None);
        }
        if bare == "char" && (is_pointer || is.arrays == 1) {
            return Ok(Some(Shape::Text(match is_pointer {
                true => TextKind::Pointer,
                false => TextKind::Array,
            })));
        }
        if is_pointer && is_inside {
            // It would have to lead somewhere.
            return Ok(None);
        }
        let list = |element: &str, kind| Shape::List {
            type_name: is.base.clone(),
            element: element.to_owned(),
            kind,
        };
        if let Some(Kind::Structure(structure)) = kind {
            if is.arrays > 0 || structure.is_union {
                return Ok(None);
            }
            let structure = structure.clone();
            return self.structure(&is, &structure, name, depth).map(Some);
        }
        let element = |text: &str| {
            let element = Use {
                base: text.trim().to_owned(),
                scope: is.scope.clone(),
                ..Use::default()
            };
            let (element, kind) = self.types.resolve(&element);
            let is_simple = !matches!(kind, Some(Kind::Structure(_)))
                && element.stars + element.arrays == 0
                && is_number(&element.base);
            is_simple.then_some(element.base)
        };
        if is.stars + is.arrays == 0 {
            if matches!(bare, "string" | "string_view") {
                return Ok(Some(Shape::Text(TextKind::String)));
            }
            if let Some(inside) = bare
                .strip_prefix("vector<")
                .and_then(|it| it.strip_suffix('>'))
            {
                return Ok(element(inside).map(|it| list(&it, ListKind::Vector)));
            }
            if let Some(inside) = bare
                .strip_prefix("array<")
                .and_then(|it| it.strip_suffix('>'))
            {
                let inside = inside.rsplit_once(',').and_then(|(it, _)| element(it));
                return Ok(inside.map(|it| list(&it, ListKind::Array)));
            }
        }
        if !is_number(&is.base) {
            let is_structure = ["struct ", "union "]
                .iter()
                .any(|it| is.base.starts_with(it));
            return match is_structure && !is_inside {
                true => Err(t!(
                    "The parts of {type} are neither in this file nor in what it includes, so nobody can fill them in.",
                    type = is.base
                )),
                false => Ok(None),
            };
        }
        Ok(Some(match kind {
            _ if is_pointer => list(&is.base, ListKind::Pointer),
            _ if is.arrays > 0 => list(&is.base, ListKind::Array),
            Some(Kind::Enum(names)) if (1..=MOST_NAMES).contains(&names.len()) => Shape::Choice {
                type_name: is.base,
                names: names.clone(),
            },
            _ if matches!(is.base.as_str(), "bool" | "_Bool") => {
                Shape::Truth { type_name: is.base }
            }
            _ => Shape::Number {
                is_real: ["float", "double"].iter().any(|it| is.base.contains(it)),
                is_unsigned: is.base.contains("unsigned")
                    || is.base.starts_with("uint")
                    || is.base.starts_with("std::uint")
                    || bare == "size_t",
                type_name: is.base,
            },
        }))
    }

    fn structure(
        &mut self,
        is: &Use,
        structure: &Structure,
        name: &str,
        depth: usize,
    ) -> Result<Shape, String> {
        let type_name = &is.base;
        let fields = fields_of(self.types, structure, 0);
        let is_open = fields
            .iter()
            .all(|it| !it.is_private && it.is.ampersands == 0)
            && !fields.iter().any(|it| it.is.is_const && it.is.stars == 0);
        let begins_alone =
            !structure.has_constructor || structure.constructors.iter().any(|it| it.1 == 0);
        let shape = |parts, is_constructed| Shape::Structure {
            type_name: type_name.clone(),
            is_pointer: is.stars == 1,
            parts,
            is_constructed,
        };
        if is_open && begins_alone {
            return Ok(shape(self.parts(&fields, name, depth)?, false));
        }
        // The one that takes most says most.
        let mut constructors: Vec<_> = structure.constructors.iter().collect();
        constructors.sort_by_key(|it| std::cmp::Reverse(it.0.len()));
        for (given, _) in constructors {
            let empty = self.empty.len();
            let parts = self.parts(given, name, depth);
            let is_all = self.empty.len() == empty;
            self.empty.truncate(empty);
            if let (Ok(parts), true) = (parts, is_all) {
                return Ok(shape(parts, true));
            }
        }
        if begins_alone {
            // The rest of it stays as it begins.
            let is_ours = |it: &Field| !it.is_private && it.is.ampersands == 0 && !it.is.is_const;
            let (ours, others): (Vec<_>, Vec<_>) = fields.into_iter().partition(is_ours);
            let others = others.iter().map(|it| format!("{name}.{}", it.name));
            self.empty.extend(others);
            return Ok(shape(self.parts(&ours, name, depth)?, false));
        }
        Err(t!(
            "{type} has private parts and no constructor that can be filled in, so this function can't be tried yet.",
            type = type_name
        ))
    }

    fn parts(
        &mut self,
        fields: &[Field],
        name: &str,
        depth: usize,
    ) -> Result<Vec<(String, Shape)>, String> {
        let mut parts = Vec::new();
        for field in fields {
            let whole = format!("{name}.{}", field.name);
            match self.shape(&field.is, &whole, Around::Structure, depth + 1)? {
                Some(shape) => parts.push((field.name.clone(), shape)),
                None => self.empty.push(whole),
            }
        }
        Ok(parts)
    }

    /// Notes with which numbers the function compares what it gets.
    fn comparisons(&self, node: Node, leaves: &mut [Leaf]) {
        let mut add = |value: Node, number: Node, is_less: bool| {
            let name = self.words(value).replace("->", ".");
            let name = name.trim_matches(['(', ')', ' ']);
            let number = number_of(self.words(number)).filter(|it| it.abs() <= LARGEST);
            let leaf = leaves.iter_mut().find(|leaf| leaf.name == name);
            if let (Some(number), Some(leaf)) = (number, leaf) {
                leaf.compared.push(Compared { number, is_less });
            }
        };
        match node.kind() {
            "binary_expression" => {
                let part = |name| node.child_by_field_name(name);
                if let (Some(left), Some(right), Some(sign)) =
                    (part("left"), part("right"), part("operator"))
                {
                    let sign = self.words(sign);
                    if ["<", "<=", ">", ">=", "==", "!="].contains(&sign) {
                        add(left, right, sign.starts_with('<'));
                        add(right, left, sign.starts_with('>'));
                    }
                }
            }
            "switch_statement" => {
                let value = node.child_by_field_name("condition");
                let body = node.child_by_field_name("body");
                if let (Some(value), Some(body)) = (value, body) {
                    for case in body.named_children(&mut body.walk()) {
                        if let Some(number) = case.child_by_field_name("value") {
                            add(value, number, false);
                        }
                    }
                }
            }
            _ => {}
        }
        for child in node.named_children(&mut node.walk()) {
            self.comparisons(child, leaves);
        }
    }
}

/// With those of the structures that it builds on and of parts without a name.
pub(crate) fn fields_of(types: &Types, structure: &Structure, depth: usize) -> Vec<Field> {
    let mut all = Vec::new();
    if depth > DEPTH {
        return all;
    }
    for base in &structure.bases {
        if let (_, Some(Kind::Structure(base))) = types.resolve(base) {
            all.extend(fields_of(types, base, depth + 1));
        }
    }
    for field in &structure.fields {
        match types.resolve(&field.is).1 {
            Some(Kind::Structure(inside)) if field.name.is_empty() && !inside.is_union => {
                all.extend(fields_of(types, inside, depth + 1));
            }
            _ if field.name.is_empty() => {}
            _ => all.push(field.clone()),
        }
    }
    all
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Around {
    Function,
    Structure,
}

fn nobody_can(parameter: &str) -> String {
    t!(
        "Nobody can type a value for {parameter}, so this function can't be tried yet.",
        parameter
    )
}

/// Types that we don't know, such as `size_t`, are nearly always numbers.
fn is_number(base: &str) -> bool {
    let bare = base.strip_prefix("std::").unwrap_or(base);
    let words = ["struct ", "union ", "#"];
    !base.contains(['<', '(', '*'])
        && !words.iter().any(|it| base.starts_with(it))
        && !matches!(
            bare,
            "void" | "FILE" | "string" | "string_view" | "auto" | ""
        )
}

fn is_freed(body: &str, name: &str) -> bool {
    let body: String = body.chars().filter(|it| !it.is_whitespace()).collect();
    [
        format!("free({name})"),
        format!("realloc({name},"),
        format!("delete{name};"),
        format!("delete[]{name};"),
    ]
    .iter()
    .any(|it| body.contains(it))
}

/// A number as code writes it, such as `-1.5f`, `0xFF` or `'a'`.
fn number_of(written: &str) -> Option<f64> {
    let written = written.trim_matches(['(', ')', ' ']);
    let (sign, rest) = match written.strip_prefix('-') {
        Some(rest) => (-1., rest.trim_start()),
        None => (1., written),
    };
    let rest = rest.replace('\'', "").to_lowercase();
    if !written.contains(|it: char| it.is_ascii_digit()) || written.starts_with('\'') {
        let letter = written.strip_prefix('\'')?.strip_suffix('\'')?;
        let mut letters = letter.chars();
        let first = letters.next().filter(|it| *it != '\\')?;
        return letters
            .next()
            .is_none()
            .then(|| f64::from(u32::from(first)));
    }
    let value = match rest.strip_prefix("0x") {
        Some(digits) => i64::from_str_radix(digits.trim_end_matches(['u', 'l']), 16).ok()? as f64,
        None => rest.trim_end_matches(['u', 'l', 'f']).parse().ok()?,
    };
    Some(sign * value)
}

fn flatten(
    name: &str,
    shape: &Shape,
    inside: Option<usize>,
    count: &mut usize,
    leaves: &mut Vec<Leaf>,
) {
    if let Shape::Structure { parts, .. } = shape {
        for (part, shape) in parts {
            let name = format!("{name}.{part}");
            flatten(&name, shape, Some(*count), count, leaves);
        }
        return;
    }
    if inside.is_some() && matches!(shape, Shape::Number { .. }) {
        *count += 1;
    }
    leaves.push(Leaf {
        name: name.to_owned(),
        shape: shape.clone(),
        compared: Vec::new(),
        inside,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, is_cpp: bool, word: &str) -> Result<Function, String> {
        let place = place_at(text, is_cpp, text.find(word).unwrap())?;
        function(text, &place, &Types::read(text, is_cpp)).unwrap()
    }

    fn number(type_name: &str) -> Shape {
        Shape::Number {
            type_name: type_name.into(),
            is_real: matches!(type_name, "float" | "double"),
            is_unsigned: type_name.contains("unsigned"),
        }
    }

    fn list(type_name: &str, element: &str, kind: ListKind) -> Shape {
        Shape::List {
            type_name: type_name.into(),
            element: element.into(),
            kind,
        }
    }

    fn shapes(function: &Function) -> Vec<(&str, Shape)> {
        let leaves = function.leaves.iter();
        leaves
            .map(|it| (it.name.as_str(), it.shape.clone()))
            .collect()
    }

    #[test]
    fn knows_the_old_word_for_signed() {
        // As in the headers of Linux.
        let text = "typedef __signed__ char __s8;\nint f(const char *text, __s8 small);";
        let types = Types::read(text, true);
        let text = "int f(const char *text, __s8 small) { return 0; }";
        let place = place_at(text, true, 6).unwrap();
        let shapes = function(text, &place, &types).unwrap().unwrap().parameters;
        let shapes: Vec<_> = shapes.into_iter().map(|it| it.shape).collect();
        assert_eq!(shapes[0], Shape::Text(TextKind::Pointer));
        assert!(matches!(shapes[1], Shape::Number { .. }));
    }

    #[test]
    fn reads_what_a_function_takes() {
        let text = "static double curve(const float x, unsigned  int n) { return HERE; }\n\
            char *join(const char *a, char b[], const int *values, int) { return THERE; }";
        let curve = at(text, false, "HERE").unwrap();
        assert_eq!(
            (curve.name.as_str(), curve.returns.base.as_str()),
            ("curve", "double")
        );
        assert_eq!(
            shapes(&curve),
            [("x", number("float")), ("n", number("unsigned int"))]
        );
        let join = at(text, false, "THERE").unwrap();
        assert_eq!(
            (join.returns.base.as_str(), join.returns.stars),
            ("char", 1)
        );
        let letters = Shape::Text(TextKind::Pointer);
        assert_eq!(
            shapes(&join),
            [
                ("a", letters.clone()),
                ("b", letters),
                ("values", list("int", "int", ListKind::Pointer)),
                ("#4", number("int"))
            ]
        );
        let can_change: Vec<_> = join.parameters.iter().map(|it| it.can_change()).collect();
        assert_eq!(can_change, [false, true, false, false]);
    }

    #[test]
    fn takes_structures_apart() {
        let text = "typedef double real; typedef struct { real x, y; } Point;\n\
            enum size { SMALL, LARGE = 5 };\n\
            struct circle { Point center; float r; enum size size; _Bool on; char name[8];\n\
              int row[3]; struct circle *next; union { int a; } u; struct { int inner; }; };\n\
            double f(const struct circle *c, Point p) { return HERE; }";
        let f = at(text, false, "HERE").unwrap();
        let size = Shape::Choice {
            type_name: "enum size".into(),
            names: vec!["SMALL".into(), "LARGE".into()],
        };
        assert_eq!(
            shapes(&f),
            [
                ("c.center.x", number("double")),
                ("c.center.y", number("double")),
                ("c.r", number("float")),
                ("c.size", size),
                (
                    "c.on",
                    Shape::Truth {
                        type_name: "_Bool".into()
                    }
                ),
                ("c.name", Shape::Text(TextKind::Array)),
                ("c.row", list("int", "int", ListKind::Array)),
                ("c.inner", number("int")),
                ("p.x", number("double")),
                ("p.y", number("double")),
            ]
        );
        assert_eq!(f.empty, ["c.next", "c.u"]);
        let beginnings = [0, 1, 2, 7, 8, 9].map(|it| f.beginning(it));
        assert_eq!(beginnings, ["1", "2", "3", "4", "5", "6"]);
    }

    #[test]
    fn finds_structures_of_cpp() {
        let text = "namespace a { enum class Color { red }; struct Base { int id; };\n\
            struct Dot : Base { Color color = Color::red; static int count; int twice() const { return 2; }\n\
              private: void hide(); };\n\
            class Money { long cents; public: explicit Money(long cents, bool rounds = false); Money(const Money &); };\n\
            class Closed { int a; public: Closed(void *p); };\n\
            using Same = Dot;\n\
            int f(const Same &dot, Money m) { return HERE; } int g(Closed c) { return THERE; } }";
        let f = at(text, true, "HERE").unwrap();
        let color = Shape::Choice {
            type_name: "a::Color".into(),
            names: vec!["a::Color::red".into()],
        };
        assert_eq!(
            shapes(&f),
            [
                ("dot.id", number("int")),
                ("dot.color", color),
                ("m.cents", number("long")),
                (
                    "m.rounds",
                    Shape::Truth {
                        type_name: "bool".into()
                    }
                ),
            ]
        );
        assert!(at(text, true, "THERE").unwrap_err().contains("a::Closed"));
    }

    #[test]
    fn knows_the_numbers_it_compares_with() {
        let text = "struct p { int a; }; int f(int x, double y, struct p *p, int s) {\n\
            if (x > 100 || -5 >= x || x < 0 || y <= 2.5f || p->a == 0x10) return 1;\n\
            switch (s) { case 7: case 'a': return HERE; } return y < 1e9; }";
        let f = at(text, false, "HERE").unwrap();
        let of = |index: usize| -> Vec<_> {
            let all = f.leaves[index].compared.iter();
            all.map(|it| (it.number, it.is_less)).collect()
        };
        assert_eq!(of(0), [(100., false), (-5., true), (0., true)]);
        assert_eq!(of(1), [(2.5, true)]);
        assert_eq!(of(2), [(16., false)]);
        assert_eq!(of(3), [(7., false), (97., false)]);
    }

    #[test]
    fn knows_namespaces_and_vectors() {
        let text = "namespace a { namespace { double mean(const std::vector<double> &v, std::string s) { return HERE; } } }";
        let mean = at(text, true, "HERE").unwrap();
        assert_eq!(mean.full_name, "a::mean");
        assert_eq!(
            shapes(&mean),
            [
                ("v", list("std::vector<double>", "double", ListKind::Vector)),
                ("s", Shape::Text(TextKind::String))
            ]
        );
    }

    #[test]
    fn finds_a_function_again() {
        let text = "int f(int a) { return HERE; } double f(double a) { return THERE; }";
        let place = place_at(text, true, text.find("THERE").unwrap()).unwrap();
        let types = Types::default();
        let again = |text: &str| function(text, &place, &types).map(|it| it.unwrap().returns.base);
        let longer = format!("int g() {{ return 1; }}\n{text}");
        // As C it has the same names.
        assert_eq!(again(&longer).as_deref(), Some("double"));
        assert_eq!(again("int f(int a) { return 1; }"), None);
        let sort = "void sort(int *values, int first, int last) { HERE; }";
        let sort = at(sort, false, "HERE").unwrap();
        assert_eq!([1, 2].map(|it| sort.beginning(it)), ["0", "5"]);
    }

    #[test]
    fn says_what_cannot_be_tried() {
        let refuses = |text: &str, is_cpp| assert!(at(text, is_cpp, "HERE").is_err(), "{text}");
        refuses("int x; HERE", false);
        refuses("int main(void) { HERE; }", false);
        refuses("int f(struct a *b) { HERE; }", false);
        refuses("int f(int (*g)(int)) { HERE; }", false);
        refuses("int f(char **names) { HERE; }", false);
        refuses("int f(int a[3][3]) { HERE; }", false);
        refuses("int f(std::map<int, int> a) { HERE; }", true);
        refuses("int f(std::vector<std::string> a) { HERE; }", true);
        refuses(
            "struct m { double v[4], w[4]; int a,b,c,d,e,f,g; }; int f(struct m a, struct m b, struct m c) { HERE; }",
            false,
        );
        refuses("int f(int a, ...) { HERE; }", false);
        refuses("struct A { int f(int a) { HERE; } };", true);
        refuses("template <class T> T f(T a) { HERE; }", true);
    }
}
