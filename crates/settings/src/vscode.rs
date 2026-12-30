//! Takes the colors of themes that were made for VS Code. Such a theme names hundreds of
//! colors; the ones that people can choose here are enough to look like it, and they can
//! still be changed one by one afterwards.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use clover_words::t;
use clover_workspace::{json, zip};
use serde::Deserialize;
use serde_json::Value;

use crate::themes::Color;

/// A theme and its colors, by their keys in the settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub colors: BTreeMap<String, String>,
}

/// Where VS Code and editors made from it keep what people installed.
const EDITORS: [&str; 5] = [
    ".vscode",
    ".vscode-insiders",
    ".vscode-oss",
    ".cursor",
    ".windsurf",
];

/// A theme that includes itself would never end.
const MOST_INCLUDES: usize = 8;

/// Larger than every theme, so nothing else gets read into memory by mistake.
const MOST_BYTES: u64 = 4 * 1024 * 1024;
const MOST_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

/// The scopes of the grammar for C that show best what a color is for. The first one
/// that the theme colors counts.
const SCOPES: [(&str, &[&str]); 8] = [
    (
        "keyword",
        &["keyword.control.return.c", "storage.modifier.c"],
    ),
    (
        "type",
        &[
            "entity.name.type.c",
            "support.type.stdint.c",
            "storage.type.built-in.primitive.c",
        ],
    ),
    ("fn", &["entity.name.function.c", "support.function.C99.c"]),
    ("string", &["string.quoted.double.c"]),
    ("number", &["constant.numeric.decimal.c"]),
    (
        "meta",
        &[
            "keyword.control.directive.include.c",
            "meta.preprocessor.include.c",
        ],
    ),
    ("comment", &["comment.line.double-slash.c"]),
    ("doc-comment", &["comment.block.documentation.c"]),
];

/// The most typical color of the window, from the best place for it to the worst.
const ACCENTS: [&str; 6] = [
    "button.background",
    "activityBarBadge.background",
    "focusBorder",
    "progressBar.background",
    "textLink.foreground",
    "editorCursor.foreground",
];

#[derive(Default, Deserialize)]
#[serde(default)]
struct Extension {
    contributes: Contributes,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Contributes {
    themes: Vec<Listed>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Listed {
    label: String,
    path: String,
    ui_theme: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct File {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    include: Option<String>,
    colors: BTreeMap<String, Value>,
    /// A list of rules, or the name of a file in an older format.
    token_colors: Value,
}

struct Rule {
    selector: String,
    color: Color,
}

/// A theme with everything that it includes, the outermost first.
#[derive(Default)]
struct Theme {
    name: String,
    kind: String,
    colors: BTreeMap<String, Color>,
    rules: Vec<Rule>,
}

/// Reads a file of an extension, by its path in it.
type Read<'a> = &'a dyn Fn(&Path) -> Result<String, String>;

/// All themes that the person installed in VS Code, by name.
pub fn installed(home: &Path) -> Vec<Found> {
    let folders = EDITORS.iter().filter_map(|editor| {
        let extensions = home.join(editor).join("extensions");
        fs::read_dir(extensions).ok()
    });
    let mut found: Vec<Found> = folders
        .flatten()
        .flatten()
        .filter_map(|folder| of_extension(&|name| read(&folder.path().join(name))).ok())
        .flatten()
        .collect();
    found.sort_by_key(|theme| theme.name.to_lowercase());
    // Two versions of an extension, or two editors with the same one.
    found.dedup_by(|a, b| a.name == b.name);
    found
}

/// The themes in a file that the person chose: a theme, or an extension as the
/// marketplace gives it (`.vsix`).
pub fn of_file(path: &Path) -> Result<Vec<Found>, String> {
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    if ending == "vsix" || ending == "zip" {
        let archive = bytes(path, MOST_ARCHIVE_BYTES)?;
        let entries = zip::entries(&archive).map_err(|error| error.to_string())?;
        let found = of_extension(&|name| {
            let name = format!("extension/{}", with_slashes(name));
            let entry = entries.iter().find(|entry| entry.name == name);
            let entry = entry.ok_or_else(|| t!("There is no {name} in it.", name))?;
            let bytes = zip::contents(&archive, entry).map_err(|error| error.to_string())?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        })?;
        return match found.is_empty() {
            true => Err(t("There is no color theme in this extension.").into()),
            false => Ok(found),
        };
    }
    let folder = path.parent().unwrap_or(Path::new(""));
    let file = Path::new(path.file_name().unwrap_or_default());
    let mut theme = Theme::default();
    gather(file, &|name| read(&folder.join(name)), 0, &mut theme)?;
    if theme.colors.is_empty() && theme.rules.is_empty() {
        return Err(t("This isn't a color theme of VS Code.").into());
    }
    theme.name_after(file);
    Ok(vec![theme.found()])
}

fn of_extension(read: Read) -> Result<Vec<Found>, String> {
    let extension: Extension = parse(&read(Path::new("package.json"))?)?;
    let themes = extension
        .contributes
        .themes
        .into_iter()
        .filter_map(|listed| {
            let mut theme = Theme::default();
            let path = joined(Path::new(""), &listed.path);
            gather(&path, read, 0, &mut theme).ok()?;
            // `%name%` stands in another file, by language. The name in the theme will do.
            if !listed.label.is_empty() && !listed.label.starts_with('%') {
                theme.name = listed.label;
            }
            if theme.kind.is_empty() {
                let is_light = matches!(&*listed.ui_theme, "vs" | "hc-light");
                theme.kind = if is_light { "light" } else { "dark" }.into();
            }
            theme.name_after(&path);
            Some(theme.found())
        });
    Ok(themes.collect())
}

fn bytes(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
    if size > most {
        return Err(t("This file is too large.").into());
    }
    fs::read(path).map_err(|error| error.to_string())
}

fn read(path: &Path) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&bytes(path, MOST_BYTES)?).into_owned())
}

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(&json::plain(text))
        .map_err(|error| t!("It can't be read: {error}.", error))
}

