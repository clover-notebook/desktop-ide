//! Reads and writes the settings file. It is made for people to edit, so one
//! mistake in it costs one setting, not all of them.

use std::fs;
use std::io;
use std::path::Path;

use clover_words::t;
use serde_json::{Map, Value};

use crate::settings::Settings;

#[derive(Debug, Default, PartialEq)]
pub struct Loaded {
    pub settings: Settings,
    /// What was not understood, in words for the user.
    pub problems: Vec<String>,
}

pub fn load(path: &Path) -> Loaded {
    match fs::read_to_string(path) {
        Ok(text) => read(&text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Loaded::default(),
        Err(error) => Loaded {
            problems: vec![t!("The settings can't be read: {error}", error)],
            ..Loaded::default()
        },
    }
}

pub fn read(text: &str) -> Loaded {
    let written = match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(written)) => written,
        Ok(_) => Map::new(),
        Err(error) => {
            return Loaded {
                problems: vec![t!("The settings file has a mistake: {error}", error)],
                ..Loaded::default()
            };
        }
    };
    if let Ok(settings) = serde_json::from_value::<Settings>(Value::Object(written.clone())) {
        return Loaded {
            settings: settings.sane(),
            problems: Vec::new(),
        };
    }
    // Take over one value after another, and leave out those that don't fit.
    let mut good = serde_json::to_value(Settings::default()).expect("settings are plain data");
    let mut problems = Vec::new();
    for (group, values) in &written {
        let Value::Object(values) = values else {
            problems.push(t!("\"{group}\" should be a group of settings.", group));
            continue;
        };
        for (name, value) in values {
            let mut attempt = good.clone();
            attempt[group][name] = value.clone();
            if serde_json::from_value::<Settings>(attempt.clone()).is_ok() {
                good = attempt;
            } else {
                problems.push(t!(
                    "\"{group}.{name}\" can't be {value}, so its default is used.",
                    group,
                    name,
                    value
                ));
            }
        }
    }
    let settings: Settings = serde_json::from_value(good).unwrap_or_default();
    Loaded {
        settings: settings.sane(),
        problems,
    }
}

/// Only what someone chose, so that the file is short and better defaults of a later
/// version reach everyone else. Settings that this version
/// doesn't know stay.
pub fn write(path: &Path, settings: &Settings) -> io::Result<()> {
    let defaults = serde_json::to_value(Settings::default())?;
    let mut written = match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(Value::Object(written)) => written,
            // Someone's file with a mistake is worth keeping.
            _ => {
                fs::copy(path, path.with_extension("broken.json"))?;
                Map::new()
            }
        },
        Err(_) => Map::new(),
    };
    let Value::Object(groups) = serde_json::to_value(settings)? else {
        unreachable!("settings are an object")
    };
    for (group, values) in groups {
        let mut kept = match written.remove(&group) {
            Some(Value::Object(kept)) => kept,
            _ => Map::new(),
        };
        for (name, value) in values.as_object().into_iter().flatten() {
            // One that is there already was chosen, also when it is the default again.
            if *value != defaults[&group][name] || kept.contains_key(name) {
                kept.insert(name.clone(), value.clone());
            }
        }
        if !kept.is_empty() {
            written.insert(group, Value::Object(kept));
        }
    }
    let text = serde_json::to_string_pretty(&written)? + "\n";
    clover_workspace::save::write(path, text.as_bytes()).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clover_toolchain::options::CStandard;

    #[test]
    fn writes_only_what_someone_chose() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        assert_eq!(load(&path), Loaded::default());
        fs::write(
            &path,
            r#"{ "editor": { "font_size": 16, "future": 1 }, "later": { "a": 1 } }"#,
        )
        .unwrap();
        let mut settings = load(&path).settings;
        assert_eq!(settings.editor.font_size, 16);
        settings.editor.font_size = 14;
        settings.build.options.c_standard = CStandard::C23;
        write(&path, &settings).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let written: Value = serde_json::from_str(&text).unwrap();
        let expected = serde_json::json!({
            "later": { "a": 1 }, "editor": { "font_size": 14, "future": 1 }, "build": { "c_standard": "c23" }
        });
        assert_eq!(written, expected);
        assert_eq!(load(&path).settings, settings);
    }

    #[test]
    fn a_mistake_costs_one_setting() {
        let loaded = read(
            r#"{ "editor": { "font_size": "big", "wrap": true }, "files": 3,
            "appearance": { "motion": "warp", "zoom": 9999 } }"#,
        );
        assert!(loaded.settings.editor.wrap);
        assert_eq!(loaded.settings.editor.font_size, 14);
        assert_eq!(loaded.settings.appearance.zoom, 300);
        assert_eq!(loaded.problems.len(), 3);
    }

    #[test]
    fn a_broken_file_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, "{ \"editor\": ").unwrap();
        assert_eq!(load(&path).problems.len(), 1);
        write(&path, &Settings::default()).unwrap();
        let kept = fs::read_to_string(folder.path().join("settings.broken.json")).unwrap();
        assert_eq!(kept, "{ \"editor\": ");
    }
}
