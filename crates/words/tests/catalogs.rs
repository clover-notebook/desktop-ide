//! Compares the catalogs with the texts in the code of all crates. After a text was added
//! or changed, this writes its new line into every catalog and removes the old one:
//!
//! ```sh
//! cargo test -p clover-words --test catalogs -- --ignored
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use clover_words::Language;
use serde_json::{Map, Value, json};

/// Each English text. Those of `plural` have their form for one thing.
type Texts = BTreeMap<String, Option<String>>;

fn crates() -> PathBuf {
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    own.parent().unwrap().to_owned()
}

fn files(folder: &Path, ending: &str, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, ending, found);
        } else if path.to_string_lossy().ends_with(ending) {
            found.push(path);
        }
    }
}

/// The text that starts at a quote, and what follows it.
fn text(code: &str) -> Option<(String, &str)> {
    let mut rest = code.trim_start().strip_prefix('"')?.chars();
    let mut text = String::new();
    loop {
        match rest.next()? {
            '"' => return Some((text, rest.as_str())),
            '\\' => match rest.next()? {
                '\n' => rest = rest.as_str().trim_start().chars(),
                'n' => text.push('\n'),
                't' => text.push('\t'),
                'u' => {
                    let (code, after) = rest.as_str().strip_prefix('{')?.split_once('}')?;
                    text.push(char::from_u32(u32::from_str_radix(code, 16).ok()?)?);
                    rest = after.chars();
                }
                other => text.push(other),
            },
            other => text.push(other),
        }
    }
}

/// What follows each call of a function or macro.
fn calls<'a>(code: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    code.match_indices(name).filter_map(move |(at, _)| {
        let before = code[..at].chars().next_back();
        let is_own = before.is_none_or(|it| !it.is_alphanumeric() && !"_.".contains(it));
        is_own.then_some(&code[at + name.len()..])
    })
}

/// The first argument may be anything, such as `files.len()`.
fn after_argument(code: &str) -> Option<&str> {
    let mut depth = 0;
    let end = code.find(|it| {
        depth += match it {
            '(' | '[' | '{' => 1,
            ')' | ']' | '}' => -1,
            _ => 0,
        };
        depth == 0 && it == ','
    })?;
    Some(&code[end + 1..])
}

/// Tables that macros turn into code, which calls `t` with some texts of a line.
const TABLES: [(&str, &str, &[usize]); 3] = [
    ("settings/src/commands.rs", "commands! {", &[1]),
    ("toolchain/src/options.rs", "choices! {", &[1]),
    ("blocks/src/tools.rs", "tools! {", &[0, 1]),
];

/// Names of standards are the same in every language.
fn is_name(text: &str) -> bool {
    text.trim_start_matches("GNU ")
        .trim_start_matches('C')
        .trim_start_matches("++")
        .chars()
        .all(|it| it.is_ascii_digit())
}

fn table(code: &str, which: &[usize], texts: &mut Texts) {
    let end = code.find("\n}").unwrap_or(code.len());
    for mut line in code[..end].lines() {
        let mut found = Vec::new();
        while let Some(at) = line.find('"') {
            let Some((one, rest)) = text(&line[at..]) else {
                break;
            };
            found.push(one);
            line = rest;
        }
        let own = which.iter().filter_map(|&at| found.get(at));
        let own = own.filter(|text| !is_name(text));
        texts.extend(own.map(|text| (text.clone(), None)));
    }
}

fn texts() -> Texts {
    let mut texts = Texts::new();
    let mut paths = Vec::new();
    files(&crates(), ".rs", &mut paths);
    for path in paths {
        let name = path.to_string_lossy().replace('\\', "/");
        if !name.contains("/src/") || name.contains("/files/") {
            continue;
        }
        let code = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        let code = code.split("#[cfg(test)]\nmod tests").next().unwrap();
        let is_code = |line: &&str| !line.trim_start().starts_with("//");
        let code: String = code.split_inclusive('\n').filter(is_code).collect();
        for call in ["t(", "t!(", "msg("] {
            for rest in calls(&code, call) {
                if let Some((text, _)) = text(rest) {
                    texts.entry(text).or_default();
                }
            }
        }
        for rest in calls(&code, "plural(") {
            let found = after_argument(rest).and_then(text).and_then(|(one, rest)| {
                let (other, _) = text(rest.strip_prefix(',')?)?;
                Some((other, Some(one)))
            });
            texts.extend(found);
        }
        for (file, start, which) in TABLES {
            if name.ends_with(file) {
                for part in code.split(start).skip(1) {
                    table(part, which, &mut texts);
                }
            }
        }
    }
    let mut recipes = Vec::new();
    files(
        &crates().join("libraries/catalog"),
        "library.json",
        &mut recipes,
    );
    for path in recipes {
        let recipe: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let own = ["summary", "about", "terms"].into_iter();
        let own = own.filter_map(|name| Some((recipe[name].as_str()?.to_owned(), None)));
        texts.extend(own);
    }
    texts.remove("");
    texts
}

