//! The functions for a structure in C.

use crate::{Choice, Field, Kind, Type, Wish};

/// `PointList` as `point_list`, and `point_t` as `point`.
pub fn snake(name: &str) -> String {
    let name = name.strip_prefix("struct ").unwrap_or(name);
    let name = name.strip_prefix("enum ").unwrap_or(name);
    let name = name.strip_suffix("_t").unwrap_or(name);
    let mut snake = String::new();
    let mut was_small = false;
    for letter in name.chars() {
        if letter.is_uppercase() && was_small {
            snake.push('_');
        }
        was_small = letter.is_lowercase() || letter.is_ascii_digit();
        snake.extend(letter.to_lowercase());
    }
    snake
}

/// How `printf` shows a field: what stands in the text and what it gets.
type Shown = (String, String);

impl Type {
    pub(crate) fn c_function(&self, what: &str) -> String {
        format!("{}_{what}", snake(&self.name))
    }

    /// The comparison of a field, or `None` where only a person knows how.
    pub(crate) fn compare_c(&self, field: &Field) -> Option<String> {
        let name = &field.name;
        let is_text = matches!(field.kind, Kind::Char) && field.sizes.len() == 1
            || matches!(field.kind, Kind::Text { .. }) && !field.is_array();
        if is_text {
            return Some(format!("strcmp(a->{name}, b->{name}) == 0"));
        }
        if field.is_array() {
            // Two decimals can be equal without having the same bytes, and structures can
            // have bytes that nobody set.
            let is_whole = matches!(
                field.kind,
                Kind::Bool
                    | Kind::Char
                    | Kind::Byte { .. }
                    | Kind::Integer { .. }
                    | Kind::Enum { .. }
                    | Kind::Pointer
            );
            // The size of the last field can be open.
            let is_known = field.sizes.iter().all(|size| !size.is_empty());
            return (is_whole && is_known)
                .then(|| format!("memcmp(a->{name}, b->{name}, sizeof a->{name}) == 0"));
        }
        match &field.kind {
            Kind::Unknown => None,
            Kind::Known(other) => {
                let function = format!("{other}_equal");
                self.functions
                    .contains(&function)
                    .then(|| format!("{function}(&a->{name}, &b->{name})"))
            }
            _ => Some(format!("a->{name} == b->{name}")),
        }
    }

    pub(crate) fn print_c(&self, field: &Field) -> Option<Shown> {
        let value = format!("value->{}", field.name);
        if field.is_array() {
            let is_text = matches!(field.kind, Kind::Char) && field.sizes.len() == 1;
            return is_text.then(|| ("\\\"%s\\\"".into(), value));
        }
        let shown = match &field.kind {
            Kind::Bool => ("%s".into(), format!("{value} ? \"true\" : \"false\"")),
            Kind::Char => ("'%c'".into(), value),
            Kind::Byte { is_signed: true } => ("%d".into(), value),
            Kind::Byte { is_signed: false } => ("%u".into(), value),
            Kind::Integer { sign, cast: None } => (format!("%{sign}"), value),
            Kind::Integer {
                sign,
                cast: Some(cast),
            } => (format!("%{sign}"), format!("({cast})({value})")),
            Kind::Decimal { sign } => (format!("%{sign}"), value),
            Kind::Enum { .. } => ("%d".into(), format!("(int){value}")),
            Kind::Text { .. } => ("\\\"%s\\\"".into(), value),
            Kind::Pointer => ("%p".into(), format!("(const void *){value}")),
            Kind::Known(_) | Kind::Unknown => return None,
        };
        Some(shown)
    }

    pub(crate) fn write_c(
        &self,
        choice: Choice,
        fields: &[&Field],
        wish: &Wish,
        includes: &mut Vec<&'static str>,
    ) -> String {
        let start = if wish.is_header { "static inline " } else { "" };
        let name = &self.name;
        match choice {
            Choice::Constructor => {
                let parameters = fields
                    .iter()
                    .map(|field| self.declared(&field.type_name, field.plain_name()));
                let parameters: Vec<_> = parameters.collect();
                let head = format!(
                    "{start}{name} {}({}) {{",
                    self.c_function("make"),
                    parameters.join(", ")
                );
                if wish.is_old {
                    let lines = fields
                        .iter()
                        .map(|field| format!("\tmade.{} = {};\n", field.name, field.plain_name()));
                    let lines: String = lines.collect();
                    return format!("{head}\n\t{name} made = {{0}};\n{lines}\treturn made;\n}}");
                }
                let values = fields
                    .iter()
                    .map(|field| format!(".{} = {}", field.name, field.plain_name()));
                let values = values.collect::<Vec<_>>().join(", ");
                format!("{head}\n\treturn ({name}){{{values}}};\n}}")
            }
            Choice::Equality => {
                let compared: Vec<_> = fields.iter().filter_map(|it| self.compare_c(it)).collect();
                if compared.iter().any(|it| it.contains("cmp(")) {
                    includes.push("string.h");
                }
                let answer = match wish.is_old {
                    true => "int",
                    false => {
                        includes.push("stdbool.h");
                        "bool"
                    }
                };
                format!(
                    "{start}{answer} {}({}, {}) {{\n\treturn {};\n}}",
                    self.c_function("equal"),
                    self.with(&format!("const {name}"), "*", "a"),
                    self.with(&format!("const {name}"), "*", "b"),
                    compared.join("\n\t\t&& ")
                )
            }
            _ => {
                includes.push("stdio.h");
                let shown = fields
                    .iter()
                    .filter_map(|field| Some((*field, self.print_c(field)?)));
                let shown: Vec<_> = shown.collect();
                let signs = shown
                    .iter()
                    .map(|(field, (sign, _))| format!("{}: {sign}", field.plain_name()));
                let signs = signs.collect::<Vec<_>>().join(", ");
                let values = shown
                    .iter()
                    .map(|(_, (_, value))| format!(",\n\t\t{value}"));
                let values: String = values.collect();
                let short = name.strip_prefix("struct ").unwrap_or(name);
                format!(
                    "{start}void {}({}) {{\n\tprintf(\"{short} {{{signs}}}\\n\"{values});\n}}",
                    self.c_function("print"),
                    self.with(&format!("const {name}"), "*", "value"),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_as_people_write_them_in_c() {
        let pairs = [
            ("Point", "point"),
            ("struct list_node", "list_node"),
            ("PointList", "point_list"),
            ("vec3_t", "vec3"),
            ("Vec3D", "vec3_d"),
            ("URL", "url"),
        ];
        for (name, expected) in pairs {
            assert_eq!(snake(name), expected);
        }
    }
}
