//! What `clover-library.json` can say. The web IDE reads the same file. Every field is
//! optional: the app works out the rest from the files.

use std::sync::LazyLock;

use clover_words::t;
use regex::Regex;
use serde_json::{Map, Value};

pub const NAME: &str = "clover-library.json";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub name: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub license: Option<String>,
    pub documentation: Option<String>,
    pub include: Option<Vec<String>>,
    pub headers: Option<Vec<String>>,
    pub sources: Option<Vec<String>>,
    pub examples: Option<Vec<String>>,
    /// `NAME` or `NAME=value`.
    pub defines: Vec<String>,
    pub c_standard: Option<String>,
    pub cpp_standard: Option<String>,
}

static DEFINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_]\w*(=[^\n\r\x00]*)?$").expect("it is right"));

pub fn read(text: &str) -> Result<Manifest, String> {
    let data: Value = serde_json::from_str(text)
        .map_err(|error| t!("{NAME} is not valid JSON: {error}.", NAME, error))?;
    let Value::Object(data) = data else {
        return Err(t!("{name} must hold an object in { }.", name = NAME));
    };
    let (c_standard, cpp_standard) = standard(&data)?;
    Ok(Manifest {
        name: words(&data, "name")?,
        version: words(&data, "version")?,
        description: words(&data, "description")?,
        license: words(&data, "license")?,
        documentation: link(&data)?,
        include: list(&data, "include")?,
        headers: list(&data, "headers")?,
        sources: list(&data, "sources")?,
        examples: list(&data, "examples")?,
        defines: defines(&data)?,
        c_standard,
        cpp_standard,
    })
}

fn wrong(field: &str, expected: &str) -> String {
    t!(
        "{NAME}: “{field}” must be {expected}.",
        NAME,
        field,
        expected
    )
}

fn words(data: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match data.get(field) {
        None => Ok(None),
        Some(Value::String(text)) if text.chars().count() <= 300 => {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            Ok(Some(text).filter(|text| !text.is_empty()))
        }
        Some(_) => Err(wrong(field, t("a short text"))),
    }
}

fn list(data: &Map<String, Value>, field: &str) -> Result<Option<Vec<String>>, String> {
    let Some(value) = data.get(field) else {
        return Ok(None);
    };
    let texts = value.as_array().and_then(|list| {
        let texts = list.iter().map(|item| Some(item.as_str()?.to_owned()));
        texts.collect::<Option<Vec<_>>>()
    });
    texts
        .map(Some)
        .ok_or_else(|| wrong(field, t("a list of texts")))
}

fn link(data: &Map<String, Value>) -> Result<Option<String>, String> {
    let link = words(data, "documentation")?;
    match &link {
        Some(link) if !link.starts_with("https://") || link.contains(' ') => Err(wrong(
            "documentation",
            t("a link that starts with https://"),
        )),
        _ => Ok(link),
    }
}

fn defines(data: &Map<String, Value>) -> Result<Vec<String>, String> {
    let defines: Option<Vec<String>> = match data.get("defines") {
        None => return Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect(),
        Some(Value::Object(values)) => values
            .iter()
            .map(|(name, value)| match value {
                Value::Bool(true) => Some(name.clone()),
                Value::String(text) if text.is_empty() => Some(name.clone()),
                Value::String(text) => Some(format!("{name}={text}")),
                Value::Number(_) | Value::Bool(_) => Some(format!("{name}={value}")),
                _ => None,
            })
            .collect(),
        Some(_) => None,
    };
    defines
        .filter(|list| list.iter().all(|define| DEFINE.is_match(define)))
        .ok_or_else(|| wrong("defines", t("an object such as { \"MAX_ITEMS\": 64 }")))
}

/// The one for files in C, or the one for files in C++.
fn standard(data: &Map<String, Value>) -> Result<(Option<String>, Option<String>), String> {
    let problem = || wrong("standard", t("a standard such as c11 or c++20"));
    let Some(value) = data.get("standard") else {
        return Ok((None, None));
    };
    let name = value.as_str().ok_or_else(problem)?;
    let rest = name.strip_prefix("gnu").or_else(|| name.strip_prefix('c'));
    let rest = rest.ok_or_else(problem)?;
    match rest.strip_prefix("++") {
        Some("98" | "03" | "11" | "14" | "17" | "20" | "23" | "26") => {
            Ok((None, Some(name.to_owned())))
        }
        None if matches!(rest, "89" | "90" | "99" | "11" | "17") => {
            Ok((Some(name.to_owned()), None))
        }
        _ => Err(problem()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_web_version_reads() {
        let manifest = read(
            r#"{ "name": " greet ", "standard": "c11", "include": ["include"],
                 "defines": { "MAX": 32, "FAST": true, "OFF": false, "TEXT": "\"a b\"" } }"#,
        )
        .unwrap();
        assert_eq!(manifest.name.as_deref(), Some("greet"));
        assert_eq!(manifest.c_standard.as_deref(), Some("c11"));
        assert_eq!(manifest.include, Some(vec!["include".to_owned()]));
        let defines = ["MAX=32", "FAST", "OFF=false", "TEXT=\"a b\""];
        assert_eq!(manifest.defines, defines);
        assert_eq!(read("{}"), Ok(Manifest::default()));
    }

    #[test]
    fn says_which_field_is_wrong() {
        for (text, field) in [
            (r#"{ "name": 3 }"#, "name"),
            (r#"{ "sources": "src/*.c" }"#, "sources"),
            (r#"{ "defines": { "A B": 1 } }"#, "defines"),
            (r#"{ "defines": ["A\n-fplugin=x"] }"#, "defines"),
            (r#"{ "standard": "c11 -o x" }"#, "standard"),
            (r#"{ "documentation": "file:///etc" }"#, "documentation"),
        ] {
            assert!(read(text).unwrap_err().contains(field), "{text}");
        }
        assert!(read("[]").is_err() && read("{").is_err());
    }
}
