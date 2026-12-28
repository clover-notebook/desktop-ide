//! Keeps CMake files, Makefiles and Meson files right when files or folders move.
//!
//! They can compute names in ways that nobody can follow without running them. So a
//! name only changes when it clearly means the file that moved, and the person hears
//! about the ones that may mean it.

mod words;

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use clover_workspace::files::new_path;

use crate::includes::{Move, relative, tidy, with_slashes};
use words::{Word, words};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    CMake,
    Make,
    Meson,
}

/// What a move means for a build file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Repaired {
    /// Its text with the new names, or `None` if it is fine as it is.
    pub text: Option<String>,
    /// It has a name that may mean what moved, but only a person can tell.
    pub unclear: bool,
}

pub fn is_build_file(path: &Path) -> bool {
    kind(path).is_some()
}

fn kind(path: &Path) -> Option<Kind> {
    let name = path.file_name()?.to_str()?;
    let extension = path.extension().and_then(|extension| extension.to_str());
    Some(match (name, extension) {
        ("CMakeLists.txt", _) | (_, Some("cmake")) => Kind::CMake,
        ("Makefile" | "makefile" | "GNUmakefile", _) | (_, Some("mk")) => Kind::Make,
        ("meson.build", _) => Kind::Meson,
        _ => return None,
    })
}

/// Repairs the names in a build file. `file` is where it is now, `root` the folder of
/// the project, and `files` are the files of the project as they were before the move.
pub fn repair(
    change: &Move,
    root: &Path,
    files: &[PathBuf],
    file: &Path,
    source: &str,
) -> Repaired {
    let (Some(kind), Some(here)) = (kind(file), file.parent()) else {
        return Repaired::default();
    };
    let was = new_path(file, &change.to, &change.from).unwrap_or_else(|| file.to_owned());
    let was_in = was.parent().unwrap_or(root);
    let words = words(kind, source);
    let mut variables: HashMap<&str, Vec<&Word>> = HashMap::new();
    let mut folders = HashSet::new();
    for word in &words {
        if let Some(name) = &word.assigned {
            variables.entry(name).or_default().push(word);
        }
        if let Some(name) = &word.variable
            && (!word.path.is_empty() || word.folder)
        {
            folders.insert(name.as_str());
        }
    }
    let mut places = vec![Place {
        before: was_in.to_owned(),
        after: here.to_owned(),
    }];
    let above = was_in.ancestors().skip(1);
    places.extend(
        above
            .take_while(|folder| folder.starts_with(root))
            .map(|folder| Place {
                before: folder.to_owned(),
                after: new_path(folder, &change.from, &change.to).unwrap_or(folder.to_owned()),
            }),
    );
    let reader = Reader {
        kind,
        change,
        files,
        places,
        variables,
        folders,
    };
    let mut repaired = Repaired::default();
    let (mut text, mut done) = (String::new(), 0);
    for word in &words {
        // Part of a name with spaces that was understood as a whole.
        if word.range.start < done {
            continue;
        }
        match reader.meaning(word) {
            Meaning::Nothing => {}
            Meaning::Same => {
                text.push_str(&source[done..word.range.end]);
                done = word.range.end;
            }
            Meaning::Unclear => repaired.unclear = true,
            Meaning::New(path) => {
                text.push_str(&source[done..word.range.start]);
                text.push_str(&written(kind, word, &source[word.range.clone()], &path));
                done = word.range.end;
            }
        }
    }
    text.push_str(&source[done..]);
    repaired.text = (text != source).then_some(text);
    repaired
}

enum Meaning {
    Nothing,
    Same,
    Unclear,
    New(String),
}

/// A folder where names can start.
#[derive(Clone)]
struct Place {
    before: PathBuf,
    after: PathBuf,
}

struct Reader<'a> {
    kind: Kind,
    change: &'a Move,
    files: &'a [PathBuf],
    /// The folder of the build file, then those around it.
    places: Vec<Place>,
    variables: HashMap<&'a str, Vec<&'a Word>>,
    /// Variables that are used like the name of a folder.
    folders: HashSet<&'a str>,
}

const SOURCES: [&str; 6] = ["c", "cpp", "cc", "cxx", "c++", "C"];

