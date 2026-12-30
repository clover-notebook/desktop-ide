//! The functions of a class or structure in C++.

use crate::{Choice, Field, Kind, Type, Wish};

/// Longer than this, a function gets more than one line.
const WIDTH: usize = 90;

/// A function whose content fits in its line, or a longer one.
fn function(head: &str, content: &str) -> String {
    let short = format!("{head} {{ {content} }}");
    match short.len() <= WIDTH && !content.contains('\n') {
        true => short,
        false => format!("{head} {{\n\t{content}\n}}"),
    }
}

/// Without the `const` that only protects the field itself.
fn value_type(field: &Field) -> String {
    let is_pointer = field.type_name.ends_with('*');
    if !field.is_const || is_pointer {
        return field.type_name.clone();
    }
    let words = field.type_name.split(' ').filter(|word| *word != "const");
    words.collect::<Vec<_>>().join(" ")
}

impl Type {
    /// How a stream gets a field, or `None` if it may not know how.
    pub(crate) fn shown(&self, field: &Field) -> Option<String> {
        let value = format!("value.{}", field.name);
        if field.is_array() {
            let is_text = matches!(field.kind, Kind::Char) && field.sizes.len() == 1;
            return is_text.then_some(value);
        }
        match &field.kind {
            // A stream would show it as a letter.
            Kind::Byte { .. } => Some(format!("+{value}")),
            Kind::Enum { is_class: true } => Some(format!("static_cast<int>({value})")),
            Kind::Known(other) => self.printable.contains(other).then_some(value),
            Kind::Unknown => None,
            _ => Some(value),
        }
    }

