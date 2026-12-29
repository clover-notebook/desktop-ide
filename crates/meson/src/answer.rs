//! What a project builds, from the files that Meson leaves in the build folder.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_cmake::model::{Configuration, Kind, Model, Target};
use clover_toolchain::paths::joined;
use clover_words::t;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::listed;

const TARGETS: &str = "meson-info/intro-targets.json";
const FILES: &str = "meson-info/intro-buildsystem_files.json";
/// Ninja reads this one. Meson writes it after a project without mistakes.
const RULES: &str = "build.ninja";

pub fn is_there(place: &Path) -> bool {
    place.join(TARGETS).is_file() && place.join(RULES).is_file()
}

/// `kind` is the name for the way it is built.
pub fn read(place: &Path, kind: &str) -> io::Result<Model> {
    let targets: Vec<Found> = load(&place.join(TARGETS))?;
    let files: Vec<String> = load(&place.join(FILES))?;
    let mut commands: Vec<Value> = load(&place.join("compile_commands.json")).unwrap_or_default();
    for command in &mut commands {
        // They are written from the build folder, and everyone else asks with whole paths.
        if let Some(file) = command["file"].as_str() {
            command["file"] = joined(place, file).to_string_lossy().into();
        }
    }
    let targets = targets.into_iter().map(|target| target.describe(place));
    let files: Vec<PathBuf> = files.iter().map(|file| joined(place, file)).collect();
    // Without them, everything else is still right.
    let tests = load(&place.join(listed::TESTS)).unwrap_or_default();
    Ok(Model {
        configurations: vec![Configuration {
            name: kind.to_owned(),
            targets: targets.collect(),
            tests: listed::describe(tests, place, &files),
        }],
        files,
        commands: Arc::new(commands),
    })
}

fn load<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let text = fs::read(path)
        .map_err(|_| io::Error::other(t("Meson didn't say what the project builds")))?;
    Ok(serde_json::from_slice(&text)?)
}

#[derive(Deserialize)]
struct Found {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    filename: Vec<String>,
    #[serde(default)]
    target_sources: Vec<Sources>,
    /// The project that this one brings along and that it belongs to.
    subproject: Option<String>,
}

#[derive(Deserialize)]
struct Sources {
    #[serde(default)]
    sources: Vec<String>,
}

impl Found {
    fn describe(self, place: &Path) -> Target {
        let kind = match self.kind.as_str() {
            "executable" => Kind::Program,
            "static library" | "shared library" | "shared module" => Kind::Library,
            _ => Kind::Other,
        };
        let file = self.filename.first().map(|file| joined(place, file));
        // Ninja knows files by their way from the build folder, and always with `/`.
        let from_place = file
            .as_deref()
            .and_then(|file| file.strip_prefix(place).ok());
        let goal = from_place.map(|file| file.to_string_lossy().replace('\\', "/"));
        let sources = self.target_sources.iter().flat_map(|it| &it.sources);
        Target {
            kind,
            is_shared: self.kind.starts_with("shared"),
            sources: sources.map(|file| joined(place, file)).collect(),
            is_own: self.subproject.is_none(),
            // Steps like making documentation have only their name.
            goal: goal.unwrap_or_else(|| self.name.clone()),
            links: Vec::new(),
            name: self.name,
            file,
        }
    }
}
