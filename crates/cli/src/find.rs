//! Finds out which program someone means.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use clover_build::places;
use clover_build::system::System;
use clover_cmake::model::{Configuration, Kind};
use clover_ides::Ide;
use clover_project::Project;
use clover_toolchain::{language, outline, parallel};
use clover_words::t;
use clover_workspace::files;

/// As many as the window takes.
const MOST_FILES: usize = 100_000;

/// The folder that a word is about, and what is left of the word.
#[derive(Debug, PartialEq, Eq)]
pub struct Place {
    pub folder: PathBuf,
    pub named: Option<Named>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Named {
    File(PathBuf),
    Program(String),
}

impl Place {
    /// A folder with tests needs the code around it, also where no file says that this
    /// is a project.
    pub fn of_tests(self, here: &Path) -> Self {
        let is_inside = self.named.is_none() && self.folder != here;
        match self.folder.strip_prefix(here).ok().filter(|_| is_inside) {
            Some(inner) if project_around(&self.folder).is_none() => Self {
                named: Some(Named::Program(inner.to_string_lossy().into_owned())),
                folder: here.to_owned(),
            },
            _ => self,
        }
    }
}

/// `here` is the folder of the terminal.
pub fn place(what: Option<&OsStr>, here: &Path) -> Place {
    let Some(what) = what else {
        return Place {
            folder: project_around(here).unwrap_or(here.to_owned()),
            named: None,
        };
    };
    let path = plain(&here.join(what));
    // Programs often have the name of the folder with their files, and win in a project.
    let around = project_around(&path);
    if path.is_dir() && around.as_ref().is_none_or(|around| *around == path) {
        return Place {
            folder: path,
            named: None,
        };
    }
    if path.is_file() {
        let own = path.parent().unwrap_or(here);
        let around = project_around(own);
        let around = around.or_else(|| path.starts_with(here).then(|| here.to_owned()));
        return Place {
            folder: around.unwrap_or(own.to_owned()),
            named: Some(Named::File(path)),
        };
    }
    Place {
        folder: project_around(here).unwrap_or(here.to_owned()),
        named: Some(Named::Program(what.to_string_lossy().into_owned())),
    }
}

/// Without `.` and `..`, because everything else compares places by their names.
pub fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    plain
}

/// The nearest folder with a project file. CMake has such files in inner folders too, so
/// of these the outermost in a row counts.
fn project_around(folder: &Path) -> Option<PathBuf> {
    let mut found = None;
    // A file that lies around in someone's own folder isn't about everything in it.
    let home = places::home();
    for folder in folder.ancestors().take_while(|folder| **folder != home) {
        if folder.join(clover_project::FILE_NAME).is_file() {
            return Some(folder.to_owned());
        }
        let is_project = clover_cmake::is_project(folder)
            || clover_meson::is_project(folder)
            || clover_make::is_project(folder)
            || Ide::of(folder).is_some();
        if is_project {
            found = Some(folder.to_owned());
        } else if found.is_some() {
            break;
        }
    }
    found
}

/// A program that the app builds itself.
#[derive(Debug, PartialEq, Eq)]
pub struct Own {
    pub main: PathBuf,
    /// Its name in the project file.
    pub program: Option<String>,
}

/// Which of the project's programs is meant, or a sentence that helps to choose.
pub fn own(place: &Place, project: &Project, files: &[PathBuf]) -> Result<Own, String> {
    let folder = &place.folder;
    let of = |program: &clover_project::Program| Own {
        main: clover_project::inside(folder, &program.main),
        program: Some(program.name.clone()),
    };
    match &place.named {
        Some(Named::File(path)) => {
            return Ok(Own {
                program: project.program_of(folder, path).map(|it| it.name.clone()),
                main: path.clone(),
            });
        }
        Some(Named::Program(name)) => {
            return project.program(name).map(of).ok_or_else(|| {
                t!(
                    "There is no file and no program called “{name}” in {folder}.",
                    name,
                    folder = folder.display()
                )
            });
        }
        None => {}
    }
    let known: Vec<_> = project.programs.iter().flatten().collect();
    if let [only] = known[..] {
        return Ok(of(only));
    }
    if !known.is_empty() {
        return Err(choose(known.iter().map(|it| it.name.clone()).collect()));
    }
    let mut with_main = with_main(files);
    match with_main.len() {
        0 => Err(t!(
            "No file in {folder} has a function main.",
            folder = folder.display()
        )),
        1 => Ok(Own {
            main: with_main.remove(0),
            program: None,
        }),
        _ => Err(choose(shown(&with_main, folder))),
    }
}

fn with_main(files: &[PathBuf]) -> Vec<PathBuf> {
    let main = HashSet::from(["main"]);
    let has_main = parallel::map(files, |path| {
        let text = language::of_source(path).and_then(|_| fs::read(path).ok());
        text.is_some_and(|text| outline::has_outer_word(&String::from_utf8_lossy(&text), &main))
    });
    let files = files.iter().zip(has_main);
    files
        .filter(|(_, has_main)| *has_main)
        .map(|(file, _)| file.clone())
        .collect()
}

