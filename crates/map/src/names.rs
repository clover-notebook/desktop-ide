//! Which names a text gives to things itself, to tell them from those of libraries.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use tree_sitter::{Node, Parser};

use crate::declarations::declared;

/// Nested deeper than this, a text isn't written by hand.
const DEEPEST: usize = 1_500;

#[derive(Debug, Default)]
pub struct Names {
    /// Known in the whole file and in those that include it.
    pub everywhere: HashSet<String>,
    /// Fields and methods. Other things can have the same name.
    pub members: HashSet<String>,
    /// Known in these parts of the text.
    within: HashMap<String, Vec<Range<usize>>>,
}

impl Names {
    pub fn read(text: &str, is_cpp: bool) -> Self {
        Self::of(text, is_cpp, true)
    }

    /// Only what other files can know, so without a look into the functions.
    pub fn for_others(text: &str, is_cpp: bool) -> Self {
        Self::of(text, is_cpp, false)
    }

    fn of(text: &str, is_cpp: bool, with_bodies: bool) -> Self {
        let mut names = Self::default();
        let language = match is_cpp {
            true => tree_sitter_cpp::LANGUAGE.into(),
            false => tree_sitter_c::LANGUAGE.into(),
        };
        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .expect("made for this version of Tree-sitter");
        if let Some(tree) = parser.parse(text, None) {
            names.walk(tree.root_node(), text, with_bodies);
        }
        names
    }

    /// Whether it means something at this place that isn't a member.
    pub fn has(&self, name: &str, offset: usize) -> bool {
        self.everywhere.contains(name)
            || self.within.get(name).is_some_and(|parts| {
                let mut parts = parts.iter();
                parts.any(|part| part.start <= offset && offset <= part.end)
            })
    }

    fn walk(&mut self, root: Node, text: &str, with_bodies: bool) {
        // The part of the text that knows the names declared in a node.
        let mut open = vec![(root, None::<Range<usize>>, 0)];
        let mut cursor = root.walk();
        while let Some((node, part, depth)) = open.pop() {
            self.note(node, part.as_ref(), text);
            let is_body = node.kind() == "compound_statement";
            if depth > DEEPEST || (is_body && !with_bodies) {
                continue;
            }
            let part = match node.kind() {
                "function_definition"
                | "compound_statement"
                | "for_statement"
                | "for_range_loop"
                | "lambda_expression"
                | "catch_clause" => Some(node.byte_range()),
                // The parameters of a declaration without code.
                "parameter_list" if part.is_none() => Some(node.byte_range()),
                _ => part,
            };
            for child in node.named_children(&mut cursor) {
                open.push((child, part.clone(), depth + 1));
            }
        }
    }

    fn note(&mut self, node: Node, part: Option<&Range<usize>>, text: &str) {
        match node.kind() {
            "declaration"
            | "type_definition"
            | "function_definition"
            | "field_declaration"
            | "parameter_declaration"
            | "optional_parameter_declaration"
            | "for_range_loop"
            | "condition_declaration" => {
                let is_member = node.kind() == "field_declaration"
                    || node
                        .parent()
                        .is_some_and(|it| it.kind() == "field_declaration_list");
                // The variable of a loop belongs to the loop.
                let own_part = (node.kind() == "for_range_loop").then(|| node.byte_range());
                let part = own_part.as_ref().or(part);
                let mut cursor = node.walk();
                for declarator in node.children_by_field_name("declarator", &mut cursor) {
                    for name in declared(declarator).into_iter().flat_map(|it| it.names) {
                        self.add(last_name(name), is_member, part, text);
                    }
                }
            }
            "struct_specifier"
            | "class_specifier"
            | "union_specifier"
            | "enum_specifier"
            | "namespace_definition"
            | "alias_declaration"
            | "concept_definition"
            | "enumerator" => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.add(last_name(name), false, part, text);
                }
            }
            // No block limits these.
            "preproc_def" | "preproc_function_def" => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.add(name, false, None, text);
                }
            }
            "type_parameter_declaration" => {
                // It belongs to the class or function after the list.
                let template = node.parent().and_then(|list| list.parent());
                let part = template.map(|template| template.byte_range());
                if let Some(name) = node.named_child(0) {
                    self.add(name, false, part.as_ref(), text);
                }
            }
            _ => {}
        }
    }

    fn add(&mut self, name: Node, is_member: bool, part: Option<&Range<usize>>, text: &str) {
        let name = text[name.byte_range()].to_owned();
        match part {
            _ if name.is_empty() => {}
            _ if is_member => {
                self.members.insert(name);
            }
            None => {
                self.everywhere.insert(name);
            }
            Some(part) => self.within.entry(name).or_default().push(part.clone()),
        }
    }
}

