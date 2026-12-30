//! What a project builds, as CMake wrote it down for us. The format is its "file API".

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_toolchain::paths::joined;
use clover_toolchain::wsl::Wsl;
use clover_words::t;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::listed::{self, Listed};

const CLIENT: &str = "client-clover-notebook";
const TARGETS: &str = "codemodel-v2";
const FILES: &str = "cmakeFiles-v1";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    /// One, or several with a build tool that can switch between them.
    pub configurations: Vec<Configuration>,
    /// The files of the project that say how it is built.
    pub files: Vec<PathBuf>,
    /// How each source file is compiled, in the form that clangd reads.
    pub commands: Arc<Vec<Value>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Configuration {
    /// Such as "Debug".
    pub name: String,
    pub targets: Vec<Target>,
    /// Those that the project lists for CTest.
    pub tests: Vec<Listed>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Program,
    Library,
    /// Something that isn't a file, such as a step that makes documentation.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    pub kind: Kind,
    /// The file that is built. A library of only headers has none.
    pub file: Option<PathBuf>,
    /// Programs on Windows look for it when they start.
    pub is_shared: bool,
    pub sources: Vec<PathBuf>,
    /// It belongs to the project, not to something that CMake downloaded for it.
    pub is_own: bool,
    /// What the build tool has to be asked for. Nothing if it only builds everything.
    pub goal: String,
    /// Options for the linker, as far as the build tool tells them.
    pub links: Vec<String>,
}

impl Configuration {
    pub fn target(&self, name: &str) -> Option<&Target> {
        self.targets.iter().find(|target| target.name == name)
    }

    /// The files of the project's own targets that are asked for.
    pub fn sources(&self, is_asked: impl Fn(&Target) -> bool) -> Vec<PathBuf> {
        let targets = self.targets.iter();
        let asked = targets.filter(|target| target.is_own && is_asked(target));
        asked.flat_map(|target| target.sources.clone()).collect()
    }

    /// The programs that someone could want to run.
    pub fn programs(&self) -> impl Iterator<Item = &Target> {
        let targets = self.targets.iter();
        targets.filter(|target| target.kind == Kind::Program && target.is_own)
    }

    /// What a source file belongs to. A program comes first, because it can run.
    pub fn target_of(&self, file: &Path) -> Option<&Target> {
        let has_it = |target: &&Target| target.sources.iter().any(|source| source == file);
        let targets = self.targets.iter();
        targets
            .filter(has_it)
            .min_by_key(|target| (target.kind != Kind::Program, !target.is_own))
    }

    /// Folders that programs need in `PATH` on Windows.
    pub fn library_folders(&self) -> Vec<PathBuf> {
        let shared = self.targets.iter().filter(|target| target.is_shared);
        let files = shared.filter_map(|target| target.file.as_ref()?.parent());
        let mut folders: Vec<PathBuf> = files.map(Path::to_owned).collect();
        folders.sort();
        folders.dedup();
        folders
    }
}

/// The version of C or C++ of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standard {
    /// Such as "gnu++20".
    Named(String),
    /// The project leaves it to the compiler.
    Usual,
}

/// Meson puts each option in quotes on Windows.
fn words(command: &str) -> impl DoubleEndedIterator<Item = &str> {
    command
        .split_whitespace()
        .map(|word| word.trim_matches('"'))
}

impl Model {
    /// How a file is compiled. Nothing for one that CMake doesn't compile.
    fn command_of(&self, file: &Path) -> Option<&str> {
        let is_it = |entry: &&Value| {
            let name = entry["file"].as_str();
            name.is_some_and(|name| Path::new(name) == file)
        };
        self.commands.iter().find(is_it)?["command"].as_str()
    }

    /// Whether a debugger can find lines and variables in what is made of these files.
    pub fn helps_debuggers(&self, sources: &[PathBuf]) -> bool {
        let mut commands = sources.iter().filter_map(|file| self.command_of(file));
        // The last such option counts, and `-g0` takes the others back.
        commands.all(|command| {
            let options = words(command).rev();
            let mut options = options.filter(|word| word.starts_with("-g"));
            options.next().is_some_and(|option| option != "-g0")
        })
    }

    pub fn standard_of(&self, file: &Path) -> Option<Standard> {
        let command = self.command_of(file)?;
        // The last one counts, as for the compiler.
        let named = words(command).rev();
        let mut named = named.filter_map(|word| word.strip_prefix("-std="));
        Some(match named.next() {
            // Compilers that don't know a new standard yet have a working name for it.
            Some("gnu2x") => Standard::Named("gnu23".into()),
            Some("c2x") => Standard::Named("c23".into()),
            Some(id) => Standard::Named(id.replace("++2b", "++23").replace("++2c", "++26")),
            None => Standard::Usual,
        })
    }

    /// The one with this name, or what there is.
    pub fn configuration(&self, name: &str) -> Option<&Configuration> {
        let mut all = self.configurations.iter();
        all.find(|one| one.name.eq_ignore_ascii_case(name))
            .or(self.configurations.first())
    }
}

