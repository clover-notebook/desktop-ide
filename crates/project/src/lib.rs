//! What a project says about itself in `clover-project.json`. The web IDE reads
//! and writes the same file, described in its docs/project.md.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clover_toolchain::options::Options;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

mod arguments;
pub use arguments::split as split_arguments;

pub const FILE_NAME: &str = "clover-project.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Project {
    /// Where `#include` looks, from the folder of this file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include: Option<Vec<String>>,
    /// A number, a text, or `true` for a macro without a value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defines: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub programs: Option<Vec<Program>>,
    /// Fields of a newer version stay in the file.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub name: String,
    /// The file with `main`, from the folder of the project file.
    pub main: String,
    /// As people type them in a terminal.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arguments: String,
    /// Where it runs, from the folder of the project file. Only the desktop app
    /// knows this field and the next one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub environment: BTreeMap<String, String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// A missing file is an empty project. A damaged one is an error, so that nobody
/// overwrites it by accident.
pub fn load(folder: &Path) -> Result<Project, String> {
    match fs::read_to_string(folder.join(FILE_NAME)) {
        Ok(text) => serde_json::from_str(&text).map_err(|error| format!("{FILE_NAME}: {error}")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Project::default()),
        Err(error) => Err(format!("{FILE_NAME}: {error}")),
    }
}

pub fn save(folder: &Path, project: &Project) -> io::Result<()> {
    let text = serde_json::to_string_pretty(project)? + "\n";
    clover_workspace::save::write(&folder.join(FILE_NAME), text.as_bytes()).map(drop)
}

impl Project {
    /// The options of the user with those of the project.
    pub fn options(&self, folder: &Path, user: &Options) -> Options {
        let mut options = user.clone();
        let inside = |path: &str| folder.join(path).to_string_lossy().into_owned();
        match &self.include {
            Some(folders) => options
                .include_folders
                .extend(folders.iter().map(|path| inside(path))),
            // Most projects that have this folder mean it.
            None if folder.join("include").is_dir() => {
                options.include_folders.push(inside("include"))
            }
            None => {}
        }
        options
            .include_folders
            .push(folder.to_string_lossy().into_owned());
        for (name, value) in self.defines.iter().flatten() {
            options.defines.push(match value {
                Value::Bool(true) => name.clone(),
                Value::String(text) => format!("{name}={text}"),
                Value::Bool(false) | Value::Null => continue,
                other => format!("{name}={other}"),
            });
        }
        options
    }

    pub fn program_of(&self, folder: &Path, main: &Path) -> Option<&Program> {
        let programs = self.programs.iter().flatten();
        programs
            .into_iter()
            .find(|program| folder.join(&program.main) == main)
    }
}

/// What to start, with everything it needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub main: PathBuf,
    pub arguments: Vec<String>,
    pub folder: PathBuf,
    pub environment: BTreeMap<String, String>,
}

impl Program {
    pub fn launch(&self, folder: &Path) -> Result<Launch, String> {
        Ok(Launch {
            main: folder.join(&self.main),
            arguments: split_arguments(&self.arguments)?,
            folder: if self.folder.is_empty() {
                folder.to_owned()
            } else {
                folder.join(&self.folder)
            },
            environment: self.environment.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_example_of_the_web_ide() {
        let folder = tempfile::tempdir().unwrap();
        let text = r#"{
            "include": ["include", "lib/list/inc"],
            "defines": { "VERSION": "\"1.2\"", "MAX_ITEMS": 64, "NO_COLOR": true, "OFF": false },
            "programs": [
                { "name": "app", "main": "src/main.c", "arguments": "--size 20 'a b'", "input": "data/numbers.txt" },
                { "name": "tests", "main": "tests/run.c" }
            ],
            "later": [1]
        }"#;
        fs::write(folder.path().join(FILE_NAME), text).unwrap();
        let project = load(folder.path()).unwrap();
        let options = project.options(folder.path(), &Options::default());
        assert_eq!(
            options.defines,
            ["VERSION=\"1.2\"", "MAX_ITEMS=64", "NO_COLOR"]
        );
        assert_eq!(options.include_folders.len(), 3);
        let app = project
            .program_of(folder.path(), &folder.path().join("src/main.c"))
            .unwrap();
        assert_eq!(
            app.launch(folder.path()).unwrap().arguments,
            ["--size", "20", "a b"]
        );

        save(folder.path(), &project).unwrap();
        assert_eq!(load(folder.path()).unwrap(), project);
        let saved = fs::read_to_string(folder.path().join(FILE_NAME)).unwrap();
        assert!(saved.contains("\"later\"") && saved.contains("data/numbers.txt"));
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(load(folder.path()), Ok(Project::default()));
        fs::write(folder.path().join(FILE_NAME), "{").unwrap();
        assert!(load(folder.path()).unwrap_err().starts_with(FILE_NAME));
    }
}
