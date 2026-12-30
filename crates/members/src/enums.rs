//! The functions for an enumeration: its names as texts and back.

use std::collections::HashMap;

use clover_words::t;
use tree_sitter::Node;

use crate::c::snake;
use crate::{Choice, Field, Kind, Type, Wish};

/// What only an enumeration has.
#[derive(Clone, Debug)]
pub(crate) struct Cases {
    /// Its names need `Color::` in front.
    pub is_class: bool,
    /// Inside of a class, where functions need another word in front.
    pub is_member: bool,
    /// Those with the number of an earlier one, which a `switch` can't have twice.
    pub repeated: Vec<bool>,
    /// An `#if` between them hides some from us.
    pub is_open: bool,
}

/// The names of an enumeration, with their numbers where we can work them out.
pub(crate) fn cases(
    text: &str,
    node: Node,
    is_member: bool,
) -> Result<(Vec<Field>, Cases), String> {
    let mut walk = node.walk();
    let is_class = node
        .children(&mut walk)
        .any(|child| matches!(child.kind(), "class" | "struct"));
    let mut it = Cases {
        is_class,
        is_member,
        repeated: Vec::new(),
        is_open: false,
    };
    let mut fields = Vec::new();
    let mut known: HashMap<&str, i64> = HashMap::new();
    let mut next = Some(0_i64);
    let no_names = || t("This enum has no names yet.").to_owned();
    let body = node.child_by_field_name("body").ok_or_else(no_names)?;
    let mut walk = body.walk();
    for child in body.named_children(&mut walk) {
        let name = child.child_by_field_name("name");
        let Some(name) = name.filter(|_| child.kind() == "enumerator") else {
            it.is_open |= child.kind() != "comment";
            continue;
        };
        let name = &text[name.byte_range()];
        let value = child.child_by_field_name("value");
        let number = value.map_or(next, |value| number(text, value, &known, 0));
        it.repeated
            .push(number.is_some_and(|number| known.values().any(|it| *it == number)));
        if let Some(number) = number {
            known.insert(name, number);
        }
        next = number.and_then(|number| number.checked_add(1));
        let written = value.map(|value| text[value.byte_range()].to_owned());
        let shown = number.map(|number| number.to_string()).or(written);
        fields.push(Field {
            name: name.to_owned(),
            type_name: shown.map(|value| format!("= {value}")).unwrap_or_default(),
            kind: Kind::Unknown,
            sizes: Vec::new(),
            is_const: false,
            is_reference: false,
        });
    }
    if fields.is_empty() {
        return Err(no_names());
    }
    Ok((fields, it))
}

/// Calculates what people usually write there.
fn number(text: &str, node: Node, known: &HashMap<&str, i64>, depth: usize) -> Option<i64> {
    let words = &text[node.byte_range()];
    let part = |name: &str| {
        let part = node.child_by_field_name(name)?;
        (depth < 50).then(|| number(text, part, known, depth + 1))?
    };
    match node.kind() {
        "number_literal" => {
            let digits = words.to_lowercase().replace('\'', "");
            let (base, digits) = match digits.as_bytes() {
                [b'0', b'x', ..] => (16, &digits[2..]),
                [b'0', b'b', ..] => (2, &digits[2..]),
                [b'0', _, ..] => (8, &digits[1..]),
                _ => (10, digits.as_str()),
            };
            let digits = digits.trim_end_matches(['u', 'l', 'z']);
            // A zero can have only its ending left.
            i64::from_str_radix(if digits.is_empty() { "0" } else { digits }, base).ok()
        }
        "char_literal" => {
            let mut letters = words.trim_matches('\'').chars();
            let letter = letters.next().filter(|it| it.is_ascii() && *it != '\\')?;
            letters
                .next()
                .is_none()
                .then_some(i64::from(u32::from(letter)))
        }
        "identifier" => known.get(words).copied(),
        "parenthesized_expression" => {
            let inner = node.named_child(0)?;
            number(text, inner, known, depth + 1)
        }
        "unary_expression" => {
            let value = part("argument")?;
            match words.as_bytes().first()? {
                b'-' => value.checked_neg(),
                b'~' => Some(!value),
                b'+' => Some(value),
                _ => None,
            }
        }
        "binary_expression" => {
            let (left, right) = (part("left")?, part("right")?);
            let sign = node.child_by_field_name("operator")?;
            let steps = u32::try_from(right).ok();
            match &text[sign.byte_range()] {
                "+" => left.checked_add(right),
                "-" => left.checked_sub(right),
                "*" => left.checked_mul(right),
                "|" => Some(left | right),
                "&" => Some(left & right),
                "^" => Some(left ^ right),
                "<<" => left.checked_shl(steps?),
                ">>" => left.checked_shr(steps?),
                _ => None,
            }
        }
        _ => None,
    }
}

