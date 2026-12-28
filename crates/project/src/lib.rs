//! What a project says about itself in `clover-project.json`. The web IDE reads
//! and writes the same file, described in its docs/project.md.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clover_toolchain::options::Options;
use clover_workspace::files::new_path;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

mod arguments;
pub mod builds;
pub mod includes;
pub use arguments::{join as join_arguments, split as split_arguments};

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
    /// Libraries of the catalog in `crates/libraries` by their id, with the version
    /// that the project was made with. Only the desktop app knows this field.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub libraries: BTreeMap<String, String>,
    /// Fields of a newer version stay in the file.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub name: String,
    /// The file with `main`, from the folder of the project file.
    pub main: String,
    /// What CMake calls it, if CMake builds it. `main` is then only for the web IDE.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    /// As people type them in a terminal.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arguments: String,
    /// The file it reads in place of the keyboard, from the folder of the project
    /// file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub input: String,
    /// Where it runs, from the folder of the project file. Only the desktop app
    /// knows this field, the next one and `target`.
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
            .find(|program| inside(folder, &program.main) == main)
    }

    pub fn program(&self, name: &str) -> Option<&Program> {
        let programs = self.programs.iter().flatten();
        programs.into_iter().find(|program| program.name == name)
    }

    /// Puts a program in the place of the one that was called `before`, or adds it.
    pub fn put(&mut self, before: Option<&str>, program: Program) {
        let programs = self.programs.get_or_insert_default();
        let old = before.and_then(|name| programs.iter().position(|old| old.name == name));
        match old {
            Some(index) => programs[index] = program,
            None => programs.push(program),
        }
    }

    pub fn remove(&mut self, name: &str) {
        if let Some(programs) = &mut self.programs {
            programs.retain(|program| program.name != name);
        }
    }

    /// Follows a file or folder of the project that has another place now. Tells
    /// whether anything changed.
    pub fn moved(&mut self, folder: &Path, from: &Path, to: &Path) -> bool {
        let mut changed = false;
        let mut follow = |path: &mut String| {
            if path.is_empty() {
                return;
            }
            let new = new_path(&inside(folder, path), from, to);
            if let Some(new) = new.and_then(|new| within(folder, &new)) {
                *path = new;
                changed = true;
            }
        };
        for program in self.programs.iter_mut().flatten() {
            follow(&mut program.main);
            follow(&mut program.input);
            follow(&mut program.folder);
        }
        self.include.iter_mut().flatten().for_each(follow);
        changed
    }
}

/// Where a path of the project file is. Those have slashes on every system.
pub fn inside(folder: &Path, path: &str) -> PathBuf {
    folder.join(path).components().collect()
}

/// How the project file names a place, if it is in the project.
pub fn within(folder: &Path, path: &Path) -> Option<String> {
    let parts = path.strip_prefix(folder).ok()?.components();
    let parts: Vec<_> = parts
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    Some(parts.join("/"))
}

/// What to start, with everything it needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub main: PathBuf,
    pub arguments: Vec<String>,
    pub folder: PathBuf,
    pub environment: BTreeMap<String, String>,
    pub input: Option<PathBuf>,
}

impl Program {
    pub fn launch(&self, folder: &Path) -> Result<Launch, String> {
        let input = (!self.input.is_empty()).then(|| inside(folder, &self.input));
        if let Some(missing) = input.as_ref().filter(|input| !input.is_file()) {
            return Err(format!(
                "“{}” reads its input from {}, which doesn't exist.",
                self.name,
                missing.display()
            ));
        }
        Ok(Launch {
            main: inside(folder, &self.main),
            input,
            arguments: split_arguments(&self.arguments)?,
            folder: if self.folder.is_empty() {
                folder.to_owned()
            } else {
                inside(folder, &self.folder)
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
        let missing = app.launch(folder.path()).unwrap_err();
        assert!(missing.contains("numbers.txt"), "{missing}");
        fs::create_dir(folder.path().join("data")).unwrap();
        fs::write(folder.path().join("data/numbers.txt"), "1").unwrap();
        let launch = app.launch(folder.path()).unwrap();
        assert_eq!(launch.arguments, ["--size", "20", "a b"]);
        assert_eq!(launch.input, Some(folder.path().join("data/numbers.txt")));

        save(folder.path(), &project).unwrap();
        assert_eq!(load(folder.path()).unwrap(), project);
        let saved = fs::read_to_string(folder.path().join(FILE_NAME)).unwrap();
        assert!(saved.contains("\"later\"") && saved.contains("data/numbers.txt"));
    }

    #[test]
    fn changes_its_programs() {
        let program = |name: &str, main: &str| Program {
            name: name.into(),
            main: main.into(),
            ..Program::default()
        };
        let mut project = Project::default();
        project.put(None, program("app", "src/main.c"));
        project.put(None, program("tests", "tests/run.c"));
        project.put(Some("app"), program("game", "src/main.c"));
        let names = |project: &Project| -> Vec<_> {
            let programs = project.programs.iter().flatten();
            programs.map(|program| program.name.clone()).collect()
        };
        assert_eq!(names(&project), ["game", "tests"]);

        let folder = Path::new("/p");
        assert!(project.moved(folder, Path::new("/p/src"), Path::new("/p/code/app")));
        assert_eq!(project.program("game").unwrap().main, "code/app/main.c");
        assert!(!project.moved(folder, Path::new("/p/other"), Path::new("/p/x")));
        // What left the project keeps its old name, so that people can find it.
        assert!(!project.moved(folder, Path::new("/p/tests"), Path::new("/q")));

        project.remove("game");
        assert_eq!(names(&project), ["tests"]);
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(load(folder.path()), Ok(Project::default()));
        fs::write(folder.path().join(FILE_NAME), "{").unwrap();
        assert!(load(folder.path()).unwrap_err().starts_with(FILE_NAME));
    }
}
