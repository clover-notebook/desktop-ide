//! Understands the commands that Make would run: which file is compiled how, and what
//! programs and libraries are made of.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_cmake::model::{Configuration, Kind, Model, Target};
use clover_toolchain::language;
use clover_toolchain::paths::joined;
use serde_json::{Value, json};

use crate::goals::Goals;
use crate::shell;

/// Options of compilers whose value is the next word.
const WITH_VALUE: [&str; 22] = [
    "-o",
    "-I",
    "-D",
    "-U",
    "-L",
    "-l",
    "-x",
    "-T",
    "-u",
    "-z",
    "-include",
    "-imacros",
    "-isystem",
    "-iquote",
    "-idirafter",
    "-isysroot",
    "-framework",
    "-arch",
    "-target",
    "-Xlinker",
    "-Xclang",
    "-Xpreprocessor",
];
/// These write which headers a file includes, which nobody needs here.
const ABOUT_HEADERS: [&str; 3] = ["-MF", "-MT", "-MQ"];
const COMPILERS: [&str; 6] = ["cc", "c++", "gcc", "g++", "clang", "clang++"];

/// Commands with the folder that each runs in.
#[derive(Debug, PartialEq, Eq)]
struct Step {
    folder: PathBuf,
    words: Vec<String>,
}

/// A file that was linked or packed.
struct Made {
    folder: PathBuf,
    kind: Kind,
    is_shared: bool,
    inputs: Vec<PathBuf>,
    links: Vec<String>,
}

/// A folder as this system writes it. Some versions of Make for Windows come from the
/// world of Linux and say `/c/code` or `/cygdrive/c/code`.
fn place(folder: &str) -> PathBuf {
    let of_disk = || {
        let rest = folder.strip_prefix("/cygdrive").unwrap_or(folder);
        let mut letters = rest.strip_prefix('/')?.chars();
        let disk = letters.next().filter(char::is_ascii_alphabetic)?;
        let rest = letters.as_str();
        (rest.is_empty() || rest.starts_with('/'))
            .then(|| format!("{disk}:/{}", rest.trim_start_matches('/')))
    };
    let known = cfg!(windows).then(of_disk).flatten();
    joined(Path::new(""), known.as_deref().unwrap_or(folder))
}

/// The folders that Make says it enters and leaves, in a place that can be followed line
/// by line.
pub struct Folders(Vec<PathBuf>);

impl Folders {
    pub fn new(folder: &Path) -> Self {
        Self(vec![folder.to_owned()])
    }

    pub fn now(&self) -> &Path {
        self.0.last().expect("the first one never leaves")
    }

    /// Whether this line was only about folders.
    pub fn follow(&mut self, line: &str) -> bool {
        // "make[1]: Entering directory '/x'". Before version 4 with a ` in front.
        let Some((who, words)) = line.split_once(": ") else {
            return false;
        };
        if !who.contains("make") {
            return false;
        }
        if let Some(folder) = words.strip_prefix("Entering directory ") {
            let folder = folder.trim_start_matches(['\'', '`']);
            self.0.push(place(folder.trim_end_matches('\'')));
            return true;
        }
        let leaves = words.starts_with("Leaving directory ");
        if leaves && self.0.len() > 1 {
            self.0.pop();
        }
        leaves
    }
}

/// What Make can't find and that isn't code, so something else has to make it.
pub fn missing(text: &str) -> Vec<String> {
    let names = text.lines().filter_map(|line| {
        let (_, rest) = line.split_once("No rule to make target ")?;
        let (name, _) = rest.split_once("', needed by ")?;
        Some(name.trim_start_matches(['\'', '`']))
    });
    let is_made = |name: &&str| {
        let path = Path::new(name);
        language::of_source(path).is_none() && !language::is_header(path) && !name.contains(' ')
    };
    names.filter(is_made).map(str::to_owned).collect()
}

fn steps(text: &str, folder: &Path) -> Vec<Step> {
    let mut folders = Folders::new(folder);
    let mut steps = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if folders.follow(line) {
            continue;
        }
        let mut line = line.to_owned();
        while line.ends_with('\\') {
            line.pop();
            let Some(next) = lines.next() else { break };
            line.push_str(next);
        }
        // A `cd` only counts until the end of its line.
        let mut here = folders.now().to_owned();
        for words in shell::commands(&line) {
            match (words[0].as_str(), words.get(1)) {
                ("cd", Some(place)) => here = joined(&here, place),
                _ => steps.push(Step {
                    folder: here.clone(),
                    words,
                }),
            }
        }
    }
    steps
}

/// The name of a program without its folder and its version, such as `gcc` for
/// `/usr/bin/x86_64-w64-mingw32-gcc-14.exe`.
fn bare_name(program: &str) -> &str {
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.strip_suffix(".exe").unwrap_or(name);
    let name = match name.rsplit_once('-') {
        Some((name, version)) if version.starts_with(|it: char| it.is_ascii_digit()) => name,
        _ => name,
    };
    name.rsplit('-').next().unwrap_or_default()
}