/// `area` in `shapes::Circle::area`.
pub fn last_name(node: Node) -> Node {
    let mut node = node;
    while node.kind() == "qualified_identifier" {
        let Some(name) = node.child_by_field_name("name") else {
            break;
        };
        node = name;
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_a_c_file_declares() {
        let text = "#include <stdio.h>\n#define TWICE(x) ((x) * 2)\n#define MOST 3\n\
            typedef struct hey { int a; int *b[3]; } t_hey;\nenum color { RED, BLUE = 4 };\n\
            static int count, *place;\nint later(int amount);\n\
            int add(int left, int right) {\n    t_hey test;\n    printf(\"%d\", left);\n    \
            for (int i = 0; i < 3; i++) { int inner; }\n    t\n}\nvoid other(void) { int far; }\n";
        let names = Names::read(text, false);
        let mut all: Vec<_> = names.everywhere.iter().map(String::as_str).collect();
        all.sort_unstable();
        let expected = [
            "BLUE", "MOST", "RED", "TWICE", "add", "color", "count", "hey", "later", "other",
            "place", "t_hey",
        ];
        assert_eq!(all, expected);
        assert!(names.members.contains("a") && names.members.contains("b"));
        let cursor = text.find("    t\n").unwrap() + 5;
        for name in ["test", "left", "right"] {
            assert!(names.has(name, cursor), "{name}");
            assert!(!names.has(name, 0), "{name}");
        }
        for name in ["far", "inner", "i", "amount", "a", "printf", "int"] {
            assert!(!names.has(name, cursor), "{name}");
        }
    }

    #[test]
    fn finds_what_a_cpp_file_declares() {
        let text = "#include <vector>\nnamespace shapes {\ntemplate <typename Item> class Box {\n\
            public:\n    Item first() const { return kept; }\n    void add(Item one);\nprivate:\n    \
            Item kept;\n};\nusing Boxes = std::vector<Box<int>>;\n}\n\
            void shapes::Circle::draw(double size) {\n    auto [left, right] = pair;\n    \
            for (const auto &point : points) { point; }\n    auto twice = [](int number) { return number; };\n    x\n}\n";
        let names = Names::read(text, true);
        for name in ["shapes", "Box", "Boxes", "draw"] {
            assert!(names.has(name, 0), "{name}");
        }
        for name in ["first", "add", "kept"] {
            assert!(names.members.contains(name), "{name}");
        }
        let cursor = text.find("    x\n").unwrap() + 5;
        for name in ["size", "left", "right", "twice"] {
            assert!(names.has(name, cursor), "{name}");
        }
        for name in ["point", "number", "vector", "std", "Item"] {
            assert!(!names.has(name, cursor), "{name}");
        }
        assert!(names.has("point", text.find("point; }").unwrap()));
    }

    #[test]
    fn other_files_only_know_what_is_outside_of_functions() {
        let text = "struct point { int x; };\nextern \"C\" {\nint area(int width);\n}\n\
            namespace shapes {\nint count() {\n    struct near { int far; };\n    int left;\n    \
            return 0;\n}\n}\n";
        let names = Names::for_others(text, true);
        let mut all: Vec<_> = names.everywhere.iter().map(String::as_str).collect();
        all.sort_unstable();
        assert_eq!(all, ["area", "count", "point", "shapes"]);
        assert_eq!(names.members.iter().collect::<Vec<_>>(), ["x"]);
    }

    #[test]
    fn unfinished_code_still_has_its_names() {
        let text = "typedef struct hey { int a; } t_hey;\nint main() {\n    t_hey test;\n    int total = 0;\n    if (t\n";
        let names = Names::read(text, false);
        assert!(names.has("t_hey", text.len()));
        assert!(names.has("test", text.len()));
        assert!(names.has("total", text.len()));
    }
}
