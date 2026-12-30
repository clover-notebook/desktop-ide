//! What a project says about itself in `clover-project.json`. The web IDE reads
//! and writes the same file, described in its docs/project.md.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clover_toolchain::options::{CStandard, CppStandard, Optimization, Options, Strictness};
use clover_words::t;
use clover_workspace::files::new_path;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use tasks::Task;

pub mod arguments;
pub mod builds;
pub mod includes;
pub mod numbers;
pub mod tasks;
pub mod todos;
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
    /// What counts for everybody in this project, whatever their settings say. Only
    /// the desktop app knows this field.
    #[serde(default, skip_serializing_if = "Build::is_empty")]
    pub build: Build,
    /// Commands to run by hand or around each build. Only the desktop app knows this
    /// field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<Task>,
    /// Fields of a newer version stay in the file.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// A missing choice leaves the one of the user.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Build {
    #[serde(default, rename = "c", skip_serializing_if = "Option::is_none")]
    pub c_standard: Option<CStandard>,
    #[serde(default, rename = "cpp", skip_serializing_if = "Option::is_none")]
    pub cpp_standard: Option<CppStandard>,
    #[serde(default, rename = "warnings", skip_serializing_if = "Option::is_none")]
    pub strictness: Option<Strictness>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optimization: Option<Optimization>,
    /// Names for the linker, such as `sqlite3`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub link: Vec<String>,
    /// Anything else for the compiler, one option each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Build {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn change(&self, options: &mut Options) {
        options.c_standard = self.c_standard.unwrap_or(options.c_standard);
        options.cpp_standard = self.cpp_standard.unwrap_or(options.cpp_standard);
        options.strictness = self.strictness.unwrap_or(options.strictness);
        options.optimization = self.optimization.unwrap_or(options.optimization);
        options.libraries.extend(self.link.iter().cloned());
        options.extra.extend(self.options.iter().cloned());
    }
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
        self.build.change(&mut options);
        let inside = |path: &str| folder.join(path).to_string_lossy().into_owned();
        let folders = self.include_folders(folder);
        options
            .include_folders
            .extend(folders.iter().map(|path| inside(path)));
        options
            .include_folders
            .push(folder.to_string_lossy().into_owned());
        options.defines.extend(self.written_defines());
        options
    }

    /// Where `#include` looks beside the folder of the project, as the file names it.
    pub fn include_folders(&self, folder: &Path) -> Vec<String> {
        match &self.include {
            Some(folders) => folders.clone(),
            // Most projects that have this folder mean it.
            None if folder.join("include").is_dir() => vec!["include".to_owned()],
            None => Vec::new(),
        }
    }

    /// `NAME` or `NAME=value`.
    pub fn written_defines(&self) -> Vec<String> {
        let defines = self.defines.iter().flatten();
        let written = defines.filter_map(|(name, value)| match value {
            Value::Bool(true) => Some(name.clone()),
            Value::String(text) => Some(format!("{name}={text}")),
            Value::Bool(false) | Value::Null => None,
            other => Some(format!("{name}={other}")),
        });
        written.collect()
    }

    /// Takes the macros that someone wrote as `NAME` or `NAME=value`.
    pub fn set_defines(&mut self, written: &[String]) -> Result<(), String> {
        let mut defines = Map::new();
        for define in written {
            let (name, value) = match define.split_once('=') {
                Some((name, value)) => (name.trim_end(), Some(value.trim_start())),
                None => (define.as_str(), None),
            };
            let mut letters = name.chars();
            let is_name = letters
                .next()
                .is_some_and(|first| first == '_' || first.is_alphabetic())
                && letters.all(|letter| letter == '_' || letter.is_alphanumeric());
            if !is_name {
                return Err(t!(
                    "Write macros as NAME or NAME=value. “{define}” isn't one.",
                    define
                ));
            }
            let value = match value {
                None => Value::Bool(true),
                // 010 and 1.50 have to stay as they are.
                Some(value) => match value.parse::<i64>() {
                    Ok(number) if number.to_string() == value => number.into(),
                    _ => value.into(),
                },
            };
            if defines.insert(name.to_owned(), value).is_some() {
                return Err(t!("{name} is there twice.", name));
            }
        }
        // What is turned off in the file isn't shown to anyone, so it isn't gone.
        for (name, value) in self.defines.iter().flatten() {
            if matches!(value, Value::Bool(false) | Value::Null) && !defines.contains_key(name) {
                defines.insert(name.clone(), value.clone());
            }
        }
        self.defines = (!defines.is_empty()).then_some(defines);
        Ok(())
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
        self.include.iter_mut().flatten().for_each(&mut follow);
        for task in &mut self.tasks {
            follow(&mut task.folder);
        }
        if let (Some(old), Some(new)) = (within(folder, from), within(folder, to)) {
            // Elsewhere, a path in a command starts from another folder.
            for task in self.tasks.iter_mut().filter(|task| task.folder.is_empty()) {
                if let Some(command) = tasks::follow(&task.command, &old, &new) {
                    task.command = command;
                    changed = true;
                }
            }
        }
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
            return Err(t!(
                "“{name}” reads its input from {missing}, which doesn't exist.",
                name = self.name,
                missing = missing.display()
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
    fn its_choices_count_more_than_those_of_the_user() {
        let folder = tempfile::tempdir().unwrap();
        let text = r#"{ "build": { "c": "gnu11", "warnings": "strict", "optimization": "2",
            "link": ["sqlite3"], "options": ["-pthread"], "later": 1 } }"#;
        fs::write(folder.path().join(FILE_NAME), text).unwrap();
        let project = load(folder.path()).unwrap();
        let user = Options {
            cpp_standard: CppStandard::Cpp17,
            libraries: vec!["curl".into()],
            ..Options::default()
        };
        let options = project.options(folder.path(), &user);
        assert_eq!(options.c_standard, CStandard::Gnu11);
        assert_eq!(options.cpp_standard, CppStandard::Cpp17);
        assert_eq!(options.strictness, Strictness::Strict);
        assert_eq!(options.optimization, Optimization::Fast);
        assert_eq!(options.libraries, ["curl", "sqlite3"]);
        assert_eq!(options.extra, ["-pthread"]);
        save(folder.path(), &project).unwrap();
        assert_eq!(load(folder.path()).unwrap(), project);

        save(folder.path(), &Project::default()).unwrap();
        let empty = fs::read_to_string(folder.path().join(FILE_NAME)).unwrap();
        assert_eq!(empty, "{}\n");
        let wrong = r#"{ "build": { "c": "c18" } }"#;
        fs::write(folder.path().join(FILE_NAME), wrong).unwrap();
        assert!(load(folder.path()).unwrap_err().contains("c18"));
    }

    #[test]
    fn takes_macros_as_people_write_them() {
        let mut project: Project =
            serde_json::from_str(r#"{ "defines": { "OFF": false, "OLD": 1 } }"#).unwrap();
        let written = ["DEBUG", "MAX = 64", "MODE=010", "NAME=\"a=b\"", "EMPTY="];
        let written = written.map(str::to_owned);
        project.set_defines(&written).unwrap();
        let defines = project.defines.as_ref().unwrap();
        assert_eq!(defines["MAX"], 64);
        assert_eq!(defines["MODE"], "010");
        assert_eq!(defines["OFF"], false);
        assert!(!defines.contains_key("OLD"));
        let mut again = project.written_defines();
        again.sort();
        assert_eq!(
            again,
            ["DEBUG", "EMPTY=", "MAX=64", "MODE=010", "NAME=\"a=b\""]
        );
        for wrong in [vec!["1A"], vec!["=2"], vec!["-DX"], vec!["A", "A=1"]] {
            let wrong: Vec<_> = wrong.into_iter().map(str::to_owned).collect();
            assert!(project.set_defines(&wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(load(folder.path()), Ok(Project::default()));
        fs::write(folder.path().join(FILE_NAME), "{").unwrap();
        assert!(load(folder.path()).unwrap_err().starts_with(FILE_NAME));
    }

    #[test]
    fn tasks_follow_what_moves() {
        let folder = Path::new("/p");
        let task = |command: &str, place: &str| Task {
            command: command.into(),
            folder: place.into(),
            ..Task::default()
        };
        let mut project = Project {
            tasks: vec![
                task("python tools/a.py", ""),
                task("python tools/a.py", "tools"),
            ],
            ..Project::default()
        };
        assert!(project.moved(folder, Path::new("/p/tools"), Path::new("/p/scripts")));
        assert_eq!(project.tasks[0].command, "python scripts/a.py");
        // It starts in the folder that moved, so it never meant that one.
        assert_eq!(project.tasks[1], task("python tools/a.py", "scripts"));
        assert!(!project.moved(folder, Path::new("/p/other"), Path::new("/p/b")));
    }
}