/// The path of a file that another one names, without `.` and `..`.
fn joined(folder: &Path, name: &str) -> PathBuf {
    let mut path = folder.to_owned();
    for part in Path::new(name).components() {
        match part {
            Component::Normal(part) => path.push(part),
            Component::ParentDir => {
                path.pop();
            }
            _ => {}
        }
    }
    path
}

fn with_slashes(path: &Path) -> String {
    let parts = path.iter().map(|part| part.to_string_lossy());
    parts.collect::<Vec<_>>().join("/")
}

/// Adds a theme after those that it includes, so that its own colors win.
fn gather(path: &Path, read: Read, depth: usize, theme: &mut Theme) -> Result<(), String> {
    let file: File = parse(&read(path)?)?;
    let folder = path.parent().unwrap_or(Path::new(""));
    if let Some(name) = &file.include
        && depth < MOST_INCLUDES
    {
        gather(&joined(folder, name), read, depth + 1, theme)?;
    }
    for (key, value) in file.colors {
        // `null` takes back the color of an included theme.
        match value.as_str().and_then(Color::parse) {
            Some(color) => theme.colors.insert(key, color),
            None => theme.colors.remove(&key),
        };
    }
    for rule in file.token_colors.as_array().into_iter().flatten() {
        let color = rule["settings"]["foreground"].as_str();
        let Some(color) = color.and_then(Color::parse) else {
            continue;
        };
        let selectors: Vec<&str> = match &rule["scope"] {
            Value::String(scope) => scope.split(',').collect(),
            Value::Array(scopes) => {
                let scopes = scopes.iter().filter_map(Value::as_str);
                scopes.flat_map(|scope| scope.split(',')).collect()
            }
            // For all text that no other rule colors.
            _ => vec![""],
        };
        theme
            .rules
            .extend(selectors.into_iter().map(|selector| Rule {
                selector: selector.trim().to_owned(),
                color,
            }));
    }
    if !file.name.is_empty() {
        theme.name = file.name;
    }
    if !file.kind.is_empty() {
        theme.kind = file.kind;
    }
    Ok(())
}