fn path_of(language: Language) -> PathBuf {
    crates().join(format!("words/catalogs/{}.json", language.id()))
}

fn catalog(language: Language) -> Map<String, Value> {
    serde_json::from_slice(&fs::read(path_of(language)).unwrap()).unwrap()
}

fn others() -> impl Iterator<Item = Language> {
    let all = Language::ALL.into_iter();
    all.filter(|&language| language != Language::English)
}

/// The names in brackets.
fn names(text: &str) -> BTreeSet<&str> {
    let parts = text.split('{').skip(1);
    let names = parts.filter_map(|part| Some(part.split_once('}')?.0));
    let is_name = |name: &&str| {
        !name.is_empty() && name.bytes().all(|it| it.is_ascii_lowercase() || it == b'_')
    };
    names.filter(is_name).collect()
}

#[test]
fn finds_the_texts() {
    let texts = texts();
    assert!(texts.len() > 2000, "{}", texts.len());
    for known in [
        "New file",
        "Relaxed",
        "Makes the names of a header known",
        "Games and graphics: windows, 2D, 3D, sound, input and text.",
    ] {
        assert!(texts.contains_key(known), "{known}");
    }
    assert!(!texts.contains_key("GNU C++23"));
}

#[test]
fn has_every_text_in_every_language() {
    let texts = texts();
    let mut wrong = Vec::new();
    for language in others() {
        let catalog = catalog(language);
        let mut say = |what: &str, text: &str| {
            wrong.push(format!("{}: {what}: {text}", language.id()));
        };
        for unused in catalog.keys().filter(|text| !texts.contains_key(*text)) {
            say("nothing uses", unused);
        }
        for (english, one) in &texts {
            let wanted = names(english);
            match (catalog.get(english), one) {
                (Some(Value::String(own)), None) if !own.is_empty() => {
                    if names(own) != wanted {
                        say("other names in brackets", english);
                    }
                    let ends = |text: &str| text.trim() == text;
                    if ends(own) != ends(english) {
                        say("other spaces at an end", english);
                    }
                }
                (Some(Value::Object(forms)), Some(_)) => {
                    let known: BTreeSet<_> = forms.keys().map(String::as_str).collect();
                    let needed = language.forms().iter().map(|form| form.id()).collect();
                    if known != needed {
                        say("other forms", english);
                    }
                    for (form, own) in forms {
                        let own = own.as_str().unwrap_or_default();
                        // "One file" can do without the number.
                        let mut missing =
                            wanted.difference(&names(own)).copied().collect::<Vec<_>>();
                        if matches!(form.as_str(), "zero" | "one" | "two") {
                            missing.retain(|name| *name != "count");
                        }
                        if own.is_empty() || !missing.is_empty() || !names(own).is_subset(&wanted) {
                            say(&format!("the form “{form}”"), english);
                        }
                    }
                }
                _ => say("no translation", english),
            }
        }
    }
    let count = wrong.len();
    wrong.truncate(40);
    assert!(count == 0, "{count} in all:\n{}", wrong.join("\n"));
}

#[test]
#[ignore = "changes the catalogs"]
fn write_missing_lines() {
    let texts = texts();
    for language in others() {
        let old = catalog(language);
        let line = |(english, one): (&String, &Option<String>)| {
            let empty = match one {
                Some(_) => {
                    let forms = language.forms().iter();
                    Value::Object(
                        forms
                            .map(|form| (form.id().to_owned(), json!("")))
                            .collect(),
                    )
                }
                None => json!(""),
            };
            let known = old.get(english);
            let known = known.filter(|known| known.is_object() == one.is_some());
            (english.clone(), known.cloned().unwrap_or(empty))
        };
        let new: Map<String, Value> = texts.iter().map(line).collect();
        let text = serde_json::to_string_pretty(&new).unwrap() + "\n";
        fs::write(path_of(language), text).unwrap();
    }
}
