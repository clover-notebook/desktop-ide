//! Commands that a project keeps, to run them by hand or around each build, and those
//! that people already have in `.vscode/tasks.json`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clover_words::t;
use clover_workspace::json;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Project, inside};

pub const FILE_OF_VS_CODE: &str = ".vscode/tasks.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum When {
    /// Only when someone runs it.
    #[default]
    Asked,
    BeforeBuild,
    /// Once a build went well, before the program starts.
    AfterBuild,
}

impl When {
    fn is_asked(&self) -> bool {
        *self == Self::Asked
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub name: String,
    /// As people type it in a terminal, with places to fill in such as `${file}`.
    pub command: String,
    #[serde(default, skip_serializing_if = "When::is_asked")]
    pub when: When,
    /// Where it runs, from the folder of the project file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// What to start.
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    /// The shell reads it.
    Line(String),
    Program(String, Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub name: String,
    pub start: Start,
    pub folder: PathBuf,
    pub environment: BTreeMap<String, String>,
}

/// What the places to fill in stand for.
#[derive(Clone, Debug, Default)]
pub struct Around {
    pub project: PathBuf,
    /// The open file.
    pub file: Option<PathBuf>,
    pub line: u32,
    /// What was built, for a task after a build.
    pub program: Option<PathBuf>,
}

impl Around {
    fn value(&self, name: &str) -> Result<String, String> {
        let shown = |path: &Path| path.to_string_lossy().into_owned();
        let part = |part: Option<&std::ffi::OsStr>| {
            part.map(|part| part.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        if let Some(name) = name.strip_prefix("env:") {
            return Ok(std::env::var(name).unwrap_or_default());
        }
        match name {
            "workspaceFolder" | "workspaceRoot" | "cwd" => return Ok(shown(&self.project)),
            "workspaceFolderBasename" => return Ok(part(self.project.file_name())),
            "pathSeparator" | "/" => return Ok(std::path::MAIN_SEPARATOR_STR.to_owned()),
            "lineNumber" => return Ok(self.line.to_string()),
            "program" => {
                let program = self.program.as_deref();
                return program.map(shown).ok_or_else(|| {
                    t("${program} is only known in a task after a build.").to_owned()
                });
            }
            _ => {}
        }
        let is_about_file = name.starts_with("file") || name.starts_with("relativeFile");
        let file = match (is_about_file, &self.file) {
            (true, Some(file)) => file,
            (true, None) => {
                return Err(t!(
                    "Open a file first, for {place}.",
                    place = format!("${{{name}}}")
                ));
            }
            (false, _) => {
                return Err(t!(
                    "Nothing is known for {place}.",
                    place = format!("${{{name}}}")
                ));
            }
        };
        let folder = file.parent().unwrap_or(&self.project);
        let within = |path: &Path| shown(path.strip_prefix(&self.project).unwrap_or(path));
        Ok(match name {
            "file" => shown(file),
            "fileBasename" => part(file.file_name()),
            "fileBasenameNoExtension" => part(file.file_stem()),
            "fileExtname" => {
                let end = part(file.extension());
                if end.is_empty() {
                    end
                } else {
                    format!(".{end}")
                }
            }
            "fileDirname" => shown(folder),
            "fileDirnameBasename" => part(folder.file_name()),
            "relativeFile" => within(file),
            "relativeFileDirname" => within(folder),
            _ => {
                return Err(t!(
                    "Nothing is known for {place}.",
                    place = format!("${{{name}}}")
                ));
            }
        })
    }

    /// Puts the values in their places. `${` without an end stays, and so does a
    /// variable of the shell such as `$HOME`.
    pub fn fill(&self, text: &str) -> Result<String, String> {
        let mut filled = String::new();
        let mut rest = text;
        while let Some(start) = rest.find("${") {
            let Some(length) = rest[start..].find('}') else {
                break;
            };
            filled.push_str(&rest[..start]);
            filled.push_str(&self.value(&rest[start + 2..start + length])?);
            rest = &rest[start + length + 1..];
        }
        filled.push_str(rest);
        Ok(filled)
    }
}

impl Task {
    pub fn step(&self, around: &Around) -> Result<Step, String> {
        let about = |problem| t!("“{task}” can't run. {problem}", task = self.name, problem);
        let folder = match self.folder.is_empty() {
            true => around.project.clone(),
            false => inside(&around.project, &self.folder),
        };
        if !folder.is_dir() {
            let problem = t!(
                "Its folder doesn't exist: {folder}",
                folder = folder.display()
            );
            return Err(about(problem));
        }
        Ok(Step {
            name: self.name.clone(),
            start: Start::Line(around.fill(&self.command).map_err(about)?),
            folder,
            environment: BTreeMap::new(),
        })
    }
}

impl Project {
    pub fn tasks_for(&self, when: When) -> impl Iterator<Item = &Task> {
        self.tasks.iter().filter(move |task| task.when == when)
    }

    /// Puts a task in the place of the one that was called `before`, or adds it.
    pub fn put_task(&mut self, before: Option<&str>, task: Task) -> Result<(), String> {
        let is_taken = self.tasks.iter().any(|old| old.name == task.name);
        if is_taken && before != Some(&task.name) {
            return Err(t!(
                "There is already a task called “{name}”.",
                name = task.name
            ));
        }
        let old = before.and_then(|name| self.tasks.iter().position(|old| old.name == name));
        match old {
            Some(index) => self.tasks[index] = task,
            None => self.tasks.push(task),
        }
        Ok(())
    }
}

/// Names a file or folder of the project that has another place now. Only whole
/// words count, because anything can be in a command.
pub(crate) fn follow(command: &str, old: &str, new: &str) -> Option<String> {
    let is_edge = |letter: Option<char>| {
        letter.is_none_or(|letter| letter.is_whitespace() || "\"'=;&|<>()".contains(letter))
    };
    let mut text = String::new();
    let (mut rest, mut changed) = (command, false);
    while let Some(at) = rest.find(old) {
        let (before, after) = (&rest[..at], &rest[at + old.len()..]);
        let left = before.strip_suffix("./").unwrap_or(before);
        let left = left.strip_suffix("${workspaceFolder}/").unwrap_or(left);
        let last = left.chars().last().or(text.chars().last());
        let is_name = is_edge(last) && (after.starts_with('/') || is_edge(after.chars().next()));
        text.push_str(before);
        text.push_str(if is_name { new } else { old });
        changed |= is_name;
        rest = after;
    }
    text.push_str(rest);
    changed.then_some(text)
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Foreign {
    label: Option<String>,
    /// The name of labels until 2018.
    task_name: Option<String>,
    r#type: Option<String>,
    command: Option<Word>,
    args: Option<Vec<Word>>,
    options: Option<ForeignOptions>,
    depends_on: Option<Names>,
    hide: bool,
    windows: Option<Box<Foreign>>,
    osx: Option<Box<Foreign>>,
    linux: Option<Box<Foreign>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ForeignOptions {
    cwd: Option<String>,
    env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Word {
    Plain(String),
    Quoted { value: Text },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Text {
    One(String),
    Many(Vec<String>),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Names {
    One(String),
    Many(Vec<Value>),
}

/// The tasks of VS Code in a project. They are only read.
#[derive(Clone, Debug, Default)]
pub struct Foreigners {
    tasks: Vec<Foreign>,
    /// What counts for all of them.
    options: ForeignOptions,
}

/// A missing file has no tasks.
pub fn of_vs_code(folder: &Path) -> Result<Foreigners, String> {
    let text = match fs::read_to_string(folder.join(FILE_OF_VS_CODE)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Foreigners::default()),
        Err(error) => return Err(format!("{FILE_OF_VS_CODE}: {error}")),
    };
    read(&text).map_err(|error| format!("{FILE_OF_VS_CODE}: {error}"))
}

fn read(text: &str) -> Result<Foreigners, serde_json::Error> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct File {
        // One that we can't read doesn't take the others away.
        tasks: Vec<Value>,
        options: ForeignOptions,
    }
    let plain = json::plain(text);
    if plain.trim().is_empty() {
        return Ok(Foreigners::default());
    }
    let file: File = serde_json::from_str(&plain)?;
    let tasks = file.tasks.into_iter();
    Ok(Foreigners {
        tasks: tasks
            .filter_map(|task| serde_json::from_value::<Foreign>(task).ok())
            .map(Foreign::for_this_system)
            .collect(),
        options: file.options,
    })
}

impl Word {
    fn text(&self) -> String {
        match self {
            Self::Plain(text) => text.clone(),
            Self::Quoted { value } => match value {
                Text::One(text) => text.clone(),
                Text::Many(texts) => texts.join(" "),
            },
        }
    }
}

/// An argument for the shell. One that someone quoted already stays as it is.
fn quoted(word: &Word, text: &str) -> String {
    let is_done = matches!(word, Word::Plain(_)) && text.starts_with(['"', '\'']);
    let is_safe = !text.is_empty() && !text.contains(char::is_whitespace);
    match is_done || (is_safe && matches!(word, Word::Plain(_))) {
        true => text.to_owned(),
        false => format!("\"{}\"", text.replace('"', "\\\"")),
    }
}

impl Foreign {
    fn name(&self) -> Option<&str> {
        self.label.as_deref().or(self.task_name.as_deref())
    }

    fn for_this_system(mut self) -> Self {
        let own = match std::env::consts::OS {
            "windows" => self.windows.take(),
            "macos" => self.osx.take(),
            _ => self.linux.take(),
        };
        if let Some(own) = own {
            self.r#type = own.r#type.or(self.r#type);
            self.command = own.command.or(self.command);
            self.args = own.args.or(self.args);
            self.options = own.options.or(self.options);
        }
        self
    }

    /// Only these kinds are commands. Others belong to extensions of VS Code.
    fn is_command(&self) -> bool {
        matches!(
            self.r#type.as_deref(),
            None | Some("shell" | "process" | "cppbuild")
        )
    }

    fn names_before(&self) -> Vec<String> {
        match &self.depends_on {
            None => Vec::new(),
            Some(Names::One(name)) => vec![name.clone()],
            Some(Names::Many(names)) => names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
        }
    }

    fn step(&self, shared: &ForeignOptions, around: &Around) -> Result<Option<Step>, String> {
        let Some(command) = &self.command else {
            return Ok(None);
        };
        let program = around.fill(&command.text())?;
        let args = self.args.iter().flatten();
        let args: Vec<_> = args
            .map(|word| Ok((word, around.fill(&word.text())?)))
            .collect::<Result<_, String>>()?;
        let start = if self.r#type.as_deref() == Some("process") {
            Start::Program(program, args.into_iter().map(|(_, text)| text).collect())
        } else {
            // Without arguments, the command is a whole line already.
            let mut line = match (command, args.is_empty()) {
                (Word::Plain(_), true) => program,
                _ => quoted(command, &program),
            };
            for (word, text) in &args {
                line.push(' ');
                line.push_str(&quoted(word, text));
            }
            Start::Line(line)
        };
        let own = self.options.clone().unwrap_or_default();
        let folder = match own.cwd.as_ref().or(shared.cwd.as_ref()) {
            Some(folder) => around.project.join(around.fill(folder)?),
            None => around.project.clone(),
        };
        let mut environment = BTreeMap::new();
        for (name, value) in shared.env.iter().chain(&own.env) {
            environment.insert(name.clone(), around.fill(value)?);
        }
        Ok(Some(Step {
            name: self.name().unwrap_or_default().to_owned(),
            start,
            folder,
            environment,
        }))
    }
}

impl Foreigners {
    /// Each name with its command, for a list.
    pub fn names(&self) -> Vec<(String, String)> {
        let seen = self.tasks.iter().filter(|task| {
            !task.hide && task.is_command() && (task.command.is_some() || task.depends_on.is_some())
        });
        seen.filter_map(|task| {
            let mut words: Vec<_> = task.command.iter().map(Word::text).collect();
            words.extend(task.args.iter().flatten().map(Word::text));
            Some((task.name()?.to_owned(), words.join(" ")))
        })
        .collect()
    }

    /// What to run for a task, with those that have to run before it.
    pub fn steps(&self, name: &str, around: &Around) -> Result<Vec<Step>, String> {
        let (mut steps, mut seen) = (Vec::new(), Vec::new());
        self.collect(name, around, &mut seen, &mut steps)
            .map_err(|problem| t!("“{task}” can't run. {problem}", task = name, problem))?;
        Ok(steps)
    }

    fn collect(
        &self,
        name: &str,
        around: &Around,
        seen: &mut Vec<String>,
        steps: &mut Vec<Step>,
    ) -> Result<(), String> {
        // Also ends when two of them wait for each other.
        if seen.iter().any(|known| known == name) {
            return Ok(());
        }
        seen.push(name.to_owned());
        let task = self.tasks.iter().find(|task| task.name() == Some(name));
        let task = task.ok_or(t!("There is no task “{name}”.", name))?;
        if !task.is_command() {
            let kind = task.r#type.clone().unwrap_or_default();
            return Err(t!(
                "“{name}” has the type {kind}, which only an extension of VS Code knows.",
                name,
                kind
            ));
        }
        for before in task.names_before() {
            self.collect(&before, around, seen, steps)?;
        }
        steps.extend(task.step(&self.options, around)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn around() -> Around {
        Around {
            project: "/my app".into(),
            file: Some("/my app/src/main.test.c".into()),
            line: 7,
            program: None,
        }
    }

    #[cfg(unix)]
    #[test]
    fn fills_in_the_places() {
        let fill = |text: &str| around().fill(text);
        assert_eq!(
            fill("a ${file} $HOME ${"),
            Ok("a /my app/src/main.test.c $HOME ${".into())
        );
        assert_eq!(
            fill("${relativeFile}|${fileBasenameNoExtension}|${fileExtname}|${fileDirname}"),
            Ok("src/main.test.c|main.test|.c|/my app/src".into())
        );
        assert_eq!(
            fill("${workspaceFolderBasename}:${lineNumber}"),
            Ok("my app:7".into())
        );
        assert!(fill("${program}").unwrap_err().contains("after a build"));
        assert!(fill("${input:name}").unwrap_err().contains("input:name"));
        let nothing = Around::default();
        assert!(nothing.fill("${file}").unwrap_err().contains("Open a file"));
    }

    #[test]
    fn follows_files_that_move() {
        let follow = |command: &str| follow(command, "tools/gen.py", "scripts/make.py");
        assert_eq!(
            follow("python tools/gen.py > out.h; python \"./tools/gen.py\"").unwrap(),
            "python scripts/make.py > out.h; python \"./scripts/make.py\""
        );
        assert_eq!(follow("python other/tools/gen.py tools/gen.pyc"), None);
        assert_eq!(
            super::follow("ls data/a", "data", "input").unwrap(),
            "ls input/a"
        );
    }

    #[cfg(unix)]
    const VS_CODE: &str = r#"{
        // See https://go.microsoft.com/fwlink/?LinkId=733558
        "version": "2.0.0",
        "options": { "env": { "LEVEL": "1" } },
        "tasks": [
            { "label": "generate", "command": "python gen.py > out.h" },
            { "label": "all", "dependsOn": ["generate", "compile"] },
            {
                "type": "cppbuild", "label": "compile", "dependsOn": "all",
                "command": "/usr/bin/gcc",
                "args": ["-g", "${file}", "-o", { "value": "a b", "quoting": "escape" }],
                "options": { "cwd": "${fileDirname}", "env": { "LEVEL": "2" } },
            },
            { "label": "exact", "type": "process", "command": "echo", "args": ["a b"] },
            { "label": "web", "type": "npm", "script": "build" },
            { "label": 3 },
        ],
    }"#;

    #[cfg(unix)]
    #[test]
    fn reads_the_tasks_of_vs_code() {
        let all = read(VS_CODE).unwrap();
        let names: Vec<_> = all.names().into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["generate", "all", "compile", "exact"]);
        let steps = all.steps("all", &around()).unwrap();
        let names: Vec<_> = steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(names, ["generate", "compile"]);
        assert_eq!(steps[0].start, Start::Line("python gen.py > out.h".into()));
        assert_eq!(steps[0].environment["LEVEL"], "1");
        assert_eq!(
            steps[1].start,
            Start::Line("/usr/bin/gcc -g \"/my app/src/main.test.c\" -o \"a b\"".into())
        );
        assert_eq!(steps[1].environment["LEVEL"], "2");
        assert_eq!(steps[1].folder, Path::new("/my app/src"));
        let exact = all.steps("exact", &around()).unwrap().remove(0);
        assert_eq!(
            exact.start,
            Start::Program("echo".into(), vec!["a b".into()])
        );
        assert!(all.steps("web", &around()).unwrap_err().contains("npm"));
        assert!(all.steps("none", &around()).is_err());
    }

    #[test]
    fn keeps_tasks_in_the_project() {
        let text = r#"{"name": "a", "command": "b", "when": "before-build", "new": 1}"#;
        let task: Task = serde_json::from_str(text).unwrap();
        assert_eq!(task.when, When::BeforeBuild);
        let mut project = Project::default();
        project.put_task(None, task.clone()).unwrap();
        assert!(project.put_task(None, task.clone()).is_err());
        let other = Task {
            name: "c".into(),
            ..task
        };
        project.put_task(Some("a"), other).unwrap();
        assert_eq!(project.tasks_for(When::BeforeBuild).count(), 1);
        assert_eq!(project.tasks[0].other["new"], 1);
    }
}