impl Reader<'_> {
    fn meaning(&self, word: &Word) -> Meaning {
        if word.path.is_empty() || word.path.starts_with("//") {
            return Meaning::Nothing;
        }
        let slashes = with_forward(&word.path);
        let path = slashes.as_str();
        if !path.contains(['.', '/']) && !self.names_folder(word) {
            return self.module(word);
        }
        // Without places, the name is in a folder that the build makes.
        let places = self.places_of(word.variable.as_deref(), 0);
        if self.kind == Kind::Make
            && let Some((stem, extension)) = path.rsplit_once('.')
            && matches!(extension, "o" | "obj" | "d")
        {
            return self.object(places.as_deref().unwrap_or_default(), stem, extension, word);
        }
        if let Some(places) = &places {
            for place in places {
                let before = tidy(&place.before.join(path));
                if let Some(now) = self.now(&before) {
                    return self.changed(word, path, "", place, &now);
                }
            }
        }
        if places.as_ref().is_none_or(|places| !places.is_empty())
            && let Some(meaning) = self.found_elsewhere(word, path)
        {
            return meaning;
        }
        // Such as src/*.c, or a file that the build makes.
        for place in places.iter().flatten() {
            for (at, _) in path.rmatch_indices('/') {
                let (folder, rest) = path.split_at(at);
                let named = |part| matches!(part, Component::Normal(_));
                if !Path::new(folder).components().any(named) {
                    continue;
                }
                let before = tidy(&place.before.join(folder));
                if let Some(now) = self.now(&before).filter(|now| now.is_dir()) {
                    return self.changed(word, folder, rest, place, &now);
                }
            }
        }
        Meaning::Nothing
    }

    /// Whether a word without a dot or a slash is the name of a folder. Elsewhere it
    /// is more likely the name of a program.
    fn names_folder(&self, word: &Word) -> bool {
        word.folder
            || word.assigned.as_deref().is_some_and(|name| {
                let small = name.to_lowercase();
                self.folders.contains(name)
                    || ["dir", "path", "inc", "folder"]
                        .iter()
                        .any(|part| small.contains(part))
            })
    }

    /// `include(tools)` in CMake means `tools.cmake` in one of the folders for them.
    fn module(&self, word: &Word) -> Meaning {
        let name = |path: &Path| {
            let cmake = path.extension().is_some_and(|name| name == "cmake");
            cmake.then(|| path.file_stem()?.to_str().map(str::to_owned))?
        };
        let (from, to) = (name(&self.change.from), name(&self.change.to));
        match (from, to) {
            (Some(from), Some(to)) if word.module && from == word.path && from != to => {
                Meaning::New(to)
            }
            _ => Meaning::Nothing,
        }
    }

    /// Where names after this variable start. `None` if that can't be known.
    fn places_of(&self, variable: Option<&str>, depth: usize) -> Option<Vec<Place>> {
        let Some(name) = variable else {
            return Some(self.places.clone());
        };
        match name {
            "CMAKE_CURRENT_SOURCE_DIR" | "CMAKE_CURRENT_LIST_DIR" | "CURDIR" | "PWD" | "srcdir" => {
                return Some(self.places[..1].to_vec());
            }
            "CMAKE_SOURCE_DIR" | "PROJECT_SOURCE_DIR" | "top_srcdir" => {
                return Some(self.places.iter().rev().cloned().collect());
            }
            name if name.ends_with("BINARY_DIR") => return Some(Vec::new()),
            _ => {}
        }
        let [value] = self.variables.get(name)?.as_slice() else {
            return None;
        };
        if depth > 8 {
            return None;
        }
        let places = self.places_of(value.variable.as_deref(), depth + 1)?;
        let folder = with_forward(&value.path);
        Some(
            places
                .iter()
                .filter_map(|place| {
                    let before = tidy(&place.before.join(&folder));
                    let after = self.now(&before).filter(|now| now.is_dir())?;
                    Some(Place { before, after })
                })
                .take(1)
                .collect(),
        )
    }

    /// A file that the build finds in a folder that it names elsewhere.
    fn found_elsewhere(&self, word: &Word, path: &str) -> Option<Meaning> {
        let path = path.strip_prefix("./").unwrap_or(path);
        let matches: Vec<_> = self.ending_in(path).collect();
        let moved = |file: &&PathBuf| self.now(file).is_some_and(|now| now != **file);
        match matches.as_slice() {
            [] => None,
            [file] => {
                let now = self.now(file)?;
                if now == **file {
                    return Some(Meaning::Same);
                }
                let place = self.through(file, path)?;
                Some(if now.starts_with(&place.after) {
                    self.changed(word, path, "", &place, &now)
                } else {
                    Meaning::Unclear
                })
            }
            several => several.iter().any(moved).then_some(Meaning::Unclear),
        }
    }

    /// `list.o` follows `list.c`, wherever the build puts it.
    fn object(&self, places: &[Place], stem: &str, extension: &str, word: &Word) -> Meaning {
        let renamed = |path: String| {
            let stem = path
                .rsplit_once('.')
                .map_or(path.as_str(), |(stem, _)| stem);
            let new = format!("{stem}.{extension}");
            if new == with_forward(&word.path) {
                Meaning::Same
            } else {
                Meaning::New(like(&word.path, new))
            }
        };
        for place in places {
            for source in SOURCES {
                let before = tidy(&place.before.join(format!("{stem}.{source}")));
                let Some(now) = self.now(&before) else {
                    continue;
                };
                if now == before {
                    return Meaning::Same;
                }
                return relative(&place.after, &now).map_or(Meaning::Unclear, renamed);
            }
        }
        // As in build/src/list.o for src/list.c.
        let mut starts = vec![0];
        starts.extend(stem.match_indices('/').map(|(at, _)| at + 1));
        for start in starts {
            let (front, rest) = stem.split_at(start);
            let found: Vec<_> = SOURCES
                .iter()
                .map(|source| format!("{rest}.{source}"))
                .flat_map(|path| self.ending_in(&path).map(move |file| (file, path.clone())))
                .collect();
            let [(file, path)] = found.as_slice() else {
                let moved = |file: &Path| self.now(file).is_some_and(|now| now != file);
                if found.iter().any(|(file, _)| moved(file)) {
                    return Meaning::Unclear;
                }
                continue;
            };
            let Some(now) = self.now(file).filter(|now| now != *file) else {
                return Meaning::Same;
            };
            // Only a name with folders says how the build orders its objects.
            let inside = if rest.contains('/') {
                self.through(file, path)
                    .and_then(|place| Some(with_slashes(now.strip_prefix(place.after).ok()?)))
            } else {
                now.file_name().map(|name| name.to_string_lossy().into())
            };
            if let Some(inside) = inside {
                return renamed(format!("{front}{inside}"));
            }
        }
        Meaning::Nothing
    }

    fn ending_in(&self, path: &str) -> impl Iterator<Item = &PathBuf> + use<'_> {
        let path = PathBuf::from(path);
        self.files.iter().filter(move |file| file.ends_with(&path))
    }

    /// The folder from which this path leads to the file.
    fn through(&self, file: &Path, path: &str) -> Option<Place> {
        let before = file.ancestors().nth(Path::new(path).components().count())?;
        Some(Place {
            before: before.to_owned(),
            after: new_path(before, &self.change.from, &self.change.to)
                .unwrap_or_else(|| before.to_owned()),
        })
    }

    /// Where something is now that was here before the move. `None` if nothing was.
    fn now(&self, before: &Path) -> Option<PathBuf> {
        let Move { from, to, .. } = self.change;
        match new_path(before, from, to) {
            Some(now) => now.exists().then_some(now),
            None => (!before.starts_with(to) && before.exists()).then(|| before.to_owned()),
        }
    }

    fn changed(&self, word: &Word, path: &str, rest: &str, place: &Place, now: &Path) -> Meaning {
        if tidy(&place.after.join(path)) == now {
            return Meaning::Same;
        }
        let new = if Path::new(path).is_absolute() {
            Some(with_forward(&now.to_string_lossy()))
        } else {
            relative(&place.after, now)
        };
        let Some(mut new) = new else {
            return Meaning::Unclear;
        };
        if new.is_empty() {
            new.push('.');
        } else if path.starts_with("./") && !new.starts_with('.') {
            new.insert_str(0, "./");
        }
        if path.ends_with('/') {
            new.push('/');
        }
        Meaning::New(like(&word.path, new + rest))
    }
}