/// Where the compiler is in a command, which can start with `ccache`.
fn compiler_at(words: &[String]) -> Option<usize> {
    let is_helper = matches!(bare_name(&words[0]), "ccache" | "sccache" | "distcc");
    let at = usize::from(is_helper);
    let name = bare_name(words.get(at)?);
    COMPILERS.contains(&name).then_some(at)
}

#[derive(Default)]
struct Found {
    commands: Vec<Value>,
    known: HashSet<PathBuf>,
    /// Which source file an object file comes from.
    objects: HashMap<PathBuf, PathBuf>,
    made: BTreeMap<PathBuf, Made>,
    /// Its programs get the ending of Windows.
    for_windows: bool,
}

impl Found {
    fn add(&mut self, step: &Step) {
        if let Some(at) = compiler_at(&step.words) {
            return self.compile(&step.folder, &step.words[at..]);
        }
        let [first, options, output, inputs @ ..] = step.words.as_slice() else {
            return;
        };
        if bare_name(first) == "ar" && options.contains(['r', 'q']) {
            let inputs = inputs.iter().map(|path| joined(&step.folder, path));
            self.made.insert(
                joined(&step.folder, output),
                Made {
                    folder: step.folder.clone(),
                    kind: Kind::Library,
                    is_shared: false,
                    inputs: inputs.collect(),
                    links: Vec::new(),
                },
            );
        }
    }

    fn compile(&mut self, folder: &Path, words: &[String]) {
        let (mut options, mut links) = (vec![words[0].clone()], Vec::new());
        let (mut inputs, mut output) = (Vec::new(), None);
        let (mut only_compiles, mut is_shared) = (false, false);
        let mut rest = words[1..].iter();
        while let Some(word) = rest.next() {
            if ABOUT_HEADERS.contains(&word.as_str()) {
                rest.next();
                continue;
            }
            match word.as_str() {
                // It answers a question and makes nothing.
                "-M" | "-MM" | "-E" | "-S" | "--version" | "-v" | "-dumpmachine" => return,
                "-MD" | "-MMD" | "-MP" => {}
                "-c" => only_compiles = true,
                "-o" => output = rest.next().map(|path| joined(folder, path)),
                "-shared" | "-dynamiclib" => is_shared = true,
                _ if WITH_VALUE.contains(&word.as_str()) => {
                    let value = rest.next().cloned();
                    let is_link = matches!(word.as_str(), "-l" | "-L" | "-framework" | "-Xlinker");
                    let list = if is_link { &mut links } else { &mut options };
                    list.push(word.clone());
                    list.extend(value);
                }
                _ if word.starts_with("-l") => links.push(word.clone()),
                // Another place would be meant from another folder.
                _ if word.starts_with("-L") => {
                    let place = joined(folder, &word[2..]);
                    links.push(format!("-L{}", place.display()));
                }
                _ if word.starts_with("-Wl,") => links.push(word.clone()),
                "-pthread" => {
                    options.push(word.clone());
                    links.push(word.clone());
                }
                _ if word.starts_with('-') => options.push(word.clone()),
                _ if word.starts_with('@') => {}
                _ => inputs.push((word, joined(folder, word))),
            }
        }
        for (word, source) in &inputs {
            if language::of_source(source).is_none() {
                continue;
            }
            if self.known.insert(source.clone()) {
                let mut command = options.clone();
                command.extend(["-c".to_owned(), (*word).clone()]);
                self.commands.push(json!({
                    "directory": folder,
                    "command": shell::join(&command),
                    "file": source,
                }));
            }
            if only_compiles {
                let usual = || folder.join(source.file_stem()?).with_extension("o").into();
                if let Some(object) = output.clone().or_else(usual) {
                    self.objects.insert(object, source.clone());
                }
            }
        }
        if only_compiles || inputs.is_empty() {
            return;
        }
        let program =
            output.unwrap_or_else(|| folder.join(if self.for_windows { "a.exe" } else { "a.out" }));
        let kind = match is_shared {
            true => Kind::Library,
            false => Kind::Program,
        };
        self.made.insert(
            program,
            Made {
                folder: folder.to_owned(),
                kind,
                is_shared,
                inputs: inputs.into_iter().map(|(_, path)| path).collect(),
                links,
            },
        );
    }

    /// On Windows, the compiler adds the ending that the Makefile leaves out.
    fn on_disk(&self, file: &Path) -> PathBuf {
        match self.for_windows && file.extension().is_none() {
            true => file.with_extension("exe"),
            false => file.to_owned(),
        }
    }

    fn target(&self, root: &Path, file: &Path, made: &Made, goals: &Goals) -> Target {
        let mut sources = Vec::new();
        for input in &made.inputs {
            if let Some(source) = self.objects.get(input) {
                sources.push(source.clone());
            } else if self.known.contains(input) {
                sources.push(input.clone());
            }
        }
        // Only the first Makefile can be asked for something by its name.
        let is_file = |name: &&String| made.folder == root && joined(root, name) == file;
        let goal = goals.files.iter().find(is_file);
        Target {
            name: String::new(),
            kind: made.kind,
            file: Some(self.on_disk(file)),
            is_shared: made.is_shared,
            sources,
            is_own: true,
            goal: goal.cloned().unwrap_or_default(),
            links: made.links.clone(),
        }
    }
}