fn shown(files: &[PathBuf], folder: &Path) -> Vec<String> {
    let short = |path: &PathBuf| {
        let short = path.strip_prefix(folder).unwrap_or(path);
        short.to_string_lossy().into_owned()
    };
    files.iter().map(short).collect()
}

fn choose(mut names: Vec<String>) -> String {
    names.sort_by(|a, b| files::natural_order(a, b));
    let mut words = t("There is more than one program here. Name one of these:").to_owned();
    for name in names {
        words.push_str("\n  ");
        words.push_str(&name);
    }
    words
}

/// The names of all programs, for a list.
pub fn own_names(place: &Place, project: &Project, files: &[PathBuf]) -> Vec<String> {
    let known = project.programs.iter().flatten();
    let known: Vec<String> = known.map(|it| it.name.clone()).collect();
    match known.is_empty() {
        true => shown(&with_main(files), &place.folder),
        false => known,
    }
}

/// The same for a project of CMake, Meson, Make or another IDE. Nothing if the file belongs to none of
/// its programs, so that the app builds it by itself.
pub fn of_tool(
    place: &Place,
    project: &Project,
    built: &Configuration,
    system: System,
    must_run: bool,
) -> Result<Option<String>, String> {
    let programs = || {
        built
            .programs()
            .map(|it| it.name.clone())
            .collect::<Vec<_>>()
    };
    let can_be = |kind: Kind| kind == Kind::Program || !must_run;
    match &place.named {
        Some(Named::File(path)) => {
            let target = built.target_of(path).filter(|it| can_be(it.kind));
            Ok(target.map(|target| target.name.clone()))
        }
        Some(Named::Program(name)) => {
            let own = project.program(name);
            if own.is_some_and(|program| program.target.is_empty()) {
                return Ok(None);
            }
            let name = own.map_or(name, |program| &program.target);
            match built.target(name).filter(|it| can_be(it.kind)) {
                Some(target) => Ok(Some(target.name.clone())),
                None => Err(t!(
                    "{system} doesn't build a program “{name}” in this project.",
                    system = system.name(),
                    name
                )),
            }
        }
        None if !must_run => Ok(Some(clover_build::system::ALL.to_owned())),
        None => match &mut programs()[..] {
            [] => Err(t("This project has no program to run.").to_owned()),
            [only] => Ok(Some(std::mem::take(only))),
            all => Err(choose(all.to_vec())),
        },
    }
}

pub fn files_of(folder: &Path) -> Vec<PathBuf> {
    files::all(folder, MOST_FILES)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn finds_the_project_around_a_file() {
        let root = tempfile::tempdir().unwrap();
        let at = |inner: &str| root.path().join(inner);
        write(&at("a é/clover-project.json"), "{}");
        write(&at("a é/src/main.c"), "int main(void) {}");
        write(&at("b/CMakeLists.txt"), "");
        write(&at("b/app/CMakeLists.txt"), "");
        write(&at("b/app/main.c"), "int main(void) {}");
        write(&at("c/one.c"), "int main(void) {}");
        let find = |what: &str, here: &str| place(Some(what.as_ref()), &at(here));
        let of_a = find("src/main.c", "a é");
        assert_eq!(of_a.folder, at("a é"));
        assert_eq!(find("../src/main.c", "a é/src"), of_a);
        assert_eq!(find("main.c", "b/app").folder, at("b"));
        assert_eq!(find("c/one.c", "").folder, at(""));
        assert_eq!(find("a é", "").named, None);
        assert_eq!(find("app", "b").named, Some(Named::Program("app".into())));
        assert_eq!(place(None, &at("b/app")).folder, at("b"));
    }

    #[test]
    fn finds_the_only_program_or_says_which_there_are() {
        let root = tempfile::tempdir().unwrap();
        let at = |inner: &str| root.path().join(inner);
        write(&at("one.c"), "int main(void) { return 0; }");
        write(&at("other.c"), "int f(void) { return 0; } // main");
        let here = place(None, root.path());
        let find = |project: &Project| own(&here, project, &files_of(root.path()));
        assert_eq!(find(&Project::default()).unwrap().main, at("one.c"));
        write(&at("two.cpp"), "int main() {}");
        let words = find(&Project::default()).unwrap_err();
        assert!(words.ends_with("\n  one.c\n  two.cpp"), "{words}");
        write(
            &at("clover-project.json"),
            r#"{"programs": [{"name": "second", "main": "two.cpp"}]}"#,
        );
        let project = clover_project::load(root.path()).unwrap();
        let second = find(&project).unwrap();
        assert_eq!(second.program.as_deref(), Some("second"));
        assert_eq!(second.main, at("two.cpp"));
    }
}
