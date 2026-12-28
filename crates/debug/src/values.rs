//! What a stopped program looks like: threads, functions that called each other,
//! and variables.

use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Thread {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Source {
    path: Option<PathBuf>,
}

/// A function that is running, or waiting for the one that it called.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    source: Option<Source>,
    #[serde(default)]
    line: u32,
}

impl Frame {
    /// The file and the line, counted from 1. Functions of the system have none.
    pub fn place(&self) -> Option<(&Path, u32)> {
        let path = self.source.as_ref()?.path.as_deref()?;
        (self.line > 0).then_some((path, self.line))
    }

    /// The name without the types of its arguments, which take much space.
    pub fn short_name(&self) -> &str {
        // Not at "operator()", and not at the brackets of "(anonymous namespace)".
        let name = &self.name;
        let from = name.find("operator()").map_or(0, |at| at + 10);
        let end = name[from..].char_indices().find(|&(at, letter)| {
            letter == '(' && !name[from + at..].starts_with("(anonymous") && from + at > 0
        });
        end.map_or(name, |(at, _)| &name[..from + at])
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub name: String,
    pub variables_reference: i64,
    #[serde(default)]
    pub presentation_hint: Option<String>,
}

impl Scope {
    /// LLDB has them in every function, and they are seldom wanted.
    pub fn is_registers(&self) -> bool {
        self.presentation_hint.as_deref() == Some("registers") || self.name == "Registers"
    }

