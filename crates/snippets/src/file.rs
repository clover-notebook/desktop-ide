//! Reads and writes files with snippets, in the form of VS Code.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::Snippet;

#[derive(Deserialize)]
struct Entry {
    #[serde(default)]
    prefix: Lines,
    body: Lines,
    #[serde(default)]
    scope: String,
}

#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Lines {
    #[default]
    None,
    One(String),
    Many(Vec<String>),
}

#[derive(Serialize)]
struct Written<'a> {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    prefix: &'a Vec<String>,
    body: Vec<&'a str>,
    #[serde(skip_serializing_if = "String::is_empty")]
    scope: String,
}

impl Lines {
    fn into_vec(self) -> Vec<String> {
        match self {
            Self::None => Vec::new(),
            Self::One(line) => vec![line],
            Self::Many(lines) => lines,
        }
    }
}

/// Reads a file. `language` is what a file such as `cpp.json` of VS Code is for, whose
/// snippets don't say it themselves.
pub fn read(text: &str, language: Option<&str>) -> Result<Vec<Snippet>, String> {
    let text = plain_json(text.trim_start_matches('\u{feff}'));
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let all: Map<String, Value> =
        serde_json::from_str(&text).map_err(|error| format!("It can't be read: {error}."))?;
    let all = all.into_iter().map(|(name, value)| {
        let entry: Entry = serde_json::from_value(value)
            .map_err(|_| format!("The snippet \"{name}\" has no code."))?;
        let own = entry.scope.split(',').map(str::trim);
        let mut languages: Vec<String> = own
            .filter(|own| !own.is_empty())
            .map(str::to_owned)
            .collect();
        if languages.is_empty() {
            languages.extend(language.map(str::to_owned));
        }
        let words = entry.prefix.into_vec().into_iter();
        Ok(Snippet {
            is_statement: false,
            name,
            words: words.filter(|word| !word.trim().is_empty()).collect(),
            body: entry.body.into_vec().join("\n").replace("\r\n", "\n"),
            languages,
        })
    });
    all.collect()
}

pub fn write(all: &[Snippet]) -> String {
    let entries = all.iter().map(|snippet| {
        let entry = Written {
            prefix: &snippet.words,
            body: snippet.body.split('\n').collect(),
            scope: snippet.languages.join(","),
        };
        let entry = serde_json::to_value(entry).expect("a snippet is only text");
        (snippet.name.clone(), entry)
    });
    let all: Map<String, Value> = entries.collect();
    serde_json::to_string_pretty(&all).expect("snippets are only text") + "\n"
}

/// VS Code allows comments and commas before a closing bracket.
fn plain_json(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    // A comma and the space after it, until it is clear what follows.
    let mut waiting: Option<String> = None;
    let mut is_text = false;
    while let Some(letter) = letters.next() {
        if is_text {
            plain.push(letter);
            match letter {
                '\\' => plain.extend(letters.next()),
                '"' => is_text = false,
                _ => {}
            }
            continue;
        }
        if letter == '/' && letters.next_if_eq(&'/').is_some() {
            while letters.next_if(|letter| *letter != '\n').is_some() {}
            continue;
        }
        if letter == '/' && letters.next_if_eq(&'*').is_some() {
            let mut last = ' ';
            for letter in letters.by_ref() {
                if last == '*' && letter == '/' {
                    break;
                }
                last = letter;
            }
            continue;
        }
        if let Some(space) = &mut waiting {
            if letter.is_whitespace() {
                space.push(letter);
                continue;
            }
            if !matches!(letter, '}' | ']') {
                plain.push(',');
            }
            plain.push_str(space);
            waiting = None;
        }
        if letter == ',' {
            waiting = Some(String::new());
            continue;
        }
        is_text = letter == '"';
        plain.push(letter);
    }
    if waiting.is_some() {
        plain.push(',');
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"{
  // Place your snippets for c here.
  "Print to console": {
    "prefix": "log", /* a word */
    "body": [
      "printf(\"$1 // no comment\\n\");",
      "$2",
    ],
    "description": "Log output"
  },
  "For every file": { "scope": "c,cpp", "prefix": ["a", "b"], "body": "x" },
}"#;

    #[test]
    fn reads_files_of_vs_code() {
        let all = read(EXAMPLE, Some("c")).unwrap();
        assert_eq!(all[0].name, "Print to console");
        assert_eq!(all[0].words, ["log"]);
        assert_eq!(all[0].body, "printf(\"$1 // no comment\\n\");\n$2");
        assert_eq!(all[0].languages, ["c"]);
        assert_eq!(all[1].words, ["a", "b"]);
        assert_eq!(all[1].languages, ["c", "cpp"]);
        assert!(all[1].is_for("cpp") && !all[0].is_for("cpp"));
        assert_eq!(read("", None).unwrap(), []);
        assert_eq!(read("// nothing yet\n", None).unwrap(), []);
    }

    #[test]
    fn says_what_is_wrong() {
        assert!(read("{", None).unwrap_err().contains("can't be read"));
        assert!(read("[]", None).unwrap_err().contains("can't be read"));
        assert!(read("{\"a\": {}}", None).unwrap_err().contains("\"a\""));
        assert!(read("{\"a\": {\"body\": \"\"},,}", None).is_err());
    }

    #[test]
    fn writes_what_it_reads() {
        let all = read(EXAMPLE, Some("c")).unwrap();
        assert_eq!(read(&write(&all), None).unwrap(), all);
    }
}
