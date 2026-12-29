//! Settings and snippets, joined one value at a time, so that a new theme on one computer
//! and a new font on another both reach every computer.

use std::fs;
use std::io;
use std::path::PathBuf;

use serde_json::{Map, Value};

/// Where they are in the repository.
pub const PLACE: &str = ".clover-desktop";

/// A file with settings.
#[derive(Clone, Debug)]
pub struct Shared {
    pub name: &'static str,
    pub path: PathBuf,
    /// How deep the values are that belong together: `editor.font` is 2.
    pub depth: usize,
    /// Those that only make sense on this computer, such as `build.compiler`.
    pub own: &'static [&'static str],
}

impl Shared {
    /// Nothing if someone made a mistake in the file. Then it stays as it is.
    pub fn read(&self) -> io::Result<Option<Value>> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(parse(&bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(Some(Value::Object(Map::new())))
            }
            Err(error) => Err(error),
        }
    }

    pub fn write(&self, value: &Value) -> io::Result<()> {
        clover_workspace::save::write(&self.path, text(value).as_bytes()).map(drop)
    }

    /// Without the values of this computer.
    pub fn shared(&self, value: &Value) -> Value {
        let mut value = value.clone();
        for own in self.own {
            if let Some((group, name)) = own.split_once('.')
                && let Some(Value::Object(group)) = value.get_mut(group)
            {
                group.shift_remove(name);
            }
        }
        without_empty(value, self.depth)
    }

    /// Puts what all computers have into the file of this one.
    pub fn with(&self, mine: &Value, shared: &Value) -> Value {
        let mut all = shared.clone();
        for own in self.own {
            if let Some((group, name)) = own.split_once('.')
                && let Some(value) = mine.get(group).and_then(|group| group.get(name))
                && let Some(all) = all.as_object_mut()
            {
                let group = all.entry(group).or_insert_with(|| Map::new().into());
                group[name] = value.clone();
            }
        }
        all
    }
}

pub fn parse(bytes: &[u8]) -> Option<Value> {
    serde_json::from_slice(bytes).ok().filter(Value::is_object)
}

pub fn text(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("only settings") + "\n"
}

fn without_empty(value: Value, depth: usize) -> Value {
    match value {
        Value::Object(map) if depth > 1 => map
            .into_iter()
            .map(|(name, value)| (name, without_empty(value, depth - 1)))
            .filter(|(_, value)| value.as_object().is_none_or(|map| !map.is_empty()))
            .collect(),
        other => other,
    }
}

/// Joins both sides. `before` is what they had after the last sync. If both changed the
/// same value, this computer wins, because someone just did it here. Without `before`,
/// this computer is new, and what the others have wins.
pub fn join(mine: &Value, before: Option<&Value>, theirs: &Value, depth: usize) -> Value {
    let (Value::Object(a), Value::Object(b)) = (mine, theirs) else {
        return theirs.clone();
    };
    let mut all = Map::new();
    let more = a.keys().filter(|name| !b.contains_key(*name));
    for name in b.keys().chain(more) {
        let (a, b) = (a.get(name), b.get(name));
        let was = before.map(|before| before.get(name));
        let empty = Value::Object(Map::new());
        let is_group = |it: Option<&Value>| it.is_none_or(Value::is_object);
        let value = if depth > 1 && is_group(a) && is_group(b) {
            let was = was.map(|was| was.unwrap_or(&empty));
            let joined = join(a.unwrap_or(&empty), was, b.unwrap_or(&empty), depth - 1);
            Some(joined).filter(|it| it.as_object().is_none_or(|map| !map.is_empty()))
        } else {
            match was {
                None => b.or(a).cloned(),
                Some(was) if a == was => b.cloned(),
                Some(_) => a.cloned(),
            }
        };
        if let Some(value) = value {
            all.insert(name.clone(), value);
        }
    }
    Value::Object(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn joins_single_values() {
        let before = json!({ "editor": { "font": "A", "size": 1, "wrap": true } });
        let mine = json!({ "editor": { "font": "B", "size": 1 }, "files": { "trim": true } });
        let theirs = json!({ "editor": { "font": "A", "size": 2, "wrap": true, "vim": true } });
        assert_eq!(
            join(&mine, Some(&before), &theirs, 2),
            json!({ "editor": { "font": "B", "size": 2, "vim": true }, "files": { "trim": true } })
        );
        // The same value on both sides: this computer.
        let theirs = json!({ "editor": { "font": "C", "size": 1 } });
        assert_eq!(
            join(&mine, Some(&before), &theirs, 2)["editor"]["font"],
            "B"
        );
        // A new computer takes what the others have.
        assert_eq!(
            join(&mine, None, &theirs, 2),
            json!({ "editor": { "font": "C", "size": 1 }, "files": { "trim": true } })
        );
        // The last value of a group went back to its default here.
        let before = json!({ "files": { "trim": true } });
        assert_eq!(join(&json!({}), Some(&before), &before, 2), json!({}));
    }

    #[test]
    fn a_computer_keeps_what_is_only_its_own() {
        let file = Shared {
            name: "settings.json",
            path: PathBuf::new(),
            depth: 2,
            own: &["build.compiler", "build.downloads"],
        };
        let mine = json!({ "build": { "compiler": "/usr/bin/gcc", "level": 1 } });
        assert_eq!(file.shared(&mine), json!({ "build": { "level": 1 } }));
        let only = json!({ "build": { "compiler": "/usr/bin/gcc" } });
        assert_eq!(file.shared(&only), json!({}));
        assert_eq!(
            file.with(&mine, &json!({ "editor": { "size": 3 } })),
            json!({ "editor": { "size": 3 }, "build": { "compiler": "/usr/bin/gcc" } })
        );
    }
}
