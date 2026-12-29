//! Helps someone who writes a CMake file: what can come next, what a word means, and
//! where it comes from. Nothing of the project runs for this.

use clover_words::t;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use crate::FILE_NAME;
use crate::help::{Help, Kind};
use crate::script::{Call, Place, Script};

/// The file that someone writes, and the project around it.
pub struct Project {
    pub root: PathBuf,
    pub path: PathBuf,
    /// Every file of the project.
    pub files: Vec<PathBuf>,
    /// The texts of its other CMake files.
    pub others: Vec<(PathBuf, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Command,
    /// A function or macro of the project.
    Function,
    Variable,
    Property,
    Module,
    Keyword,
    Target,
    File,
    Folder,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub name: String,
    pub what: What,
    /// What to write, if it isn't the name.
    pub text: Option<String>,
    /// Markdown, or empty.
    pub explanation: String,
}

/// Where something is in a file. Lines and columns start at 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    pub path: PathBuf,
    pub line: u32,
    /// In UTF-16, as editors count.
    pub column: u32,
    pub length: u32,
}

/// So many are enough to go on typing.
const MOST: usize = 80;
const OPERATORS: &[&str] = &[
    "AND",
    "COMMAND",
    "DEFINED",
    "EQUAL",
    "EXISTS",
    "GREATER",
    "GREATER_EQUAL",
    "IN_LIST",
    "IS_ABSOLUTE",
    "IS_DIRECTORY",
    "LESS",
    "LESS_EQUAL",
    "MATCHES",
    "NOT",
    "OR",
    "POLICY",
    "STREQUAL",
    "TARGET",
    "TEST",
    "VERSION_EQUAL",
    "VERSION_GREATER",
    "VERSION_GREATER_EQUAL",
    "VERSION_LESS",
    "VERSION_LESS_EQUAL",
];

/// What the project itself gives a name, with the command that does.
struct Own {
    spot: Spot,
    line: String,
}

#[derive(Default)]
struct Names {
    functions: BTreeMap<String, Own>,
    targets: BTreeMap<String, Own>,
    variables: BTreeMap<String, Own>,
}

impl Names {
    fn read(project: &Project, script: &Script) -> Self {
        let mut names = Self::default();
        names.add(&project.path, script);
        for (path, text) in &project.others {
            names.add(path, &Script::read(text));
        }
        names
    }

    fn add(&mut self, path: &Path, script: &Script) {
        for call in &script.calls {
            let (names, first) = match script.name(call).as_str() {
                "function" | "macro" => (&mut self.functions, 0),
                "add_executable" | "add_library" | "add_custom_target" => (&mut self.targets, 0),
                "set" | "option" => (&mut self.variables, 0),
                "foreach" => (&mut self.variables, 0),
                "list" => (&mut self.variables, 1),
                _ => continue,
            };
            let (Some(name), Some(argument)) =
                (script.argument(call, first), call.arguments.get(first))
            else {
                continue;
            };
            if name.is_empty() || name.contains(['$', '{', '/']) {
                continue;
            }
            // The first place that names it is where it starts.
            names.entry(name.to_owned()).or_insert_with(|| {
                let end = (call.inside.end + 1).min(script.source.len());
                Own {
                    spot: spot(path, script.source, argument.range.clone()),
                    line: shortened(&script.source[call.name.start..end]),
                }
            });
        }
    }
}

fn spot(path: &Path, source: &str, range: std::ops::Range<usize>) -> Spot {
    let before = &source[..range.start];
    let line = before.rfind('\n').map_or(0, |at| at + 1);
    let units = |text: &str| text.encode_utf16().count() as u32;
    Spot {
        path: path.to_owned(),
        line: before.matches('\n').count() as u32,
        column: units(&source[line..range.start]),
        length: units(&source[range]),
    }
}

fn shortened(text: &str) -> String {
    let mut lines = text.lines();
    let first: Vec<_> = lines.by_ref().take(6).collect();
    let more = if lines.next().is_some() {
        "\n  …"
    } else {
        ""
    };
    first.join("\n") + more
}

struct Search<'a> {
    help: &'a Help,
    project: &'a Project,
    typed: &'a str,
    found: Vec<Suggestion>,
}

