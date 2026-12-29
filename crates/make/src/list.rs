//! Folders where another tool left a list of how each file is compiled, such as Bear or
//! Bazel. Nothing in it says what the programs are, but it is enough to help with the code
//! and to build a program like the project does.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_cmake::model::{Configuration, Kind, Model, Target};
use clover_cmake::project::Outcome;
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::options::Options;
use clover_toolchain::paths::joined;
use clover_words::t;
use serde_json::Value;

use crate::{add_options, shell};

const FILE_NAME: &str = "compile_commands.json";
/// Where people let their build tools write it.
const FOLDERS: [&str; 4] = ["", "build", "out", "builddir"];

pub fn file_of(folder: &Path) -> Option<PathBuf> {
    let places = FOLDERS.iter().map(|name| folder.join(name).join(FILE_NAME));
    places.into_iter().find(|file| file.is_file())
}

pub fn is_part(file: &Path) -> bool {
    file.file_name().is_some_and(|name| name == FILE_NAME)
}

pub fn read(folder: &Path) -> io::Result<Outcome<Model>> {
    let file = file_of(folder).ok_or(io::ErrorKind::NotFound)?;
    let entries: Vec<Value> = match serde_json::from_slice(&fs::read(&file)?) {
        Ok(entries) => entries,
        Err(error) => {
            let mut problem = Diagnostic::about_program(t!(
                "This list of commands can't be read: {error}",
                error
            ));
            problem.line = u32::try_from(error.line()).unwrap_or(1).max(1);
            problem.column = u32::try_from(error.column()).unwrap_or(1).max(1);
            problem.file = file;
            return Ok(Outcome::Failed {
                problems: vec![problem],
                details: String::new(),
            });
        }
    };
    let around = file.parent().unwrap_or(folder);
    let commands = entries.into_iter();
    let commands = commands.filter_map(|entry| tidy(entry, around)).collect();
    Ok(Outcome::Done {
        result: Model {
            configurations: vec![Configuration::default()],
            files: vec![file],
            commands: Arc::new(commands),
        },
        warnings: Vec::new(),
    })
}

/// With whole paths, and with the command in both forms that the format allows.
fn tidy(mut entry: Value, around: &Path) -> Option<Value> {
    let folder = joined(around, entry["directory"].as_str().unwrap_or_default());
    let file = joined(&folder, entry["file"].as_str()?);
    if let Some(words) = entry["arguments"].as_array() {
        let words = words.iter().filter_map(|word| word.as_str());
        let words: Vec<String> = words.map(str::to_owned).collect();
        entry["command"] = shell::join(&words).into();
    }
    entry["command"].as_str()?;
    entry["directory"] = folder.to_string_lossy().into();
    entry["file"] = file.to_string_lossy().into();
    Some(entry)
}

/// Adds what the list says about a program that starts in `main`. Its other files can
/// have their headers elsewhere, so the folders of all count.
pub fn add_listed_options(model: &Model, main: &Path, options: &mut Options) {
    let target = |sources| Target {
        name: String::new(),
        kind: Kind::Program,
        file: None,
        is_shared: false,
        sources,
        is_own: true,
        goal: String::new(),
        links: Vec::new(),
    };
    let is_main = |entry: &Value| {
        let file = entry["file"].as_str();
        file.is_some_and(|file| Path::new(file) == main)
    };
    if !model.commands.iter().any(is_main) {
        return;
    }
    add_options(model, &target(vec![main.to_owned()]), options);
    let files = model.commands.iter();
    let files = files.filter_map(|entry| Some(PathBuf::from(entry["file"].as_str()?)));
    let mut others = Options::default();
    add_options(model, &target(files.collect()), &mut others);
    for folder in others.include_folders {
        if !options.include_folders.contains(&folder) {
            options.include_folders.push(folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clover_cmake::model::Standard;
    use clover_toolchain::options::CStandard;
    use serde_json::json;

    #[test]
    fn reads_both_forms_and_adds_the_options_of_a_program() {
        let folder = tempfile::Builder::new().prefix("été ").tempdir().unwrap();
        let root = folder.path();
        assert_eq!(file_of(root), None);
        fs::create_dir(root.join("build")).unwrap();
        let list = json!([
            { "directory": root, "file": "src/main.c", "command": "cc -std=c11 -g -DMAIN -Iinclude -c src/main.c" },
            { "directory": ".", "file": "../lib/a.c", "arguments": ["cc", "-DLIB=a b", "-I", "../lib/include", "-c", "../lib/a.c"] },
            { "directory": "." },
        ]);
        let file = root.join("build").join(FILE_NAME);
        fs::write(&file, list.to_string()).unwrap();
        let Outcome::Done { result: model, .. } = read(root).unwrap() else {
            panic!("it wasn't read")
        };
        assert_eq!(model.files, std::slice::from_ref(&file));
        assert_eq!(model.commands.len(), 2);
        let main = root.join("src").join("main.c");
        let standard = model.standard_of(&main);
        assert_eq!(standard, Some(Standard::Named("c11".into())));
        let lib = root.join("lib").join("a.c");
        assert_eq!(model.standard_of(&lib), Some(Standard::Usual));

        let mut options = Options::default();
        add_listed_options(&model, &main, &mut options);
        assert_eq!(options.defines, ["MAIN"]);
        assert_eq!(options.c_standard, CStandard::C11);
        let folders = [root.join("include"), root.join("lib").join("include")];
        assert_eq!(
            options.include_folders,
            folders.map(|it| it.display().to_string())
        );
        let mut other = Options::default();
        add_listed_options(&model, &root.join("other.c"), &mut other);
        assert_eq!(other.include_folders, Vec::<String>::new());

        fs::write(&file, "[\n{ oh }]").unwrap();
        let Outcome::Failed { problems, .. } = read(root).unwrap() else {
            panic!("a mistake was missed")
        };
        assert_eq!((&problems[0].file, problems[0].line), (&file, 2));
    }
}
