//! The files that a new project starts with: a program, a game, an app with buttons, a
//! library or a notebook. The app builds them by itself, or they are a CMake project
//! that every other IDE opens too.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use clover_libraries::recipe;
use clover_project::{Program, Project};
use clover_toolchain::language::Language;
use clover_toolchain::options::{CStandard, CppStandard};
use serde_json::json;

mod cmake;
pub mod code;
mod names;
mod notebook;
mod sets;

use names::Names;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Program,
    Game,
    App,
    Library,
    Notebook,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Program,
        Self::Game,
        Self::App,
        Self::Library,
        Self::Notebook,
    ];

    /// Libraries of the catalog that its code uses.
    pub fn libraries(self) -> &'static [&'static str] {
        match self {
            Self::Game => &["raylib"],
            Self::App => &["imgui"],
            Self::Program | Self::Library | Self::Notebook => &[],
        }
    }

    /// Dear ImGui only exists for C++.
    pub fn is_only_cpp(self) -> bool {
        self == Self::App
    }

    /// The app alone runs a notebook, so it has no tests and nothing for CMake.
    pub fn is_code(self) -> bool {
        self != Self::Notebook
    }
}

#[derive(Clone, Debug)]
pub struct Wish {
    pub kind: Kind,
    /// Also the name of the folder.
    pub name: String,
    pub language: Language,
    /// With code that does something, in more than one file.
    pub has_example: bool,
    pub has_tests: bool,
    pub uses_cmake: bool,
    /// What CMake compiles with. The app has its own settings for that.
    pub c_standard: CStandard,
    pub cpp_standard: CppStandard,
}

impl Wish {
    pub fn is_cpp(&self) -> bool {
        self.language == Language::Cpp || self.kind.is_only_cpp()
    }

    pub fn is_for_cmake(&self) -> bool {
        self.uses_cmake && self.kind.is_code()
    }
}

/// The files of a project, each with its path, with `/`, and its text. The first is
/// the one to open.
pub fn files(wish: &Wish) -> Vec<(String, String)> {
    let names = Names::of(&wish.name, wish.kind);
    let (is_cpp, has_example) = (wish.is_cpp(), wish.has_example);
    let mut set = sets::code(wish.kind, is_cpp, has_example).to_vec();
    if wish.has_tests {
        set.extend(sets::tests(wish.kind, is_cpp, has_example));
    }
    let filled = |(path, text): (&str, &str)| (names.fill(path), names.fill(text));
    let mut files: Vec<_> = set.into_iter().map(filled).collect();
    if wish.kind == Kind::Notebook {
        files.push(notebook::file(wish));
    } else if wish.uses_cmake {
        let paths: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
        let lists = cmake::lists(wish, &names, &paths);
        files.push(("CMakeLists.txt".into(), lists));
    } else if let Some(project) = project(wish, &names, &files) {
        files.push((clover_project::FILE_NAME.into(), project));
    }
    if wish.kind == Kind::Library {
        files.push(("clover-library.json".into(), library(wish, &names)));
    }
    files.push(("README.md".into(), readme(wish, &names)));
    files.push((
        ".gitignore".into(),
        names.fill(include_str!("../files/gitignore")),
    ));
    files
}

/// What tests without a framework need: a header with `CHECK`, called `check.h`.
pub const CHECK: &str = include_str!("../files/check.h");

/// The programs and libraries, for the menu beside Run.
fn project(wish: &Wish, names: &Names, files: &[(String, String)]) -> Option<String> {
    let program = |name: &str, main: &str| Program {
        name: name.into(),
        main: main.into(),
        ..Program::default()
    };
    let programs = files.iter().filter_map(|(path, _)| {
        let (folder, file) = path.split_once('/')?;
        match (folder, file.split_once('.')?.0) {
            ("src", "main") => Some(program(&names.target, path)),
            ("examples", "example") => Some(program("example", path)),
            ("tests", "test") => Some(program("tests", path)),
            _ => None,
        }
    });
    let libraries = wish.kind.libraries().iter().filter_map(|id| {
        let library = recipe::find(id)?;
        Some((library.id.clone(), library.version.clone()))
    });
    let programs: Vec<_> = programs.collect();
    let project = Project {
        programs: (!programs.is_empty()).then_some(programs),
        libraries: libraries.collect::<BTreeMap<_, _>>(),
        ..Project::default()
    };
    if project == Project::default() {
        return None;
    }
    Some(serde_json::to_string_pretty(&project).ok()? + "\n")
}

/// What the web IDE wants to know of a library.
fn library(wish: &Wish, names: &Names) -> String {
    let about = json!({
        "name": names.target,
        "version": "0.1.0",
        "description": format!("{}, a library for {}.", wish.name, language(wish)),
    });
    format!("{about:#}\n")
}

fn language(wish: &Wish) -> &'static str {
    if wish.is_cpp() { "C++" } else { "C" }
}

fn readme(wish: &Wish, names: &Names) -> String {
    const HOME: &str = "[Clover Notebook](https://clover-notebook.net)";
    let what = match wish.kind {
        Kind::Program => format!("A program in {}.", language(wish)),
        Kind::Game => format!(
            "A program in {} that draws with [raylib](https://www.raylib.com).",
            language(wish)
        ),
        Kind::App => {
            "An app in C++ with a window made with [Dear ImGui](https://github.com/ocornut/imgui)."
                .into()
        }
        Kind::Library => format!("A library for {}.", language(wish)),
        Kind::Notebook => format!("A notebook in {}.", language(wish)),
    };
    let how = if wish.is_for_cmake() {
        let mut lines =
            "cmake -B build -DCMAKE_BUILD_TYPE=Release\ncmake --build build --config Release\n"
                .to_owned();
        if wish.has_tests {
            lines += "ctest --test-dir build --build-config Release\n";
        }
        format!("With CMake and a compiler:\n\n```sh\n{lines}```\n\nOr open this folder in {HOME}.")
    } else {
        format!("Open this folder in {HOME} and press Run.")
    };
    format!("# {}\n\n{what}\n\n## Build it\n\n{how}\n", names.name)
}

/// Follows other choices for a project that was just made. A file that someone changed
/// in the meantime stays as it is.
pub fn change(folder: &Path, before: &Wish, now: &Wish) -> io::Result<()> {
    let old = files(before);
    for (path, text) in files(now) {
        let was = old.iter().find(|(other, _)| *other == path);
        let Some((_, was)) = was.filter(|(_, was)| *was != text) else {
            continue;
        };
        let path = place(folder, &path);
        if std::fs::read_to_string(&path).is_ok_and(|here| here == *was) {
            clover_workspace::save::write(&path, text.as_bytes())?;
        }
    }
    Ok(())
}

fn place(folder: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(folder.to_owned(), |all, part| all.join(part))
}

/// Writes them into a folder that is new or empty. The answer is the file to open.
pub fn write(folder: &Path, files: &[(String, String)]) -> io::Result<PathBuf> {
    for (path, text) in files {
        let path = place(folder, path);
        std::fs::create_dir_all(path.parent().unwrap_or(folder))?;
        // Nothing of someone else is ever replaced.
        let mut file = std::fs::File::create_new(path)?;
        io::Write::write_all(&mut file, text.as_bytes())?;
    }
    Ok(files
        .first()
        .map_or(folder.to_owned(), |(path, _)| place(folder, path)))
}