impl Search<'_> {
    fn fits(&self, name: &str) -> bool {
        let (name, typed) = (name.to_lowercase(), self.typed.to_lowercase());
        name.contains(&typed) && !self.found.iter().any(|it| it.name.to_lowercase() == name)
    }

    fn add(&mut self, name: &str, what: What, explanation: impl FnOnce() -> String) {
        if self.fits(name) {
            self.found.push(Suggestion {
                name: name.to_owned(),
                what,
                text: None,
                explanation: explanation(),
            });
        }
    }

    fn own(&mut self, names: &BTreeMap<String, Own>, what: What) {
        for (name, own) in names {
            // Someone is writing this one just now.
            if name == self.typed && own.spot.path == self.project.path {
                continue;
            }
            let place = || format!("In {}\n\n{}", place_of(self.project, own), code(own));
            self.add(name, what, place);
        }
    }

    fn known(&mut self, kind: Kind, what: What) {
        let help = self.help;
        for name in help.names(kind) {
            self.add(&name, what, || help.brief(kind, &name).unwrap_or_default());
        }
    }

    fn keywords<'b>(&mut self, words: impl IntoIterator<Item = &'b str>) {
        for word in words {
            self.add(word, What::Keyword, String::new);
        }
    }

    fn modules(&mut self, packages: bool) {
        let help = self.help;
        for module in help.names(Kind::Module) {
            let package = module.strip_prefix("Find").filter(|name| {
                name.starts_with(|char: char| char.is_ascii_uppercase() || char.is_ascii_digit())
            });
            let name = match package {
                Some(package) if packages => package,
                None if !packages => &module,
                _ => continue,
            };
            self.add(name, What::Module, || {
                help.brief(Kind::Module, &module).unwrap_or_default()
            });
        }
    }

    /// The files and folders directly in a folder of the project.
    fn files(&mut self, folder: &Path, only_folders: bool, named: &HashSet<PathBuf>) {
        let mut folders = Vec::new();
        for file in &self.project.files {
            let Ok(rest) = file.strip_prefix(folder) else {
                continue;
            };
            let mut parts = rest.components();
            let Some(name) = parts.next().and_then(|part| part.as_os_str().to_str()) else {
                continue;
            };
            if parts.next().is_some() {
                if folders.last() != Some(&name) && !folders.contains(&name) {
                    folders.push(name);
                }
            } else if !only_folders && *file != self.project.path && !named.contains(file) {
                self.add(name, What::File, String::new);
            }
        }
        for folder in folders {
            self.add(folder, What::Folder, String::new);
        }
        for suggestion in &mut self.found {
            if matches!(suggestion.what, What::File | What::Folder)
                && suggestion.name.contains([' ', ';', '#', '(', ')'])
            {
                suggestion.text = Some(suggestion.name.replace(' ', "\\ "));
            }
        }
    }
}

/// What can be written at this place, and from where on it replaces the text.
pub fn suggest(
    help: &Help,
    project: &Project,
    source: &str,
    offset: usize,
) -> Option<(usize, Vec<Suggestion>)> {
    let script = Script::read(source);
    let place = script.place(offset)?;
    let names = Names::read(project, &script);
    let mut search = Search {
        help,
        project,
        typed: "",
        found: Vec::new(),
    };
    let mut start;
    match place {
        Place::Command(range) => {
            start = range.start;
            search.typed = &source[start..offset];
            search.own(&names.functions, What::Function);
            search.known(Kind::Command, What::Command);
        }
        Place::Variable(range) => {
            start = range.start;
            search.typed = &source[start..offset];
            search.own(&names.variables, What::Variable);
            search.known(Kind::Variable, What::Variable);
            if !source[range.end..].starts_with('}') {
                for suggestion in &mut search.found {
                    suggestion.text = Some(format!("{}}}", suggestion.name));
                }
            }
        }
        Place::Argument(call, index, range) => {
            start = range.start;
            let written = &source[start..offset];
            let quoted = call.arguments.get(index).is_some_and(|it| it.quoted);
            search.typed = written;
            if !quoted && !written.contains(['/', '$']) {
                words(&mut search, &script, &names, call, index);
            }
            let command = script.name(call);
            let folder = names_folder(&command, index);
            if folder || names_files(&command, index) || written.contains('/') {
                let at = written.rfind('/').map_or(0, |at| at + 1);
                if let Some(within) = folder_of(project, &written[..at]) {
                    // Only files can follow a slash.
                    start += at;
                    search.typed = &written[at..];
                    search.files(&within, folder, &files_of(project, &script, call));
                    if command == "include" {
                        let is_script = |it: &Suggestion| it.name.ends_with(".cmake");
                        search
                            .found
                            .retain(|it| it.what != What::File || is_script(it));
                    }
                }
            }
        }
    }
    let typed = search.typed.to_lowercase();
    let mut found = search.found;
    // Stable, so that the names of the project stay before those of CMake.
    found.sort_by_key(|it| !it.name.to_lowercase().starts_with(&typed));
    found.truncate(MOST);
    Some((start, found))
}