    pub fn is_local(&self) -> bool {
        matches!(
            self.presentation_hint.as_deref(),
            Some("locals" | "arguments")
        ) || self.name == "Locals"
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Declaration {
    path: Option<PathBuf>,
    line: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
struct Extensions {
    declaration: Option<Declaration>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variable {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    /// How to write it in code, such as `list->first`.
    #[serde(default)]
    pub evaluate_name: Option<String>,
    /// Where the parts of it are asked for. 0 if it has none.
    #[serde(default)]
    pub variables_reference: i64,
    #[serde(default, rename = "$__lldb_extensions")]
    extensions: Extensions,
}

impl Variable {
    /// An answer in the form of a variable, so that both can be listed.
    pub fn of(name: &str, value: Value) -> Self {
        Self {
            name: name.to_owned(),
            value: value.result,
            kind: value.kind,
            evaluate_name: None,
            variables_reference: value.variables_reference,
            extensions: Extensions::default(),
        }
    }

    /// The name in the code. LLDB adds the place when a name is there twice, as in
    /// `i @ main.c:5`.
    pub fn plain_name(&self) -> &str {
        self.name.split(" @ ").next().unwrap_or_default()
    }

    pub fn has_parts(&self) -> bool {
        self.variables_reference > 0
    }

    /// A pointer that nothing better is known about than where it points.
    pub fn is_address(&self) -> bool {
        let value = self.shown();
        let digits = value.strip_prefix("0x");
        let is_hexadecimal = |digits: &str| digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        digits.is_some_and(is_hexadecimal) && self.kind.as_deref().is_some_and(is_pointer)
    }

    /// Another name for something, whose own value is only an address.
    pub fn is_reference(&self) -> bool {
        self.kind.as_deref().is_some_and(|kind| kind.ends_with('&'))
    }

    /// Takes the value of what a reference stands for.
    pub fn follow(&mut self, value: Value) {
        self.value = value.result;
        self.variables_reference = value.variables_reference;
    }

    /// Where it was declared, if the debugger says so.
    pub fn declared_at(&self) -> Option<u32> {
        self.extensions.declaration.as_ref()?.line
    }

    /// The file of that line.
    pub fn declared_in(&self) -> Option<&Path> {
        self.extensions.declaration.as_ref()?.path.as_deref()
    }

    /// The value as people want to read it.
    pub fn shown(&self) -> String {
        shown(&self.value, self.kind.as_deref())
    }
}

/// An answer for the pointer comes as LLDB prints a variable, `(int) count = 5`.
/// Where the parts are written out, everything is there already.
pub fn without_name(value: &str) -> &str {
    let is_printed = value.starts_with('(') && !value.lines().next().is_some_and(is_a_group);
    let after = is_printed.then(|| value.split_once(" = ")).flatten();
    after.map_or(value, |(_, value)| value)
}

/// `(x = 1, y = 2)`, a small structure on one line.
fn is_a_group(line: &str) -> bool {
    let end = line.find(')').unwrap_or(line.len());
    line[..end].contains(" = ")
}

/// LLDB writes the type and the address of a structure, as in `Point @ 0x7ff…`,
/// and all sixteen digits of a pointer.
pub fn shown(value: &str, kind: Option<&str>) -> String {
    let value = value.trim();
    if let Some((before, address)) = value.rsplit_once(" @ 0x")
        && address.bytes().all(|byte| byte.is_ascii_hexdigit())
        && (kind == Some(before) || !before.contains(['"', '{', '=']))
    {
        return "{…}".to_owned();
    }
    let Some(rest) = value.strip_prefix("0x") else {
        return tidy(value, kind == Some("float"));
    };
    let digits = rest.bytes().take_while(u8::is_ascii_hexdigit).count();
    let (number, after) = rest.split_at(digits);
    let number = number.trim_start_matches('0');
    match (number, kind.is_some_and(is_pointer)) {
        // A number that someone wants to see in this form keeps its zeros.
        (_, false) => value.to_owned(),
        ("", true) => format!("nullptr{after}"),
        (number, true) => format!("0x{number}{after}"),
    }
}

/// LLDB writes 5.972e24 as 5.9720000000000003E+24. This writes the shortest form
/// that is the same number for the computer, everywhere except in texts.
fn tidy(value: &str, is_float: bool) -> String {
    let is_of_number = |letter: char| letter.is_ascii_alphanumeric() || "_.+-".contains(letter);
    let mut tidied = String::with_capacity(value.len());
    for (index, part) in value.split('"').enumerate() {
        if index > 0 {
            tidied.push('"');
        }
        if index % 2 == 1 {
            tidied += part;
            continue;
        }
        let mut rest = part;
        while !rest.is_empty() {
            let end = rest.find(|letter| !is_of_number(letter));
            let (word, after) = rest.split_at(end.unwrap_or(rest.len()));
            tidied += &tidy_number(word, is_float);
            let next = after.find(is_of_number).unwrap_or(after.len());
            tidied += &after[..next];
            rest = &after[next..];
        }
    }
    tidied
}

fn tidy_number(word: &str, is_float: bool) -> String {
    let digits = word.trim_start_matches('-');
    if !digits.starts_with(|first: char| first.is_ascii_digit()) || !digits.contains('.') {
        return word.to_owned();
    }
    let scientific = digits.contains(['E', 'e']);
    let shortest = if is_float {
        word.parse::<f32>().map(|number| match scientific {
            true => format!("{number:e}"),
            false => number.to_string(),
        })
    } else {
        word.parse::<f64>().map(|number| match scientific {
            true => format!("{number:e}"),
            false => number.to_string(),
        })
    };
    // A structure doesn't say which of its numbers are floats, so there they keep
    // the digits that LLDB gave.
    let shortest = shortest.ok().filter(|number| number.len() <= word.len());
    shortest.unwrap_or_else(|| word.to_owned())
}

fn is_pointer(kind: &str) -> bool {
    let kind = kind.trim_end();
    kind.ends_with('*') || kind.ends_with("* const") || kind.contains("(*") || kind.ends_with('&')
}

/// The answer to a question such as `list.size() * 2`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Value {
    #[serde(default)]
    pub result: String,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub variables_reference: i64,
}

impl Value {
    pub fn shown(&self) -> String {
        shown(&self.result, self.kind.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_what_the_pointer_already_shows() {
        assert_eq!(without_name("(int) count = 5"), "5");
        assert_eq!(
            without_name("(Vec2) sum = (x = 1, y = 2)"),
            "(x = 1, y = 2)"
        );
        assert_eq!(without_name("(x = 1, y = 2)"), "(x = 1, y = 2)");
        assert_eq!(without_name("12"), "12");
    }

    #[test]
    fn shortens_values() {
        assert_eq!(shown("P @ 0x7fffa30ad800", Some("P")), "{…}");
        assert_eq!(
            shown("0x00007fffa30ada98", Some("char **")),
            "0x7fffa30ada98"
        );
        assert_eq!(
            shown("0x000055d0 \"hé 0x00\"", Some("const char *")),
            "0x55d0 \"hé 0x00\""
        );
        assert_eq!(shown("0x0000000000000000", Some("int *")), "nullptr");
        assert_eq!(shown("0x00ff", Some("int")), "0x00ff");
        assert_eq!(shown("\"me @ 0x12\"", Some("std::string")), "\"me @ 0x12\"");
        assert_eq!(shown("size=3", Some("std::vector<int>")), "size=3");
        assert_eq!(shown("-5", Some("int")), "-5");
    }

    #[test]
    fn writes_numbers_short_but_exactly() {
        let double = |value| shown(value, Some("double"));
        assert_eq!(double("5.9720000000000003E+24"), "5.972e24");
        assert_eq!(double("1.8631076416861694E-8"), "1.8631076416861694e-8");
        assert_eq!(double("2.279E+11"), "2.279e11");
        assert_eq!(double("2.0"), "2");
        assert_eq!(double("0.10000000000000001"), "0.1");
        assert_eq!(double("-29578.708200342808"), "-29578.708200342808");
        assert_eq!(double("86400"), "86400");
        assert_eq!(double("NaN"), "NaN");
        assert_eq!(shown("0.100000001", Some("float")), "0.1");
        assert_eq!(
            shown(
                "{name:\"v 0.10000000000000001\", x:0.10000000000000001}",
                None
            ),
            "{name:\"v 0.10000000000000001\", x:0.1}"
        );
        assert_eq!(shown("1.2.30000", Some("Version")), "1.2.30000");
    }

    #[test]
    fn shortens_names() {
        let name = |name: &str| {
            let frame = Frame {
                id: 1,
                name: name.into(),
                source: None,
                line: 0,
            };
            frame.short_name().to_owned()
        };
        assert_eq!(name("main"), "main");
        assert_eq!(name("World::update(float, int)"), "World::update");
        assert_eq!(
            name("(anonymous namespace)::go(int)"),
            "(anonymous namespace)::go"
        );
        assert_eq!(name("Sum::operator()(int) const"), "Sum::operator()");
    }

    #[test]
    fn reads_a_variable() {
        let text = r#"{"$__lldb_extensions":{"declaration":{"line":8,"path":"/t.cpp"},"value":"1"},
            "evaluateName":"argc","id":-1,"name":"argc","type":"int","value":"1","variablesReference":0}"#;
        let variable: Variable = serde_json::from_str(text).unwrap();
        assert_eq!(variable.declared_at(), Some(8));
        assert!(!variable.has_parts());
        let least: Variable = serde_json::from_str(r#"{"name":"x"}"#).unwrap();
        assert_eq!(least.declared_at(), None);
    }
}