impl Type {
    pub(crate) fn can_case(&self, cases: &Cases, choice: Choice) -> bool {
        let has = |name: &str| self.functions.contains(name);
        let is_missing = match choice {
            Choice::Name => !has(&self.namer()),
            Choice::FromName => !has(&self.reader()),
            Choice::Values => !has(&self.values_name()),
            Choice::Print => self.is_cpp && !has("operator<<"),
            _ => false,
        };
        is_missing && (0..self.fields.len()).any(|case| Self::allows_case(cases, choice, case))
    }

    pub(crate) fn allows_case(cases: &Cases, choice: Choice, case: usize) -> bool {
        match choice {
            // Two names of one number: the first one is shown.
            Choice::Name | Choice::Print | Choice::Values => !cases.repeated[case],
            Choice::FromName => true,
            _ => false,
        }
    }

    fn namer(&self) -> String {
        match (self.is_cpp, self.is_camel) {
            (false, _) => self.c_function("name"),
            (true, false) => "to_string".to_owned(),
            (true, true) => "toString".to_owned(),
        }
    }

    fn reader(&self) -> String {
        match (self.is_cpp, self.is_camel) {
            (false, _) => self.c_function("from_name"),
            (true, false) => "from_string".to_owned(),
            (true, true) => "fromString".to_owned(),
        }
    }

    pub(crate) fn values_name(&self) -> String {
        format!("{}_values", snake(&self.name))
    }

    /// The new functions, in an order in which each knows the ones before.
    pub(crate) fn write_case(
        &self,
        cases: &Cases,
        choice: Choice,
        fields: &[&Field],
        wish: &Wish,
        includes: &mut Vec<&'static str>,
    ) -> Vec<String> {
        let name = &self.name;
        let start = match (self.is_cpp, cases.is_member) {
            (true, true) => "static ",
            (true, false) => "inline ",
            (false, _) if wish.is_header => "static inline ",
            (false, _) => "",
        };
        let case = |field: &Field| match cases.is_class {
            true => format!("{name}::{}", field.name),
            false => field.name.clone(),
        };
        match choice {
            Choice::Name => {
                let lines = fields.iter().map(|field| {
                    let text = &field.name;
                    format!("\tcase {}: return \"{text}\";\n", case(field))
                });
                let mut lines: String = lines.collect();
                let is_whole = fields.len() == cases.repeated.iter().filter(|it| !**it).count();
                if !is_whole || cases.is_open {
                    lines += "\tdefault: break;\n";
                }
                let head = self.with("const char", "*", &self.namer());
                vec![format!(
                    "{start}{head}({name} value) {{\n\tswitch (value) {{\n{lines}\t}}\n\treturn \"?\";\n}}"
                )]
            }
            Choice::FromName => {
                let (answer, yes, no) = match !self.is_cpp && wish.is_old {
                    true => ("int", "1", "0"),
                    false => ("bool", "true", "false"),
                };
                let (text, value, sign) = match self.is_cpp {
                    true => {
                        includes.push("string");
                        let text = self.with("const std::string", "&", "name");
                        (text, self.with(name, "&", "value"), "")
                    }
                    false => {
                        includes.push("string.h");
                        if !wish.is_old {
                            includes.push("stdbool.h");
                        }
                        let text = self.with("const char", "*", "name");
                        (text, self.with(name, "*", "value"), "*")
                    }
                };
                let steps = fields.iter().map(|field| {
                    let text = &field.name;
                    let question = match self.is_cpp {
                        true => format!("name == \"{text}\""),
                        false => format!("strcmp(name, \"{text}\") == 0"),
                    };
                    format!(
                        "if ({question}) {{\n\t\t{sign}value = {};\n\t}} else ",
                        case(field)
                    )
                });
                let steps: String = steps.collect();
                vec![format!(
                    "{start}{answer} {}({text}, {value}) {{\n\t{steps}{{\n\t\treturn {no};\n\t}}\n\treturn {yes};\n}}",
                    self.reader()
                )]
            }
            Choice::Values => {
                let start = match (self.is_cpp, cases.is_member) {
                    (true, true) => "static constexpr",
                    (true, false) => "constexpr",
                    (false, _) if wish.is_header => "static const",
                    (false, _) => "const",
                };
                let head = format!("{start} {name} {}[]", self.values_name());
                let all: Vec<_> = fields.iter().map(|field| case(field)).collect();
                let line = format!("{head} = {{{}}};", all.join(", "));
                vec![match line.len() <= 90 {
                    true => line,
                    false => format!("{head} = {{\n\t{},\n}};", all.join(",\n\t")),
                }]
            }
            _ => {
                includes.push("ostream");
                let mut functions = Vec::new();
                // It needs the names, so they come along.
                if !wish.choices.contains(&Choice::Name) && self.can_case(cases, Choice::Name) {
                    functions = self.write_case(cases, Choice::Name, fields, wish, includes);
                }
                let start = if cases.is_member { "friend " } else { start };
                functions.push(format!(
                    "{start}{}({}, {name} value) {{\n\treturn out << {}(value);\n}}",
                    self.with("std::ostream", "&", "operator<<"),
                    self.with("std::ostream", "&", "out"),
                    self.namer(),
                ));
                functions
            }
        }
    }
}