/// What isn't a file: names of the project, and words that CMake knows.
fn words(search: &mut Search, script: &Script, names: &Names, call: &Call, index: usize) {
    let command = script.name(call);
    let before = || (0..index).rev().filter_map(|at| script.argument(call, at));
    let last = before().next();
    match (command.as_str(), index) {
        ("message", _) => return,
        ("if" | "elseif" | "while", _) => {
            if matches!(last, Some("TARGET")) {
                return search.own(&names.targets, What::Target);
            }
            search.own(&names.variables, What::Variable);
            search.keywords(OPERATORS.iter().copied());
            return search.known(Kind::Variable, What::Variable);
        }
        ("set" | "unset" | "option", 0) | ("list", 1) => {
            search.own(&names.variables, What::Variable);
            return search.known(Kind::Variable, What::Variable);
        }
        ("find_package", 0) => return search.modules(true),
        ("include", 0) => return search.modules(false),
        ("get_target_property", 2) => return search.known(Kind::Property, What::Property),
        _ => {}
    }
    if before().any(|word| word == "PROPERTIES" || word == "PROPERTY") {
        return search.known(Kind::Property, What::Property);
    }
    let first_target = command.starts_with("target_")
        || ["set_target_properties", "add_dependencies"].contains(&command.as_str());
    if (first_target && index == 0)
        || matches!(
            command.as_str(),
            "target_link_libraries" | "add_dependencies"
        )
        || (command == "get_target_property" && index == 1)
        || matches!(last, Some("TARGET" | "TARGETS"))
    {
        search.own(&names.targets, What::Target);
    }
    let first = script.argument(call, 0).filter(|_| index > 0);
    let keywords = search.help.keywords(&command, first);
    search.keywords(keywords.iter().map(String::as_str));
    if matches!((command.as_str(), index), ("set", 1) | ("option", 2)) {
        search.keywords(["ON", "OFF"]);
    }
}

fn names_folder(command: &str, index: usize) -> bool {
    match command {
        "add_subdirectory" | "aux_source_directory" => index == 0,
        "include_directories" | "link_directories" => true,
        "target_include_directories" | "target_link_directories" => index > 0,
        _ => false,
    }
}

fn names_files(command: &str, index: usize) -> bool {
    match command {
        "add_executable"
        | "add_library"
        | "target_sources"
        | "target_precompile_headers"
        | "install"
        | "source_group" => index > 0,
        "configure_file" | "include" | "set_source_files_properties" => true,
        _ => false,
    }
}

/// The folder that the start of a path means, such as `${CMAKE_SOURCE_DIR}/src/`.
fn folder_of(project: &Project, start: &str) -> Option<PathBuf> {
    let here = project.path.parent()?;
    let (base, rest) = match start.strip_prefix("${") {
        None => (here, start),
        Some(rest) => {
            let (name, rest) = rest.split_once('}')?;
            let base = match name {
                "CMAKE_CURRENT_SOURCE_DIR" | "CMAKE_CURRENT_LIST_DIR" => here,
                "CMAKE_SOURCE_DIR" | "PROJECT_SOURCE_DIR" => &project.root,
                _ => return None,
            };
            (base, rest.trim_start_matches('/'))
        }
    };
    if rest.contains('$') {
        return None;
    }
    let mut folder = base.to_owned();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(folder.pop()),
            part => folder.push(part),
        }
    }
    Some(folder)
}

/// The files that a command names already.
fn files_of(project: &Project, script: &Script, call: &Call) -> HashSet<PathBuf> {
    let arguments = call.arguments.iter();
    let texts = arguments.map(|argument| script.text(&argument.range));
    texts.filter_map(|text| folder_of(project, text)).collect()
}

fn code(own: &Own) -> String {
    format!("```cmake\n{}\n```", own.line)
}

fn place_of(project: &Project, own: &Own) -> String {
    let path = own.spot.path.strip_prefix(&project.root);
    let path = path.unwrap_or(&own.spot.path).to_string_lossy();
    t!(
        "{replace}, line {line}",
        replace = path.replace('\\', "/"),
        line = own.spot.line + 1
    )
}

fn explain_own(project: &Project, own: &Own) -> String {
    format!("{}\n\n{}", code(own), place_of(project, own))
}