/// How exactly a selector such as `source.c keyword.control` names a scope, or `None`
/// if it means something else.
fn fit(selector: &str, scope: &str) -> Option<usize> {
    let is_part = |whole: &str, start: &str| {
        whole
            .strip_prefix(start)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let mut parts = selector.split_whitespace().rev();
    let own = parts.next()?;
    let around: Vec<_> = parts.collect();
    let is_in_c = around.iter().all(|part| is_part("source.c", part));
    (is_in_c && is_part(scope, own)).then(|| own.split('.').count() * 2 + around.len().min(1))
}

impl Theme {
    /// A theme that doesn't say its name gets the one of its file.
    fn name_after(&mut self, file: &Path) {
        if self.name.is_empty() {
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            self.name = name.trim_end_matches("-color-theme").to_owned();
        }
    }

    fn is_light(&self) -> bool {
        if self.kind.is_empty() {
            // The file alone doesn't say it, but its colors only show on one of both.
            let on_white = |rule: &&Rule| {
                let color = rule.color;
                color.contrast(Color(0xffff_ffff)) > color.contrast(Color(0x1e1e_1eff))
            };
            return self.rules.iter().filter(on_white).count() * 2 > self.rules.len();
        }
        self.kind == "light" || self.kind == "hcLight"
    }

    fn of_scope(&self, scope: &str) -> Option<Color> {
        let fitting = self.rules.iter().filter_map(|rule| {
            let fit = fit(&rule.selector, scope)?;
            Some((fit, rule.color))
        });
        // The last one of those that are equally exact.
        fitting.max_by_key(|(fit, _)| *fit).map(|(_, color)| color)
    }

    fn found(self) -> Found {
        // What VS Code takes when a theme says nothing.
        let (paper, ink) = match self.is_light() {
            true => (Color(0xffff_ffff), Color(0x3333_33ff)),
            false => (Color(0x1e1e_1eff), Color(0xbbbb_bbff)),
        };
        let named = |key: &str| self.colors.get(key).copied();
        let bg = named("editor.background").unwrap_or(paper).over(paper);
        let general = self
            .rules
            .iter()
            .rev()
            .find(|rule| rule.selector.is_empty());
        let fg = named("editor.foreground")
            .or(general.map(|rule| rule.color))
            .or(named("foreground"))
            .unwrap_or(ink);
        let mut colors = BTreeMap::new();
        let mut add = |key: &str, color: Color| {
            colors.insert(key.to_owned(), color.over(bg).text());
        };
        add("bg", bg);
        add("fg", fg);
        // Some themes make their buttons gray, or as dark as everything around them.
        let is_seen = |color: &Color| {
            let color = color.over(bg);
            color.contrast(bg) >= 2. && color.is_colorful()
        };
        let accents = ACCENTS.iter().filter_map(|key| named(key));
        let functions = self.of_scope("entity.name.function.c");
        if let Some(accent) = accents.chain(functions).find(is_seen) {
            add("accent", accent);
        }
        for (key, scopes) in SCOPES {
            let color = scopes.iter().find_map(|scope| self.of_scope(scope));
            add(key, color.unwrap_or(fg));
        }
        Found {
            name: self.name,
            colors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = r##"{
        // As VS Code writes it.
        "name": "Base",
        "colors": { "editor.background": "#101020", "editor.foreground": "#eeeeee",
                    "button.background": "#111122", "focusBorder": "#ff8800" },
        "tokenColors": [
            { "settings": { "foreground": "#dddddd" } },
            { "scope": "comment, string.quoted", "settings": { "foreground": "#888888" } },
            { "scope": ["keyword", "storage"], "settings": { "foreground": "#ff00ff80" } },
            { "scope": "source.python keyword.control", "settings": { "foreground": "#000001" } },
            { "scope": "keyword.control", "settings": { "fontStyle": "bold" } },
            { "scope": "keyword.controlled", "settings": { "foreground": "#000002" } },
        ],
    }"##;

    const CHILD: &str = r##"{
        "name": "Child", "include": "./base.json",
        "colors": { "editor.foreground": "#ffffff" },
        "tokenColors": [
            { "scope": "source.c comment.block.documentation", "settings": { "foreground": "#00ff00" } },
            { "scope": "string", "settings": { "foreground": "#000003" } }
        ]
    }"##;

    #[test]
    fn takes_the_colors_of_a_theme_and_those_it_includes() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("base.json"), BASE).unwrap();
        fs::write(folder.path().join("child.json"), CHILD).unwrap();
        let found = of_file(&folder.path().join("child.json")).unwrap();
        let [child] = &found[..] else {
            panic!("{found:?}");
        };
        assert_eq!(child.name, "Child");
        let color = |key: &str| child.colors[key].as_str();
        assert_eq!(color("bg"), "#101020");
        assert_eq!(color("fg"), "#ffffff");
        // The button would hide in the background.
        assert_eq!(color("accent"), "#ff8800");
        // Half of it on the background.
        assert_eq!(color("keyword"), "#880890");
        // The longer name of the included theme is more exact.
        assert_eq!(color("string"), "#888888");
        assert_eq!(color("comment"), "#888888");
        assert_eq!(color("doc-comment"), "#00ff00");
        // Nothing colors it, so it looks like text.
        assert_eq!(color("number"), "#ffffff");
    }

    #[test]
    fn finds_what_is_installed_and_what_an_extension_brings() {
        let home = tempfile::tempdir().unwrap();
        let package = r#"{ "contributes": { "themes": [
            { "label": "Night", "uiTheme": "vs-dark", "path": "./themes/child.json" },
            { "label": "Day", "uiTheme": "vs", "path": "./themes/day.json" },
            { "label": "%plain%", "path": "./themes/plain-color-theme.json" },
            { "label": "Lost", "path": "./themes/lost.json" }
        ] } }"#;
        let files = [
            ("extension/package.json", package),
            ("extension/themes/base.json", BASE),
            ("extension/themes/child.json", CHILD),
            ("extension/themes/day.json", "{}"),
            ("extension/themes/plain-color-theme.json", "{}"),
        ];
        for (name, text) in files {
            let extensions = home.path().join(".vscode/extensions/someone.night-1.0");
            let path = extensions.join(name.strip_prefix("extension/").unwrap());
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let found = installed(home.path());
        let names: Vec<_> = found.iter().map(|theme| &*theme.name).collect();
        assert_eq!(names, ["Day", "Night", "plain"]);
        assert_eq!(found[0].colors["bg"], "#ffffff");

        let archive = home.path().join("night.vsix");
        fs::write(&archive, zip::zip(&files)).unwrap();
        let mut packed = of_file(&archive).unwrap();
        packed.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(packed, found);
    }

    #[test]
    fn says_what_is_no_theme() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("other.json");
        for text in [r#"{ "name": "x" }"#, "no", "[1]"] {
            fs::write(&path, text).unwrap();
            assert!(of_file(&path).is_err(), "{text}");
        }
        // One that includes itself ends all the same.
        fs::write(
            &path,
            r##"{ "include": "other.json", "colors": { "focusBorder": "#fff" } }"##,
        )
        .unwrap();
        assert_eq!(of_file(&path).unwrap()[0].name, "other");
    }
}
