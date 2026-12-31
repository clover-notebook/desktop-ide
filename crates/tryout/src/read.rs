//! Finds the function at a place and what it takes, from the text alone.

use clover_words::t;
use tree_sitter::{Node, Parser};

/// What a person gives for a parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Number {
        type_name: String,
        is_real: bool,
    },
    Text {
        is_string: bool,
    },
    /// Values one after the other, behind a pointer or in a `std::vector`.
    List {
        element: String,
        is_vector: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    /// With its namespaces.
    pub full_name: String,
    pub returns: String,
    pub parameters: Vec<Parameter>,
}

/// The function that someone is in. Otherwise what to tell them.
pub fn function_at(text: &str, is_cpp: bool, offset: usize) -> Result<Function, String> {
    let nothing = || t("Put the cursor inside of a function first.").to_owned();
    let mut parser = Parser::new();
    let language = match is_cpp {
        true => tree_sitter_cpp::LANGUAGE,
        false => tree_sitter_c::LANGUAGE,
    };
    parser
        .set_language(&language.into())
        .map_err(|error| error.to_string())?;
    let tree = parser.parse(text, None).ok_or_else(nothing)?;
    let offset = offset.min(text.len());
    let mut at = tree.root_node().descendant_for_byte_range(offset, offset);
    let mut function = None;
    let mut spaces = Vec::new();
    while let Some(node) = at {
        match node.kind() {
            "function_definition" if function.is_none() => function = Some(node),
            "namespace_definition" => {
                // One without a name needs none.
                let name = node.child_by_field_name("name");
                spaces.extend(name.map(|name| &text[name.byte_range()]));
            }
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
    let read = read(function, text).ok_or_else(nothing)??;
    if read.name == "main" {
        return Err(t("The main function is the whole program. Choose Run for it.").to_owned());
    }
    spaces.reverse();
    spaces.push(&read.full_name);
    Ok(Function {
        full_name: spaces.join("::"),
        ..read
    })
}

/// The same function after its text changed, by its name with namespaces.
pub fn function_named(
    text: &str,
    is_cpp: bool,
    full_name: &str,
) -> Option<Result<Function, String>> {
    let name = full_name.rsplit("::").next()?;
    let mut last = None;
    for (at, _) in text.match_indices(name) {
        match function_at(text, is_cpp, at) {
            Ok(found) if found.full_name == full_name => return Some(Ok(found)),
            // Its name is there, but it isn't finished or takes something new.
            Err(why) => last = Some(Err(why)),
            Ok(_) => {}
        }
    }
    last
}

impl Function {
    /// What to begin with, so that the first call already says something.
    pub fn beginning(&self, index: usize) -> &'static str {
        let parameter = &self.parameters[index];
        let has_list = self.parameters[..index]
            .iter()
            .any(|it| matches!(it.shape, Shape::List { .. }));
        let name = parameter.name.to_lowercase();
        let ends = |words: &[&str]| words.iter().any(|word| name.ends_with(word));
        match &parameter.shape {
            Shape::Text { .. } => "hello",
            Shape::List { .. } => "5, 2, 8, 1, 9, 3",
            Shape::Number { .. } if has_list && ends(&["last", "right", "high", "hi", "end"]) => {
                "5"
            }
            Shape::Number { .. } if has_list && ends(&["first", "left", "low", "lo", "start"]) => {
                "0"
            }
            Shape::Number { .. } if has_list => "6",
            Shape::Number { is_real: true, .. } => "1.5",
            Shape::Number { type_name, .. } if type_name.to_lowercase().contains("bool") => "1",
            Shape::Number { .. } => "5",
        }
    }
}

fn read(function: Node, text: &str) -> Option<Result<Function, String>> {
    let mut declarator = function.child_by_field_name("declarator")?;
    let mut stars = 0;
    while declarator.kind() != "function_declarator" {
        stars += usize::from(declarator.kind() == "pointer_declarator");
        declarator = inner(declarator)?;
    }
    let full_name = &text[declarator.child_by_field_name("declarator")?.byte_range()];
    let list = declarator.child_by_field_name("parameters")?;
    let mut parameters = Vec::new();
    let mut cursor = list.walk();
    for child in list.named_children(&mut cursor) {
        let written = &text[child.byte_range()];
        match child.kind() {
            "parameter_declaration" if written == "void" => {}
            "parameter_declaration" | "optional_parameter_declaration" => {
                match parameter(child, text, parameters.len() + 1) {
                    Some(parameter) => parameters.push(parameter),
                    None => {
                        let words = t!(
                            "Nobody can type a value for {parameter}, so this function can't be tried yet.",
                            parameter = written
                        );
                        return Some(Err(words));
                    }
                }
            }
            "comment" => {}
            _ => {
                let words = t("A function that takes any number of values can't be tried yet.");
                return Some(Err(words.to_owned()));
            }
        }
    }
    let returns = function.child_by_field_name("type");
    let returns = returns.map_or("", |it| &text[it.byte_range()]);
    Some(Ok(Function {
        name: full_name.rsplit("::").next()?.to_owned(),
        full_name: full_name.to_owned(),
        returns: format!(
            "{returns}{}",
            " *".repeat(stars.min(1)) + &"*".repeat(stars.saturating_sub(1))
        ),
        parameters,
    }))
}

/// The declarator inside of another one, such as the name in `*name[3]`.
fn inner(node: Node) -> Option<Node> {
    node.child_by_field_name("declarator")
        .or_else(|| match node.kind() {
            "reference_declarator" | "parenthesized_declarator" => node.named_child(0),
            _ => None,
        })
}

fn parameter(node: Node, text: &str, number: usize) -> Option<Parameter> {
    let kind = node.child_by_field_name("type")?;
    let base = text[kind.byte_range()].split_whitespace();
    let base = base.collect::<Vec<_>>().join(" ");
    let mut stars = 0;
    let mut name = None;
    let mut declarator = node.child_by_field_name("declarator");
    while let Some(at) = declarator {
        match at.kind() {
            "identifier" => name = Some(text[at.byte_range()].to_owned()),
            "pointer_declarator"
            | "array_declarator"
            | "abstract_pointer_declarator"
            | "abstract_array_declarator" => stars += 1,
            "reference_declarator"
            | "parenthesized_declarator"
            | "abstract_reference_declarator" => {}
            _ => return None,
        }
        declarator = inner(at);
    }
    let bare = base.strip_prefix("std::").unwrap_or(&base);
    let is_plain = matches!(
        kind.kind(),
        "primitive_type"
            | "sized_type_specifier"
            | "type_identifier"
            | "qualified_identifier"
            | "enum_specifier"
    );
    let shape = match stars {
        0 if matches!(bare, "string" | "string_view") => Shape::Text { is_string: true },
        0 if bare.starts_with("vector<") => {
            let element = bare.strip_prefix("vector<")?.strip_suffix('>')?.trim();
            // One of vectors or texts would need more than a line of numbers.
            let is_simple = !element.contains(['<', '*']) && !element.ends_with("string");
            is_simple.then(|| Shape::List {
                element: element.to_owned(),
                is_vector: true,
            })?
        }
        0 if is_plain => Shape::Number {
            is_real: base.contains("float") || base.contains("double"),
            type_name: base,
        },
        1 if base == "char" => Shape::Text { is_string: false },
        1 if is_plain && !matches!(base.as_str(), "void" | "FILE") => Shape::List {
            element: base,
            is_vector: false,
        },
        _ => return None,
    };
    Some(Parameter {
        name: name.unwrap_or_else(|| format!("#{number}")),
        shape,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, is_cpp: bool, word: &str) -> Result<Function, String> {
        function_at(text, is_cpp, text.find(word).unwrap())
    }

    #[test]
    fn reads_what_a_function_takes() {
        let text = "static double curve(const float x, unsigned  int n) { return HERE; }\n\
            char *join(const char *a, char b[], const int *values, int) { return THERE; }";
        let curve = at(text, false, "HERE").unwrap();
        assert_eq!(
            (curve.name.as_str(), curve.returns.as_str()),
            ("curve", "double")
        );
        let number = |type_name: &str, is_real| Shape::Number {
            type_name: type_name.into(),
            is_real,
        };
        let shapes: Vec<_> = curve.parameters.iter().map(|it| it.shape.clone()).collect();
        assert_eq!(
            shapes,
            [number("float", true), number("unsigned int", false)]
        );
        let join = at(text, false, "THERE").unwrap();
        assert_eq!(join.returns, "char *");
        let shapes: Vec<_> = join.parameters.iter().map(|it| it.shape.clone()).collect();
        let letters = Shape::Text { is_string: false };
        let list = Shape::List {
            element: "int".into(),
            is_vector: false,
        };
        assert_eq!(
            shapes,
            [letters.clone(), letters, list, number("int", false)]
        );
        assert_eq!(join.parameters[3].name, "#4");
    }

    #[test]
    fn knows_namespaces_and_vectors() {
        let text = "namespace a { namespace { double mean(const std::vector<double> &v, std::string s) { return HERE; } } }";
        let mean = at(text, true, "HERE").unwrap();
        assert_eq!(mean.full_name, "a::mean");
        assert!(
            matches!(&mean.parameters[0].shape, Shape::List { element, is_vector: true } if element == "double")
        );
        assert_eq!(mean.parameters[1].shape, Shape::Text { is_string: true });
    }

    #[test]
    fn finds_a_function_again() {
        let text = "int twice(int a) { return 2 * a; }\nint use(void) { return twice(3); }";
        let found = |name: &str| function_named(text, false, name).map(|it| it.unwrap().name);
        assert_eq!(found("twice").as_deref(), Some("twice"));
        assert_eq!(found("three"), None);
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
        refuses("int f(int a, ...) { HERE; }", false);
        refuses("struct A { int f(int a) { HERE; } };", true);
        refuses("template <class T> T f(T a) { HERE; }", true);
    }
}