/// What the word at this place means, in Markdown.
pub fn explain(help: &Help, project: &Project, source: &str, offset: usize) -> Option<String> {
    let script = Script::read(source);
    let names = Names::read(project, &script);
    let own = |names: &BTreeMap<String, Own>, name: &str| {
        names.get(name).map(|own| explain_own(project, own))
    };
    match script.place(offset)? {
        Place::Command(range) => {
            let name = script.text(&range);
            let call = script.calls.iter().find(|call| call.name == range);
            let first = call.and_then(|call| script.argument(call, 0));
            own(&names.functions, name)
                .or_else(|| help.explain(Kind::Command, &name.to_lowercase(), first))
        }
        Place::Variable(range) => {
            let name = script.text(&range);
            own(&names.variables, name).or_else(|| help.explain(Kind::Variable, name, None))
        }
        Place::Argument(call, index, range) => {
            let name = script.text(&range);
            if name.is_empty() || name.contains(['/', '$', ' ']) {
                return None;
            }
            let command = script.name(call);
            if matches!(command.as_str(), "find_package" | "include") && index == 0 {
                let package = format!("Find{name}");
                return help
                    .explain(Kind::Module, name, None)
                    .or_else(|| help.explain(Kind::Module, &package, None));
            }
            let is_property = |word: &str| word == "PROPERTIES" || word == "PROPERTY";
            let mut before = (0..index).filter_map(|at| script.argument(call, at));
            if (before.any(is_property) || command == "get_target_property")
                && let Some(text) = help.explain(Kind::Property, name, None)
            {
                return Some(text);
            }
            own(&names.targets, name)
                .or_else(|| own(&names.variables, name))
                // A single word such as WIN32 is one of the command, not a variable.
                .or_else(|| {
                    let variable = name.contains('_').then_some(name)?;
                    help.explain(Kind::Variable, variable, None)
                })
        }
    }
}