    /// The name of a parameter, or another one if a field already has it.
    fn free(&self, name: &'static str, other: &'static str) -> &'static str {
        let is_taken = self.fields.iter().any(|field| field.name == name);
        if is_taken { other } else { name }
    }

    pub(crate) fn write_cpp(
        &self,
        choice: Choice,
        fields: &[&Field],
        wish: &Wish,
        includes: &mut Vec<&'static str>,
    ) -> Vec<String> {
        let name = &self.name;
        let one = |text: String| vec![text];
        // The compiler compares all fields, or none.
        let is_whole = wish.is_modern
            && fields.len() == self.fields.len()
            && !fields.iter().any(|field| field.is_reference);
        let other = self.free("other", "another");
        let constant = self.with(&format!("const {name}"), "&", other);
        match choice {
            Choice::Empty => one(format!("{name}() = default;")),
            Choice::Constructor => one(self.constructor(fields, includes)),
            Choice::Getters => fields
                .iter()
                .map(|field| self.write_getter(field))
                .collect(),
            Choice::Setters => {
                let write = |field: &&Field| {
                    let value = self.free("value", "new_value");
                    let head = format!(
                        "void {}({})",
                        self.setter(field),
                        self.declared(&field.type_name, value)
                    );
                    let new = match field.kind.is_small() {
                        true => value.to_owned(),
                        false => {
                            includes.push("utility");
                            format!("std::move({value})")
                        }
                    };
                    function(&head, &format!("{} = {new};", field.name))
                };
                fields.iter().map(write).collect()
            }
            Choice::Equality if is_whole => {
                let constant = self.with(&format!("const {name}"), "&", "");
                one(format!(
                    "bool operator==({}) const = default;",
                    constant.trim_end()
                ))
            }
            Choice::Equality => {
                let same = fields.iter().map(|field| {
                    let name = &field.name;
                    match field.is_array() {
                        false => format!("{name} == {other}.{name}"),
                        true => {
                            includes.push("algorithm");
                            includes.push("iterator");
                            format!("std::equal(std::begin({name}), std::end({name}), std::begin({other}.{name}))")
                        }
                    }
                });
                let same: Vec<_> = same.collect();
                let line = same.join(" && ");
                let same = match line.len() <= WIDTH {
                    true => line,
                    false => same.join("\n\t\t&& "),
                };
                let mut written = vec![format!(
                    "bool operator==({constant}) const {{\n\treturn {same};\n}}"
                )];
                // Newer compilers work this out.
                if !wish.is_modern && !self.functions.contains("operator!=") {
                    let head = format!("bool operator!=({constant}) const");
                    written.push(function(&head, &format!("return !(*this == {other});")));
                }
                written
            }
            Choice::Order if is_whole => {
                includes.push("compare");
                let constant = self.with(&format!("const {name}"), "&", "");
                one(format!(
                    "auto operator<=>({}) const = default;",
                    constant.trim_end()
                ))
            }
            Choice::Order => {
                // Those would only compare where they are.
                let fields = fields.iter().filter(|field| !field.is_array());
                let own: Vec<_> = fields.map(|field| field.name.clone()).collect();
                if own.is_empty() {
                    return Vec::new();
                }
                let others: Vec<_> = own.iter().map(|name| format!("{other}.{name}")).collect();
                includes.push("tuple");
                one(format!(
                    "bool operator<({constant}) const {{\n\treturn std::tie({}) < std::tie({});\n}}",
                    own.join(", "),
                    others.join(", ")
                ))
            }
            Choice::Name | Choice::FromName | Choice::Values => Vec::new(),
            Choice::Print => {
                includes.push("ostream");
                one(self.stream(fields))
            }
        }
    }

    fn constructor(&self, fields: &[&Field], includes: &mut Vec<&'static str>) -> String {
        let parameters = fields.iter().map(|field| {
            let name = field.plain_name();
            match field.is_reference {
                true => self.declared(&field.type_name, name),
                false => self.declared(&value_type(field), name),
            }
        });
        let parameters = parameters.collect::<Vec<_>>().join(", ");
        let starts = fields.iter().map(|field| {
            let (name, value) = (&field.name, field.plain_name());
            if field.is_reference || field.kind.is_small() {
                return format!("{name}({value})");
            }
            includes.push("utility");
            format!("{name}(std::move({value}))")
        });
        let starts: Vec<_> = starts.collect();
        // Otherwise a value could turn into one of these without anyone noticing.
        let explicit = if fields.len() == 1 { "explicit " } else { "" };
        let head = format!("{explicit}{}({parameters})", self.name);
        let line = format!("{head} : {} {{}}", starts.join(", "));
        match line.len() <= WIDTH {
            true => line,
            false => format!("{head}\n\t: {} {{}}", starts.join(",\n\t  ")),
        }
    }

    fn write_getter(&self, field: &Field) -> String {
        let name = self.getter(field);
        let base = field.type_name.trim_end_matches(['&', ' ']);
        let head = if field.is_reference {
            self.with(base, "&", &name)
        } else if field.kind.is_small() {
            self.declared(&value_type(field), &name)
        } else {
            self.with(&format!("const {}", value_type(field)), "&", &name)
        };
        function(
            &format!("{head}() const"),
            &format!("return {};", field.name),
        )
    }

    fn stream(&self, fields: &[&Field]) -> String {
        let mut parts = String::new();
        let mut before = format!("{} {{", self.name);
        for field in fields {
            let Some(shown) = self.shown(field) else {
                continue;
            };
            parts += &format!(
                "\n\t\t<< \"{before}{}: \" << {}",
                field.plain_name(),
                match field.kind {
                    // Otherwise the stream takes it for a question.
                    Kind::Bool => format!("({shown} ? \"true\" : \"false\")"),
                    _ => shown,
                }
            );
            before = ", ".to_owned();
        }
        format!(
            "friend {}({}, {}) {{\n\treturn out{parts} << '}}';\n}}",
            self.with("std::ostream", "&", "operator<<"),
            self.with("std::ostream", "&", "out"),
            self.with(&format!("const {}", self.name), "&", "value"),
        )
    }
}
