//! Which keys start which command.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::commands::Command;
use crate::settings::Shortcuts;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShortcutSet {
    #[default]
    Clover,
    VsCode,
    CLion,
}

impl ShortcutSet {
    pub const ALL: [Self; 3] = [Self::Clover, Self::VsCode, Self::CLion];

    pub fn label(self) -> &'static str {
        match self {
            Self::Clover => "Clover Notebook",
            Self::VsCode => "VS Code",
            Self::CLion => "CLion",
        }
    }
}

const MODIFIERS: [&str; 5] = ["mod", "ctrl", "alt", "shift", "cmd"];

/// Whether this is a combination such as `mod-shift-f`.
pub fn is_valid(keys: &str) -> bool {
    let (modifiers, key) = split(keys);
    let known = |part: &str| MODIFIERS.contains(&part);
    let named = |key: &str| {
        let function = key
            .strip_prefix('f')
            .and_then(|number| number.parse::<u8>().ok());
        function.is_some_and(|number| (1..=24).contains(&number))
            || [
                "up",
                "down",
                "left",
                "right",
                "enter",
                "tab",
                "escape",
                "space",
                "backspace",
                "delete",
                "insert",
                "home",
                "end",
                "pageup",
                "pagedown",
            ]
            .contains(&key)
    };
    let letter = key.chars().count() == 1 && !key.contains(char::is_whitespace);
    // A letter alone would stop people from typing it.
    modifiers.iter().all(|part| known(part))
        && (named(key) || letter && modifiers.iter().any(|part| *part != "shift"))
}

/// The last part is the key, which can be a dash itself: `mod--`.
fn split(keys: &str) -> (Vec<&str>, &str) {
    let at = match keys.strip_suffix('-') {
        Some(rest) => rest.len(),
        None => keys.rfind('-').map_or(0, |at| at + 1),
    };
    let modifiers = keys[..at].trim_end_matches('-');
    let modifiers = if modifiers.is_empty() {
        Vec::new()
    } else {
        modifiers.split('-').collect()
    };
    (modifiers, &keys[at..])
}

/// The keys for this system: `mod` is Command on a Mac and Ctrl elsewhere.
pub fn for_system(keys: &str, mac: bool) -> String {
    let (modifiers, key) = split(keys);
    let system = if mac { "cmd" } else { "ctrl" };
    let mut all: Vec<&str> = modifiers
        .into_iter()
        .map(|part| if part == "mod" { system } else { part })
        .collect();
    all.dedup();
    all.push(key);
    all.join("-")
}

/// Linux names the sign that Shift makes of a key, and not Shift itself: `ctrl-~` for
/// `ctrl-shift-``. This is what a keyboard with American letters makes of it.
pub fn with_shifted_sign(keys: &str) -> Option<String> {
    let (modifiers, key) = split(keys);
    const PAIRS: &str = "`~-_=+[{]}\\|;:'\",<.>/?1!2@3#4$5%6^7&8*9(0)";
    let at = PAIRS.find(key).filter(|at| key.len() == 1 && at % 2 == 0)?;
    if !modifiers.contains(&"shift") {
        return None;
    }
    let mut all: Vec<&str> = modifiers;
    all.retain(|part| *part != "shift");
    all.push(&PAIRS[at + 1..at + 2]);
    Some(all.join("-"))
}

/// As people read them, such as "Ctrl Shift F" or "⇧⌘F".
pub fn display(keys: &str, mac: bool) -> String {
    let (modifiers, key) = split(keys);
    let mut key = match key {
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        key => key.to_owned(),
    };
    if let Some(first) = key.get(..1) {
        key.replace_range(..1, &first.to_uppercase());
    }
    if mac {
        let has = |names: [&str; 2]| modifiers.iter().any(|part| names.contains(part));
        let signs = [
            (has(["ctrl", ""]), "⌃"),
            (has(["alt", ""]), "⌥"),
            (has(["shift", ""]), "⇧"),
            (has(["mod", "cmd"]), "⌘"),
        ];
        return signs
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, sign)| *sign)
            .collect::<String>()
            + &key;
    }
    let name = |part: &str| match part {
        "mod" | "ctrl" => "Ctrl ",
        "alt" => "Alt ",
        "shift" => "Shift ",
        _ => "Win ",
    };
    modifiers.into_iter().map(name).collect::<String>() + &key
}