/// Where the word at this place comes from.
pub fn definition(project: &Project, source: &str, offset: usize) -> Option<Spot> {
    let script = Script::read(source);
    let names = Names::read(project, &script);
    let of = |names: &BTreeMap<String, Own>, name: &str| Some(names.get(name)?.spot.clone());
    match script.place(offset)? {
        Place::Command(range) => of(&names.functions, script.text(&range)),
        Place::Variable(range) => of(&names.variables, script.text(&range)),
        Place::Argument(call, index, range) => {
            let text = script.text(&range);
            let is_target = script.name(call) != "add_subdirectory";
            if let Some(spot) = of(&names.targets, text).filter(|_| is_target) {
                return Some(spot);
            }
            let mut path = folder_of(project, &text.replace("\\ ", " "))?;
            if names_folder(&script.name(call), index) {
                path.push(FILE_NAME);
            }
            let is_file = !text.is_empty() && project.files.contains(&path);
            if is_file {
                return Some(Spot {
                    path,
                    line: 0,
                    column: 0,
                    length: 0,
                });
            }
            of(&names.variables, text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let root = PathBuf::from("/project");
        let files = [
            "CMakeLists.txt",
            "main.c",
            "my list.c",
            "src/CMakeLists.txt",
            "src/a.c",
            "src/deep/b.c",
            "cmake/tools.cmake",
        ];
        Project {
            path: root.join("CMakeLists.txt"),
            files: files.iter().map(|file| root.join(file)).collect(),
            others: vec![
                (
                    root.join("src/CMakeLists.txt"),
                    "# é\nadd_library(engine a.c)\nset(ENGINE_OK 1)\n".into(),
                ),
                (
                    root.join("cmake/tools.cmake"),
                    "function(add_tool NAME)\nendfunction()\n".into(),
                ),
            ],
            root,
        }
    }

    fn help() -> Help {
        Help::of(&[
            (
                Kind::Command,
                "add_executable",
                " add_executable(<name> [WIN32] [source...])\n",
            ),
            (Kind::Command, "add_library", "\nMake a library.\n"),
            (
                Kind::Command,
                "target_link_libraries",
                " target_link_libraries(<t> <PRIVATE|PUBLIC> <i>)\n",
            ),
            (Kind::Variable, "ENGINE_ALL", "\nAll of it.\n"),
            (Kind::Variable, "CMAKE_<LANG>_FLAGS", "\nFlags.\n"),
            (Kind::Property, "CXX_STANDARD", "\nThe standard.\n"),
            (Kind::Module, "FindThreads", "\nThreads.\n"),
            (Kind::Module, "CTest", "\nTests.\n"),
        ])
    }

    fn cut(marked: &str) -> (String, usize) {
        (marked.replacen('|', "", 1), marked.find('|').unwrap())
    }

    /// The text from where it is replaced, then the names.
    fn suggested(marked: &str) -> String {
        let (source, offset) = cut(marked);
        let Some((start, found)) = suggest(&help(), &project(), &source, offset) else {
            return "nothing".into();
        };
        let names = found.into_iter().map(|it| it.text.unwrap_or(it.name));
        format!(
            "{}: {}",
            &source[start..offset],
            names.collect::<Vec<_>>().join(" ")
        )
    }

    #[test]
    fn suggests_commands() {
        assert_eq!(
            suggested("add_|"),
            "add_: add_tool add_executable add_library"
        );
        assert_eq!(
            suggested("LIB|(x)"),
            "LIB: add_library target_link_libraries"
        );
        assert_eq!(suggested("# add_|"), "nothing");
    }

    #[test]
    fn suggests_variables() {
        assert_eq!(suggested("set(X ${ENG|"), "ENG: ENGINE_OK} ENGINE_ALL}");
        assert_eq!(suggested("set(X \"${cxx|}\")"), "cxx: CMAKE_CXX_FLAGS");
        assert_eq!(suggested("set(ENG|)"), "ENG: ENGINE_OK ENGINE_ALL");
        assert_eq!(suggested("if(NO|)"), "NO: NOT");
    }

    #[test]
    fn suggests_what_a_command_takes() {
        assert_eq!(suggested("add_executable(app W|)"), "W: WIN32");
        assert_eq!(
            suggested("add_library(app STATIC x.c)\ntarget_link_libraries(app P|)"),
            "P: PRIVATE PUBLIC app"
        );
        assert_eq!(
            suggested("target_link_libraries(app PRIVATE en|)"),
            "en: engine"
        );
        assert_eq!(
            suggested("set_target_properties(a PROPERTIES CXX|)"),
            "CXX: CXX_STANDARD"
        );
        assert_eq!(suggested("find_package(|)"), ": Threads");
        assert_eq!(suggested("include(C|)"), "C: CTest cmake src");
        assert_eq!(suggested("message(add_|)"), "add_: ");
    }

    #[test]
    fn suggests_files() {
        assert_eq!(
            suggested("add_executable(app main.c m|)"),
            "m: my\\ list.c cmake"
        );
        assert_eq!(
            suggested("add_executable(app src/|)"),
            ": a.c deep CMakeLists.txt"
                .replace("a.c deep CMakeLists.txt", "CMakeLists.txt a.c deep")
        );
        assert_eq!(
            suggested("add_executable(app \"${CMAKE_SOURCE_DIR}/src/deep/|"),
            ": b.c"
        );
        assert_eq!(suggested("add_subdirectory(|)"), ": src cmake");
        assert_eq!(suggested("add_executable(app ${OTHER}/|)"), "${OTHER}/: ");
    }

    fn explained(marked: &str) -> String {
        let (source, offset) = cut(marked);
        explain(&help(), &project(), &source, offset).unwrap_or_default()
    }

    #[test]
    fn explains_words() {
        assert!(explained("ADD_lib|rary(x)").contains("Make a library."));
        assert!(explained("set(A ${CMAKE_C_|FLAGS})").contains("Flags."));
        assert!(explained("find_package(Thr|eads)").contains("Threads."));
        assert_eq!(
            explained("target_link_libraries(app eng|ine)"),
            "```cmake\nadd_library(engine a.c)\n```\n\nsrc/CMakeLists.txt, line 2"
        );
        assert_eq!(explained("set(A no|thing)"), "");
    }

    #[test]
    fn finds_where_words_come_from() {
        let found = |marked: &str| {
            let (source, offset) = cut(marked);
            let spot = definition(&project(), &source, offset)?;
            let path = spot
                .path
                .strip_prefix("/project")
                .unwrap()
                .to_string_lossy();
            Some(format!(
                "{} {} {}",
                path.replace('\\', "/"),
                spot.line,
                spot.column
            ))
        };
        assert_eq!(found("add_to|ol(x)").unwrap(), "cmake/tools.cmake 0 9");
        assert_eq!(
            found("set(A ${ENGINE_|OK})").unwrap(),
            "src/CMakeLists.txt 2 4"
        );
        assert_eq!(
            found("target_link_libraries(a eng|ine)").unwrap(),
            "src/CMakeLists.txt 1 12"
        );
        assert_eq!(
            found("add_subdirectory(s|rc)").unwrap(),
            "src/CMakeLists.txt 0 0"
        );
        assert_eq!(found("add_executable(a src/|a.c)").unwrap(), "src/a.c 0 0");
        assert_eq!(
            found("add_executable(a my\\ l|ist.c)").unwrap(),
            "my list.c 0 0"
        );
        assert_eq!(found("project(|)"), None);
    }
}
