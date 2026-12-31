//! Writes the program that calls the function. It has the text of the file in it, so also
//! what only this file knows, such as `static` functions. Its `main` gets another name.

use std::collections::HashSet;
use std::path::Path;

use crate::read::{ListKind, TextKind, fields_of};
use crate::types::{Kind, Structure, Types, Use};
use crate::{Function, Parameter, Shape};

pub const NAME_C: &str = "clover-try.c";
pub const NAME_CPP: &str = "clover-try.cpp";

const COMMON: &str = include_str!("common.c");
const SHOW_C: &str = include_str!("show.c");
const SHOW_CPP: &str = include_str!("show.cpp");
/// Room for functions that go too far, so that they do no harm.
const ROOM: usize = 1024;

pub fn write(path: &Path, text: &str, function: &Function, types: &Types) -> String {
    let name = path
        .to_string_lossy()
        .replace('\\', "/")
        .replace('"', "\\\"");
    let is_cpp = types.is_cpp();
    let own = if is_cpp { NAME_CPP } else { NAME_C };
    let show = if is_cpp { SHOW_CPP } else { SHOW_C };
    let mut writer = Writer { types, count: 0 };
    let showers = match is_cpp {
        true => writer.showers(function),
        false => String::new(),
    };
    let mut make = String::new();
    let mut parameters = String::new();
    let mut names = Vec::new();
    for (at, parameter) in function.parameters.iter().enumerate() {
        let name = format!("clover_{at}");
        make += &writer.make(&parameter.shape, &name, parameter.is_freed);
        if parameter.can_change() {
            let value = writer.show_parameter(parameter, &name);
            parameters += &format!("clover_put(\"{at} \");\n{value}");
        }
        names.push(match parameter.is.ampersands {
            2 => format!("std::move({name})"),
            _ => name,
        });
    }
    let called = format!("{}({})", function.full_name, names.join(", "));
    let is_nothing = function.returns.base == "void" && function.returns.stars == 0;
    let called = match is_nothing {
        true => format!("{called};\nclover_sign();\nclover_put(\"v \");\n"),
        false if is_cpp => format!(
            "auto &&clover_result = {called};\nclover_sign();\nclover_show(clover_result);\n"
        ),
        false => {
            let shown = writer.show(&function.returns, "clover_result", true, 0);
            format!("__typeof__({called}) clover_result = {called};\nclover_sign();\n{shown}")
        }
    };
    let call = format!("clover_sign();\n{parameters}clover_sign();\n{called}{parameters}");
    // Types of a namespace that we don't know are only found this way.
    let space = function.full_name.rsplit_once("::");
    let space = space.map_or(String::new(), |(it, _)| format!("using namespace {it};\n"));
    let body = match is_cpp {
        true => format!(
            "{space}{make}try {{\n{call}}} catch (const std::exception &error) {{ clover_sign(); clover_put_text('x', error.what()); }} catch (...) {{ clover_sign(); clover_put(\"x \"); }}\n"
        ),
        false => format!("{make}{call}"),
    };
    format!(
        "#define main clover_main_of_program\n#line 1 \"{name}\"\n{text}\n#undef main\n\
         #line 1 \"{own}\"\n{COMMON}\n{show}\n{showers}\n\
         int main(void) {{\nwhile (clover_next()) {{\n{body}clover_end_answer();\n}}\nreturn 0;\n}}\n"
    )
}

struct Writer<'a> {
    types: &'a Types,
    /// How many names of our own there are.
    count: usize,
}