/// Files that are called alike get a longer name, so that people can choose one.
fn name_all(targets: &mut [Target], root: &Path) {
    let short = |target: &Target| {
        let name = target.file.as_ref().and_then(|file| file.file_name());
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        name.strip_suffix(".exe").unwrap_or(&name).to_owned()
    };
    let names: Vec<String> = targets.iter().map(short).collect();
    for (target, name) in targets.iter_mut().zip(&names) {
        let is_only = names.iter().filter(|other| *other == name).count() == 1;
        let path = target
            .file
            .as_ref()
            .and_then(|file| file.strip_prefix(root).ok());
        target.name = match path {
            Some(path) if !is_only => {
                let path = path.to_string_lossy().replace('\\', "/");
                path.strip_suffix(".exe").unwrap_or(&path).to_owned()
            }
            _ => name.clone(),
        };
    }
}

/// `text` is what Make would run in this folder.
pub fn read(text: &str, folder: &Path, goals: &Goals) -> Model {
    let mut found = Found {
        for_windows: cfg!(windows) && !goals.for_linux,
        ..Found::default()
    };
    for step in steps(text, folder) {
        found.add(&step);
    }
    let made = found.made.iter();
    let mut targets: Vec<Target> = made
        .map(|(file, made)| found.target(folder, file, made, goals))
        .collect();
    name_all(&mut targets, folder);
    Model {
        configurations: vec![Configuration {
            name: String::new(),
            targets,
            tests: Vec::new(),
        }],
        files: Vec::new(),
        commands: Arc::new(found.commands),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        std::env::temp_dir().join("été 2")
    }

    fn model(text: &str) -> Model {
        let goals = Goals {
            usual: Some("all".into()),
            files: vec!["bin/game".into()],
            ..Goals::default()
        };
        let there = root().display().to_string();
        read(&text.replace("ROOT", &there), &root(), &goals)
    }

    fn target<'a>(model: &'a Model, name: &str) -> &'a Target {
        let found = model.configurations[0].target(name);
        found.unwrap_or_else(|| panic!("{name} is not in {model:#?}"))
    }

    #[test]
    fn follows_objects_libraries_and_folders() {
        let model = model(
            "make: Entering directory 'ROOT'\n\
             mkdir -p bin obj\n\
             echo Compiling main.c\n\
             gcc -Wall -Iinclude -MMD -MF obj/main.d -c src/main.c -o obj/main.o\n\
             ccache /usr/bin/clang++-18 -std=c++20 \\\n    -c 'src/été 2.cpp'\n\
             make -C lib\n\
             make[1]: Entering directory 'ROOT/lib'\n\
             cc -c sum.c\n\
             ar rcs libsum.a sum.o\n\
             make[1]: Leaving directory 'ROOT/lib'\n\
             gcc obj/main.o 'été 2.o' lib/libsum.a -Llib -lsum -lm -o bin/game\n\
             make: Leaving directory 'ROOT'\n",
        );
        let game = target(&model, "game");
        assert_eq!(game.kind, Kind::Program);
        assert_eq!(game.goal, "bin/game");
        let sources = [root().join("src/main.c"), root().join("src/été 2.cpp")];
        assert_eq!(game.sources, sources);
        let folder = format!("-L{}", root().join("lib").display());
        assert_eq!(game.links, [folder.as_str(), "-lsum", "-lm"]);
        let sum = target(&model, "libsum.a");
        assert_eq!((sum.kind, sum.goal.as_str()), (Kind::Library, ""));
        assert_eq!(sum.sources, [root().join("lib/sum.c")]);
        assert_eq!(model.commands.len(), 3);
        assert_eq!(
            model.commands[0]["command"],
            "gcc -Wall -Iinclude -c src/main.c"
        );
        assert_eq!(model.commands[2]["directory"], json!(root().join("lib")));
    }

    #[test]
    fn reads_one_command_for_everything() {
        let model = model("cd src && gcc -g main.c util.c -o ../app -lm\ngcc -MM a.c > a.d\n");
        let app = target(&model, "app");
        assert_eq!(app.sources.len(), 2);
        let words = model
            .commands
            .iter()
            .map(|it| it["command"].as_str().unwrap());
        assert_eq!(
            words.collect::<Vec<_>>(),
            ["gcc -g -c main.c", "gcc -g -c util.c"]
        );
    }

    #[test]
    fn tells_programs_with_the_same_name_apart() {
        let model = model("cc a/main.c -o a/main\ncc b/main.c -o b/main\ncc c.c -o c\n");
        for name in ["a/main", "b/main", "c"] {
            target(&model, name);
        }
    }

    #[test]
    fn knows_compilers_by_any_name() {
        for name in [
            "gcc",
            "/usr/bin/gcc-14",
            "x86_64-w64-mingw32-gcc.exe",
            "clang-18",
        ] {
            assert!(COMPILERS.contains(&bare_name(name)), "{name}");
        }
        for name in ["git", "ld", "gcc-ar", "rm"] {
            assert!(!COMPILERS.contains(&bare_name(name)), "{name}");
        }
    }
}
