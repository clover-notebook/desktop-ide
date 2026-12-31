//! The settings while the app runs: changing them shows at once and saves them.

use std::path::PathBuf;
use std::sync::LazyLock;

use clover_settings::commands::{Command, Group};
use clover_settings::shortcuts::{display, for_system, with_shifted_sign};
use clover_settings::themes::Theme;
use clover_settings::{Settings, store};
use clover_words::{Language, set_language};
use gpui_kit::base::LayoutDirection;
use gpui_kit::component::input;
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
    let mut toolkit: Vec<_> = cx.key_bindings().borrow().bindings().cloned().collect();
    // Menus show the last shortcut of an action, which would be Shift Insert.
    if !cfg!(target_os = "macos") {
        toolkit.push(KeyBinding::new("ctrl-v", input::Paste, Some("Input")));
        // Many people know Redo by this one. First, so that menus show the other.
        toolkit.insert(
            0,
            KeyBinding::new("ctrl-shift-z", input::Redo, Some("Input")),
        );
    }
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

/// Also for what the app has to say before it knows the settings.
pub fn language_of_system() -> Language {
    static OF_SYSTEM: LazyLock<Language> = LazyLock::new(|| {
        let name = sys_locale::get_locale();
        let known = name.and_then(|name| Language::of_system(&name));
        known.unwrap_or(Language::English)
    });
    *OF_SYSTEM
}

/// The language that someone chose, or the one of the system.
fn use_language(id: &str, cx: &mut App) {
    let language = Language::of_id(id).unwrap_or_else(language_of_system);
    set_language(language);
    // The toolkit has a few texts of its own, such as those of a color picker.
    gpui_kit::component::set_locale(match language {
        Language::Chinese => "zh-CN",
        Language::Portuguese => "pt-BR",
        other => other.id(),
    });
    let direction = match language.is_right_to_left() {
        true => LayoutDirection::Rtl,
        false => LayoutDirection::Ltr,
    };
    direction.set_global(cx);
    // A Mac shows these beside the clock, outside of the window.
    crate::workbench::show_system_menus(cx);
}

pub fn apply(cx: &mut App) {
    let settings = settings(cx).clone();
    use_language(&settings.appearance.language, cx);
    look::apply(&settings, cx);
    let toolkit = cx.global::<Preferences>().toolkit.clone();
    cx.clear_key_bindings();
    cx.bind_keys(toolkit);
    let mac = cfg!(target_os = "macos");
    for &command in Command::ALL {
        let keys = settings.shortcuts.keys(command);
        let keys = keys.iter().map(|keys| for_system(keys, mac));
        let keys = keys.flat_map(|keys| {
            let other = cfg!(target_os = "linux").then(|| with_shifted_sign(&keys));
            [Some(keys), other.flatten()].into_iter().flatten()
        });
        for keys in keys {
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

    /// Without a translation, the toolkit shows its own texts in English.
    #[test]
    fn the_toolkit_speaks_every_language() {
        let texts = include_str!("../../../vendor/gpui-component/locales/ui.yml");
        let shown = ["Copy", "Dialog", "Input", "List", "Select", "Settings"];
        let mut part = "";
        let mut lines = texts.lines().peekable();
        while let Some(line) = lines.next() {
            if !line.starts_with([' ', '#', '_']) {
                part = line.trim_end_matches(':');
            }
            let Some((space, english)) = line.split_once("en: ") else {
                continue;
            };
            if !shown.contains(&part) {
                continue;
            }
            let mut found = Vec::new();
            while let Some(other) = lines.next_if(|other| {
                let is_beside = other.strip_prefix(space);
                is_beside.is_some_and(|text| !text.starts_with(' '))
            }) {
                found.extend(other.trim().split_once(':').map(|(id, _)| id));
            }
            for id in [
                "ar", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "ru", "zh-CN",
            ] {
                assert!(found.contains(&id), "{english} is missing in {id}");
            }
        }
    }
}