impl Shortcuts {
    pub fn keys(&self, command: Command) -> Vec<String> {
        match self.custom.get(command.id()) {
            Some(keys) => keys.iter().filter(|keys| is_valid(keys)).cloned().collect(),
            None => command.keys()[self.set as usize]
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        }
    }

    /// Commands that share keys, which the settings window points out.
    pub fn conflicts(&self) -> Vec<(String, Vec<Command>)> {
        let mut by_keys: HashMap<String, Vec<Command>> = HashMap::new();
        for &command in Command::ALL {
            for keys in self.keys(command) {
                by_keys
                    .entry(for_system(&keys, false))
                    .or_default()
                    .push(command);
            }
        }
        let mut found: Vec<_> = by_keys
            .into_iter()
            .filter(|(_, commands)| commands.len() > 1)
            .collect();
        found.sort();
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn linux_knows_signs_with_shift() {
        let sign = |keys| with_shifted_sign(keys);
        assert_eq!(sign("ctrl-shift-`").as_deref(), Some("ctrl-~"));
        assert_eq!(sign("ctrl-shift--").as_deref(), Some("ctrl-_"));
        assert_eq!(sign("ctrl-shift-\\").as_deref(), Some("ctrl-|"));
        assert_eq!(sign("ctrl-`"), None);
        assert_eq!(sign("ctrl-shift-a"), None);
        assert_eq!(sign("shift-f3"), None);
    }

    #[test]
    fn every_set_is_valid_and_has_no_conflicts() {
        for set in ShortcutSet::ALL {
            let shortcuts = Shortcuts {
                set,
                custom: BTreeMap::new(),
            };
            for &command in Command::ALL {
                for keys in shortcuts.keys(command) {
                    assert!(is_valid(&keys), "{set:?} {command:?} {keys}");
                }
            }
            assert_eq!(shortcuts.conflicts(), [], "{set:?}");
        }
    }

    #[test]
    fn leaves_the_keys_of_macos_alone() {
        // Reading the screen aloud, changing window, hiding, Spotlight, changing app.
        let taken = [
            "cmd-f5",
            "cmd-`",
            "cmd-shift-`",
            "cmd-h",
            "cmd-m",
            "cmd-space",
            "cmd-tab",
        ];
        for set in ShortcutSet::ALL {
            let shortcuts = Shortcuts {
                set,
                custom: BTreeMap::new(),
            };
            for &command in Command::ALL {
                for keys in shortcuts.keys(command) {
                    let keys = for_system(&keys, true);
                    assert!(
                        !taken.contains(&keys.as_str()),
                        "{set:?} {command:?} {keys}"
                    );
                }
            }
        }
    }

    #[test]
    fn commands_have_their_own_ids() {
        for &command in Command::ALL {
            assert_eq!(Command::find(command.id()), Some(command));
        }
    }

    #[test]
    fn people_can_change_keys() {
        let mut shortcuts = Shortcuts::default();
        shortcuts
            .custom
            .insert("build.run".into(), vec!["alt-f1".into(), "x".into()]);
        shortcuts
            .custom
            .insert("edit.find".into(), vec!["alt-f1".into()]);
        assert_eq!(shortcuts.keys(Command::Run), ["alt-f1"]);
        let conflicts = shortcuts.conflicts();
        assert_eq!(
            conflicts,
            [("alt-f1".to_owned(), vec![Command::Find, Command::Run])]
        );
    }

    #[test]
    fn writes_keys_for_each_system() {
        assert_eq!(for_system("mod-shift-f", true), "cmd-shift-f");
        assert_eq!(for_system("mod--", false), "ctrl--");
        assert_eq!(display("mod-shift-f", false), "Ctrl Shift F");
        assert_eq!(display("mod-shift-f", true), "⇧⌘F");
        assert_eq!(display("mod--", false), "Ctrl -");
        assert_eq!(display("alt-left", false), "Alt ←");
        assert_eq!(display("f5", false), "F5");
        for wrong in ["", "x", "shift-x", "hyper-x", "f99"] {
            assert!(!is_valid(wrong), "{wrong}");
        }
    }
}