/// Asks CMake to write its answer when it reads the project the next time.
pub fn ask(place: &Path) -> io::Result<()> {
    let folder = place.join(".cmake/api/v1/query").join(CLIENT);
    fs::create_dir_all(&folder)?;
    for question in [TARGETS, FILES] {
        fs::write(folder.join(question), "")?;
    }
    Ok(())
}

/// The newest answer. `source` is the folder of the project.
/// With `wsl`, the CMake of that Linux wrote it.
pub fn read(source: &Path, place: &Path, wsl: Option<&Wsl>) -> io::Result<Model> {
    let folder = place.join(".cmake/api/v1/reply");
    let index = newest_index(&folder)?;
    let index: Index = load(&folder.join(index), wsl)?;
    let answers = index.reply.get(CLIENT).cloned().unwrap_or_default();
    let file = |question: &str| {
        let name = answers.get(question)?.get("jsonFile")?.as_str()?;
        Some(folder.join(name))
    };
    let missing = || io::Error::other(t("CMake didn't say what the project builds"));
    let code: CodeModel = load(&file(TARGETS).ok_or_else(missing)?, wsl)?;
    let files: Inputs = load(&file(FILES).ok_or_else(missing)?, wsl)?;
    let mut configurations = Vec::new();
    for one in code.configurations {
        let mut targets = Vec::new();
        for known in one.targets {
            let target: FoundTarget = load(&folder.join(known.json_file), wsl)?;
            if !target.is_generator_provided {
                targets.push(target.describe(source, place));
            }
        }
        configurations.push(Configuration {
            tests: listed::read(source, place, &one.name, wsl),
            name: one.name,
            targets,
        });
    }
    let own = files.inputs.into_iter();
    let own = own.filter(|input| !input.is_generated && !input.is_external && !input.is_cmake);
    // Not every build tool writes this list.
    let list = load(&place.join("compile_commands.json"), None);
    let mut commands: Vec<Value> = list.unwrap_or_default();
    if let Some(wsl) = wsl {
        wsl.commands_outside(&mut commands);
    }
    Ok(Model {
        configurations,
        files: own.map(|input| joined(source, &input.path)).collect(),
        commands: Arc::new(commands),
    })
}

/// Newer versions of CMake also leave a note about a reading that failed, which isn't one.
pub fn has_answer(place: &Path) -> bool {
    newest_index(&place.join(".cmake/api/v1/reply")).is_ok()
}

/// Its name has the time in it, so that the last one is the newest.
fn newest_index(folder: &Path) -> io::Result<String> {
    let mut newest = None;
    for entry in fs::read_dir(folder)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with("index-") && name.ends_with(".json") {
            newest = newest.max(Some(name));
        }
    }
    newest.ok_or_else(|| io::Error::other(t("CMake gave no answer")))
}

fn load<T: DeserializeOwned>(path: &Path, wsl: Option<&Wsl>) -> io::Result<T> {
    Ok(match wsl {
        Some(wsl) => serde_json::from_str(&wsl.outside(&fs::read_to_string(path)?))?,
        None => serde_json::from_slice(&fs::read(path)?)?,
    })
}

#[derive(Deserialize)]
struct Index {
    reply: serde_json::Map<String, Value>,
}

#[derive(Deserialize)]
struct CodeModel {
    configurations: Vec<FoundConfiguration>,
}

#[derive(Deserialize)]
struct FoundConfiguration {
    name: String,
    targets: Vec<Known>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Known {
    json_file: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FoundTarget {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    name_on_disk: Option<String>,
    #[serde(default)]
    artifacts: Vec<Place>,
    #[serde(default)]
    sources: Vec<Place>,
    paths: Paths,
    #[serde(default)]
    is_generator_provided: bool,
}

#[derive(Deserialize)]
struct Place {
    path: String,
}

#[derive(Deserialize)]
struct Paths {
    source: String,
}

#[derive(Deserialize)]
struct Inputs {
    #[serde(default)]
    inputs: Vec<Input>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    path: String,
    #[serde(default)]
    is_generated: bool,
    #[serde(default)]
    is_external: bool,
    #[serde(default, rename = "isCMake")]
    is_cmake: bool,
}

impl FoundTarget {
    fn describe(self, source: &Path, place: &Path) -> Target {
        let kind = match self.kind.as_str() {
            "EXECUTABLE" => Kind::Program,
            "UTILITY" => Kind::Other,
            _ => Kind::Library,
        };
        // Beside the program, Windows gets a file for its debugger or its linker.
        let is_main = |file: &&Place| {
            let name = self.name_on_disk.as_deref();
            name.is_some_and(|name| file.path.rsplit('/').next() == Some(name))
        };
        let main = self.artifacts.iter().find(is_main);
        let file = main.or(self.artifacts.first());
        let from = joined(source, &self.paths.source);
        Target {
            kind,
            file: file.map(|file| joined(place, &file.path)),
            is_shared: matches!(self.kind.as_str(), "SHARED_LIBRARY" | "MODULE_LIBRARY"),
            sources: self
                .sources
                .iter()
                .map(|file| joined(source, &file.path))
                .collect(),
            is_own: from.starts_with(source) && !from.starts_with(place),
            goal: self.name.clone(),
            links: Vec::new(),
            name: self.name,
        }
    }
}