impl Writer<'_> {
    fn name(&mut self) -> String {
        self.count += 1;
        format!("clover_own_{}", self.count)
    }

    /// Makes a variable with what a person gave.
    fn make(&mut self, shape: &Shape, name: &str, is_freed: bool) -> String {
        let is_cpp = self.types.is_cpp();
        let room = if is_freed {
            "clover_given"
        } else {
            "clover_room"
        };
        match shape {
            Shape::Number { type_name, .. } | Shape::Truth { type_name } => {
                format!("{type_name} {name} = CLOVER_NUMBER({type_name});\n")
            }
            Shape::Choice { type_name, names } => {
                let all = self.name();
                let names = names.join(", ");
                format!(
                    "static const {type_name} {all}[] = {{{names}}};\n\
                     {type_name} {name} = {all}[CLOVER_NUMBER(int)];\n"
                )
            }
            Shape::Text(TextKind::String) => format!("std::string {name} = clover_text();\n"),
            Shape::Text(_) if is_freed => format!(
                "char *{name} = (char *)clover_given({ROOM});\nclover_fill_text({name}, {ROOM});\n"
            ),
            Shape::Text(_) => format!("char *{name} = clover_text();\n"),
            Shape::List {
                type_name,
                kind: ListKind::Array,
                ..
            } => format!("{type_name} {name}{{}};\n") + &self.fill(shape, name),
            Shape::List {
                type_name,
                element,
                kind,
            } => {
                let count = format!("{name}_count");
                let made = match kind {
                    ListKind::Pointer => format!(
                        "{element} *{name} = ({element} *){room}(sizeof({element}) * ({count} + {ROOM}));\n"
                    ),
                    _ => format!("{type_name} {name}({count});\n"),
                };
                format!(
                    "size_t {count} = clover_begin_list();\n{made}\
                     for (size_t i = 0; i < {count}; i++) {name}[i] = CLOVER_NUMBER({element});\n"
                )
            }
            Shape::Structure {
                type_name,
                is_pointer: true,
                is_constructed: false,
                parts,
            } if !is_cpp => {
                let made = format!(
                    "{type_name} *{name} = ({type_name} *){room}(sizeof({type_name}) * {ROOM});\n"
                );
                made + &self.fill_all(parts, &format!("{name}[0]"))
            }
            Shape::Structure {
                type_name,
                is_pointer: true,
                parts,
                is_constructed,
            } => {
                let value = format!("{name}_value");
                let inside = Shape::Structure {
                    type_name: type_name.clone(),
                    is_pointer: false,
                    parts: parts.clone(),
                    is_constructed: *is_constructed,
                };
                let place = match is_freed {
                    true => format!("new {type_name}({value})"),
                    false => format!("&{value}"),
                };
                self.make(&inside, &value, false) + &format!("{type_name} *{name} = {place};\n")
            }
            Shape::Structure {
                type_name,
                parts,
                is_constructed: true,
                ..
            } => {
                let mut made = String::new();
                let mut given = Vec::new();
                for (_, shape) in parts {
                    let part = self.name();
                    made += &self.make(shape, &part, false);
                    given.push(part);
                }
                // Without brackets, one with nothing in it would be a function.
                match given.is_empty() {
                    true => made + &format!("{type_name} {name}{{}};\n"),
                    false => made + &format!("{type_name} {name}({});\n", given.join(", ")),
                }
            }
            Shape::Structure {
                type_name, parts, ..
            } => {
                let made = match is_cpp {
                    true => format!("{type_name} {name}{{}};\n"),
                    false => {
                        format!("{type_name} {name};\nmemset(&{name}, 0, sizeof({name}));\n")
                    }
                };
                made + &self.fill_all(parts, name)
            }
        }
    }

    fn fill_all(&mut self, parts: &[(String, Shape)], place: &str) -> String {
        let each = parts.iter();
        each.map(|(name, shape)| self.fill(shape, &format!("{place}.{name}")))
            .collect()
    }

    /// Puts what a person gave into a field.
    fn fill(&mut self, shape: &Shape, place: &str) -> String {
        match shape {
            Shape::Number { type_name, .. } | Shape::Truth { type_name } => {
                format!("{place} = CLOVER_NUMBER({type_name});\n")
            }
            Shape::Text(TextKind::Array) => {
                format!("clover_fill_text({place}, sizeof({place}));\n")
            }
            Shape::Text(_) => format!("{place} = clover_text();\n"),
            Shape::List {
                element,
                kind: ListKind::Array,
                ..
            } => format!(
                "for (size_t i = 0, count = clover_begin_list(); i < count; i++) {{\n\
                 {element} value = CLOVER_NUMBER({element});\n\
                 if (i < sizeof({place}) / sizeof({element})) (({element} *)&{place})[i] = value;\n}}\n"
            ),
            Shape::Structure {
                parts,
                is_constructed: false,
                ..
            } => self.fill_all(parts, place),
            _ => {
                let made = self.name();
                format!(
                    "{{\n{}{place} = {made};\n}}\n",
                    self.make(shape, &made, false)
                )
            }
        }
    }

    fn show_parameter(&mut self, parameter: &Parameter, name: &str) -> String {
        match &parameter.shape {
            Shape::List {
                kind: ListKind::Pointer,
                ..
            } => {
                let is = Use {
                    stars: 0,
                    ..parameter.is.clone()
                };
                let shown = self.show(&is, &format!("{name}[i]"), false, 1);
                format!(
                    "clover_put(\"l \");\nfor (size_t i = 0; i < {name}_count && i < 1000; i++) {{\n{shown}}}\nclover_put(\"] \");\n"
                )
            }
            Shape::Structure {
                is_pointer: true, ..
            } => {
                let is = Use {
                    stars: 0,
                    ..parameter.is.clone()
                };
                self.show(&is, &format!("(*{name})"), false, 0)
            }
            _ => self.show(&parameter.is, name, false, 0),
        }
    }

    /// Writes down what is at this place.
    fn show(&mut self, is: &Use, place: &str, can_follow: bool, depth: usize) -> String {
        let (is, kind) = self.types.resolve(is);
        let is_cpp = self.types.is_cpp();
        let bare = is.base.as_str();
        if is.is_odd {
            return "clover_put(\"? \");\n".to_owned();
        }
        if is.arrays == 1 && is.stars == 0 && bare == "char" {
            return format!("clover_put(\"t\"); clover_put_letters({place}, sizeof({place}));\n");
        }
        if is.arrays > 0 {
            let inside = Use {
                arrays: is.arrays - 1,
                ..is
            };
            let at = format!("clover_{}", ["i", "j", "k", "l"][depth.min(3)]);
            let shown = self.show(&inside, &format!("{place}[{at}]"), false, depth + 1);
            return format!(
                "clover_put(\"l \");\n\
                 for (size_t {at} = 0; {at} < sizeof({place}) / sizeof({place}[0]) && {at} < 1000; {at}++) {{\n{shown}}}\n\
                 clover_put(\"] \");\n"
            );
        }
        if is.stars > 0 && !(is.stars == 1 && bare == "char") {
            let can_follow = can_follow && is.stars == 1 && bare != "void" && !is_hidden(&is, kind);
            if !can_follow {
                return format!("clover_put({place} ? \"? \" : \"0 \");\n");
            }
            let inside = Use { stars: 0, ..is };
            let shown = self.show(&inside, &format!("(*{place})"), false, depth);
            return format!(
                "if (!{place}) clover_put(\"0 \");\nelse {{\nclover_put(\"p \");\n{shown}}}\n"
            );
        }
        match kind {
            // Its shower does it.
            Some(Kind::Structure(_)) if is_cpp && !is.base.starts_with('#') => {
                format!("clover_show({place});\n")
            }
            Some(Kind::Structure(structure)) if !structure.is_union => {
                let structure = structure.clone();
                self.show_fields(&structure, place, depth)
            }
            Some(Kind::Structure(_)) => "clover_put(\"? \");\n".to_owned(),
            Some(Kind::Enum(names)) if !is_cpp && is.stars == 0 && !names.is_empty() => {
                names_of(names, place)
            }
            _ if is_cpp => format!("clover_show({place});\n"),
            _ if is_hidden(&is, kind) => "clover_put(\"? \");\n".to_owned(),
            // A field with only some bits has no place in memory, but its copy has.
            _ => {
                let own = self.name();
                let kind = match is.stars {
                    0 => is.base,
                    _ => "const char *".to_owned(),
                };
                format!("{{\n{kind} {own} = {place};\nCLOVER_SHOW({own});\n}}\n")
            }
        }
    }

    fn show_fields(&mut self, structure: &Structure, place: &str, depth: usize) -> String {
        let mut shown = "clover_put(\"s \");\n".to_owned();
        for field in fields_of(self.types, structure, 0) {
            if field.is_private {
                continue;
            }
            let value = self.show(&field.is, &format!("{place}.{}", field.name), false, depth);
            shown += &format!("clover_put(\"{} \");\n{value}", field.name);
        }
        shown + "clover_put(\"] \");\n"
    }

    /// In C++, a structure can be anywhere, such as in a list that the function returns. So
    /// each that the function names, and each inside of these, gets its own way to be shown.
    fn showers(&mut self, function: &Function) -> String {
        let scope = &function.returns.scope;
        let mut waiting: Vec<Use> = function
            .words
            .iter()
            .map(|word| Use {
                base: word.trim_matches(':').to_owned(),
                scope: scope.clone(),
                ..Use::default()
            })
            .collect();
        let mut known = HashSet::new();
        let mut showers = String::new();
        while let Some(is) = waiting.pop() {
            // Such as the `Point` in `std::vector<Point>`.
            if let Some((_, inside)) = is.base.split_once('<') {
                let words = inside.split(['<', '>', ',', '*', '&', ' ']);
                waiting.extend(words.filter(|it| !it.is_empty()).map(|word| Use {
                    base: word.to_owned(),
                    scope: is.scope.clone(),
                    ..Use::default()
                }));
            }
            let (is, kind) = self.types.resolve(&is);
            let Some(kind) = kind.filter(|_| known.insert(is.base.clone())) else {
                continue;
            };
            let name = &is.base;
            let shown = match kind {
                Kind::Structure(structure) => {
                    let fields = fields_of(self.types, structure, 0);
                    waiting.extend(fields.iter().map(|it| it.is.clone()));
                    // Everything else goes by what its type can do.
                    if name.starts_with('#')
                        || structure.is_union
                        || fields.iter().any(|it| it.is_private)
                        || fields.is_empty()
                    {
                        continue;
                    }
                    let structure = structure.clone();
                    self.show_fields(&structure, "value", 0)
                }
                Kind::Enum(names) if !name.starts_with('#') => names_of(names, "value"),
                _ => continue,
            };
            showers += &format!(
                "template <> struct clover_shower<{name}> {{\nstatic void show(const {name} &value) {{\n{shown}}}\n}};\n"
            );
        }
        showers
    }
}

/// A structure whose fields nobody knows here.
fn is_hidden(is: &Use, kind: Option<&Kind>) -> bool {
    let words = ["struct ", "union "];
    kind.is_none() && (words.iter().any(|it| is.base.starts_with(it)) || is.base == "FILE")
}

/// The name of an enum with this value, or the number of one without a name.
fn names_of(names: &[String], place: &str) -> String {
    let mut shown = String::new();
    for name in names {
        let short = name.rsplit("::").next().unwrap_or(name);
        shown += &format!(
            "if ((long long){place} == (long long){name}) {{ printf(\"e%lld:\", (long long){place}); clover_put_letters(\"{short}\", 1000); }} else "
        );
    }
    shown + &format!("printf(\"i%lld \", (long long){place});\n")
}
