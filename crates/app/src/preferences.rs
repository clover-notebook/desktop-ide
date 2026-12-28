//! The settings while the app runs: changing them shows at once and saves them.

use std::path::PathBuf;

use clover_settings::commands::{Command, Group};
use clover_settings::shortcuts::{display, for_system};
use clover_settings::themes::Theme;
use clover_settings::{Settings, store};
use gpui_kit::*;

use crate::{look, places};

/// Runs a command of the app. Menus, shortcuts and the search all send this.
#[derive(Clone, Copy, PartialEq, Debug, Action)]
#[action(namespace = clover, no_json, no_register)]
pub struct Do(pub Command);

pub struct Preferences {
    pub settings: Settings,
    path: PathBuf,
    /// The shortcuts of the toolkit, which ours come on top of.
    toolkit: Vec<KeyBinding>,
    /// Why the last change is not in the file, until the window has told it.
    pub unsaved: Option<String>,
}

impl Global for Preferences {}

pub fn path() -> PathBuf {
    places::data().join("settings.json")
}

/// Loads the settings. Returns what was wrong with the file.
pub fn start(cx: &mut App) -> Vec<String> {
    let loaded = store::load(&path());
    places::set_downloads(&loaded.settings.build.downloads);
    let toolkit = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(Preferences {
        settings: loaded.settings,
        path: path(),
        toolkit,
        unsaved: None,
    });
    apply(cx);
    loaded.problems
}

pub fn settings(cx: &App) -> &Settings {
    &cx.global::<Preferences>().settings
}

pub fn change(cx: &mut App, edit: impl FnOnce(&mut Settings)) {
    let preferences = cx.global_mut::<Preferences>();
    let before = preferences.settings.clone();
    edit(&mut preferences.settings);
    if preferences.settings == before {
        return;
    }
    if let Err(error) = store::write(&preferences.path, &preferences.settings) {
        preferences.unsaved = Some(error.to_string());
    }
    apply(cx);
}

/// Uses a theme from now on. If the app follows the system, only the theme for
/// this time of day changes.
pub fn choose_theme(theme: &Theme, cx: &mut App) {
    let system_is_dark = look::system_is_dark(cx);
    change(cx, |settings| {
        let look = &mut settings.appearance;
        if look.follow_system && theme.dark == system_is_dark {
            if theme.dark {
                look.dark_theme = theme.id.to_string();
            } else {
                look.light_theme = theme.id.to_string();
            }
        } else {
            look.follow_system = false;
            look.theme = theme.id.to_string();
        }
    });
}

/// The user edited the file itself.
pub fn reload(cx: &mut App) -> Vec<String> {
    let loaded = store::load(&path());
    if loaded.problems.is_empty() && loaded.settings != *settings(cx) {
        cx.global_mut::<Preferences>().settings = loaded.settings;
        apply(cx);
    }
    loaded.problems
}

pub fn apply(cx: &mut App) {
    let settings = settings(cx).clone();
    look::apply(&settings, cx);
    let toolkit = cx.global::<Preferences>().toolkit.clone();
    cx.clear_key_bindings();
    cx.bind_keys(toolkit);
    let mac = cfg!(target_os = "macos");
    for &command in Command::ALL {
        for keys in settings.shortcuts.keys(command) {
            let keys = for_system(&keys, mac);
            // Each again for text fields, whose own shortcuts would win otherwise.
            let places = if command.group() == Group::Notebook {
                // Elsewhere, Shift Enter and the like belong to others.
                [Some("Notebook"), Some("Notebook > Input")]
            } else {
                let place = belongs_to_shell(&keys).then_some("!Terminal");
                [place, Some("Input")]
            };
            for place in places {
                let place = place.and_then(|place| KeyBindingContextPredicate::parse(place).ok());
                let action = Box::new(Do(command));
                // Wrong keys in the user's file only cost that one shortcut.
                if let Ok(binding) =
                    KeyBinding::load(&keys, action, place.map(Into::into), false, None, cx)
                {
                    cx.bind_keys([binding]);
                }
            }
        }
    }
    cx.refresh_windows();
}

/// Keys such as Ctrl C, Ctrl W and Alt F mean something in every shell, so the
/// app doesn't take them while a terminal has the focus.
fn belongs_to_shell(keys: &str) -> bool {
    let Some((modifier, key)) = keys.split_once('-') else {
        return false;
    };
    matches!(modifier, "ctrl" | "alt")
        && (matches!(key, "left" | "right" | "up" | "down")
            || key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic())
}

/// The first shortcut of a command, as people read it.
pub fn shortcut(command: Command, cx: &App) -> Option<String> {
    let keys = settings(cx).shortcuts.keys(command);
    Some(display(keys.first()?, cfg!(target_os = "macos")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn leaves_the_keys_of_the_shell_alone() {
        for keys in ["ctrl-c", "ctrl-w", "ctrl-d", "alt-f", "alt-left"] {
            assert!(belongs_to_shell(keys), "{keys}");
        }
        for keys in [
            "ctrl-`",
            "ctrl-shift-w",
            "f8",
            "ctrl-f5",
            "cmd-c",
            "ctrl--",
            "ctrl-tab",
        ] {
            assert!(!belongs_to_shell(keys), "{keys}");
        }
    }
}