fn with_forward(path: &str) -> String {
    path.replace('\\', "/")
}

/// The new path with the slashes that the old one had.
fn like(old: &str, new: String) -> String {
    if old.contains('\\') && !old.contains('/') {
        new.replace('/', "\\")
    } else {
        new
    }
}

/// The word with its new path, so that the build reads it as one word.
fn written(kind: Kind, word: &Word, old: &str, path: &str) -> String {
    let start = &old[..word.path_at];
    let escaped = |special: &str, before: &str| {
        let mut text = String::new();
        for char in path.chars() {
            if special.contains(char) {
                text.push_str(before);
            }
            text.push(char);
        }
        text
    };
    match (kind, word.quoted) {
        (Kind::CMake, false) if path.contains([' ', ';', '(', ')', '#', '"']) => {
            format!("\"{start}{}\"", escaped("\"$", "\\"))
        }
        (Kind::CMake, _) => start.to_owned() + &escaped("\"$", "\\"),
        (Kind::Make, false) => start.to_owned() + &escaped(" #", "\\").replace('$', "$$"),
        (Kind::Make, true) => start.to_owned() + &path.replace('$', "$$"),
        (Kind::Meson, _) => start.to_owned() + &escaped("'", "\\"),
    }
}

#[cfg(test)]
mod tests;
