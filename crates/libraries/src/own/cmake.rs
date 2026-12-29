//! An own library in a project that CMake builds. The files of one that the app copied are
//! nowhere else, so they go into the project. A folder of the person stays where it is.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{Own, OwnShelf, place, short, slug};
use crate::cmake::{Part, argument, write_part};
use crate::recipe;

/// Where the copied files go, beside the root file. Editors know that such a folder has
/// the code of others.
pub const COPIES: &str = "vendor";
const MARK: &str = "# Its files, as they were copied: ";

/// One library that a project gets.
#[derive(Clone, Debug)]
pub struct Piece {
    pub id: String,
    pub name: String,
    /// The file for CMake.
    pub text: String,
    /// The library whose files have to be copied.
    pub copied: Option<Own>,
}

/// The name of the target. No library of the catalog has it.
pub fn id(name: &str) -> String {
    let is_plain = |sign: char| sign.is_ascii_alphanumeric() || "-_".contains(sign);
    let lower = name.to_lowercase();
    let starts_well = lower.starts_with(|sign: char| sign.is_ascii_alphabetic());
    if !lower.chars().all(is_plain) || !starts_well {
        return format!("lib-{}", slug(name));
    }
    match recipe::find(&lower) {
        Some(_) => format!("{lower}-own"),
        None => lower,
    }
}

/// The library and the own ones that it needs, those first, and what it needs of the
/// catalog. `None` if the files of the library itself are wrong.
pub fn pieces(
    own: &Own,
    all: &[Own],
    shelf: &OwnShelf,
    project: &Path,
) -> io::Result<Option<(Vec<Piece>, Vec<String>)>> {
    let mut found = Found::default();
    found.add(own, all, shelf, project)?;
    let is_there = found.pieces.iter().any(|it| it.name == own.entry.name);
    Ok(is_there.then_some((found.pieces, found.recipes)))
}

#[derive(Default)]
struct Found {
    pieces: Vec<Piece>,
    recipes: Vec<String>,
    /// Two can need each other.
    tried: Vec<String>,
}

impl Found {
    fn add(&mut self, own: &Own, all: &[Own], shelf: &OwnShelf, project: &Path) -> io::Result<()> {
        let Ok(library) = &own.state else {
            return Ok(());
        };
        self.tried.push(own.entry.name.clone());
        let mut needs = Vec::new();
        for name in &library.outside {
            let is_other = |it: &&Own| it.entry.name != own.entry.name && it.header(name).is_some();
            let needed = if let Some(other) = all.iter().find(is_other) {
                if !self.tried.contains(&other.entry.name) {
                    self.add(other, all, shelf, project)?;
                }
                // Not one that is still being written, because it needs this one.
                let is_written = self.pieces.iter().any(|it| it.name == other.entry.name);
                is_written.then(|| id(&other.entry.name))
            } else {
                recipe::with_header(name).map(|recipe| {
                    if !self.recipes.contains(&recipe.id) {
                        self.recipes.push(recipe.id.clone());
                    }
                    recipe.id.clone()
                })
            };
            if let Some(needed) = needed
                && !needs.contains(&needed)
            {
                needs.push(needed);
            }
        }
        let id = id(&own.entry.name);
        let is_copied = own.is_copy(shelf);
        let start = match is_copied {
            true => copied(&id, &mark_of(&own.root())?),
            false => elsewhere(&id, &own.entry.name, &own.root(), project),
        };
        let facts = [Some(own.entry.name.clone()), library.version.clone()];
        let title = facts.into_iter().flatten().collect::<Vec<_>>().join(" ");
        let text = write_part(&Part {
            id: &id,
            title: &title.replace(char::is_control, " "),
            needs: &needs,
            build: &library.build,
            start: &start,
            source: None,
        });
        self.pieces.push(Piece {
            id,
            name: own.entry.name.clone(),
            text,
            copied: is_copied.then(|| own.clone()),
        });
        Ok(())
    }
}

fn copied(id: &str, mark: &str) -> String {
    format!(
        "{MARK}{mark}\n\
         get_filename_component({id}_SOURCE_DIR ${{CMAKE_CURRENT_LIST_DIR}}/../{COPIES}/{id} ABSOLUTE)\n\n"
    )
}

fn elsewhere(id: &str, name: &str, root: &Path, project: &Path) -> String {
    let name = argument(&format!("{name} isn't in "), false);
    let name = name.trim_matches('"');
    // Two folders beside each other are often moved or shared together.
    let place = match beside(root, project) {
        Some(path) => {
            let path = argument(&format!("${{CMAKE_CURRENT_LIST_DIR}}/../{path}"), true);
            format!("    get_filename_component({id}_FOLDER {path} ABSOLUTE)\n")
        }
        None => {
            let path = argument(&root.to_string_lossy().replace('\\', "/"), false);
            format!("    set({id}_FOLDER {path})\n")
        }
    };
    format!(
        "# Another computer can have its folder somewhere else: cmake -D {id}_FOLDER=...\n\
         if(NOT DEFINED {id}_FOLDER)\n{place}endif()\n\
         if(NOT IS_DIRECTORY \"${{{id}_FOLDER}}\")\n    \
         message(FATAL_ERROR \"{name}${{{id}_FOLDER}}. Say where it is with -D {id}_FOLDER=...\")\n\
         endif()\n\
         set({id}_SOURCE_DIR \"${{{id}_FOLDER}}\")\n\n"
    )
}

/// The way from a project to a folder in it or beside it.
fn beside(folder: &Path, project: &Path) -> Option<String> {
    let words = |path: &Path| {
        let parts = path.components().map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        });
        Some(parts.collect::<Option<Vec<_>>>()?.join("/"))
    };
    if let Ok(inner) = folder.strip_prefix(project) {
        return words(inner);
    }
    // Not from the first folder of a disk, where everything is beside everything.
    let parent = project.parent().filter(|it| it.parent().is_some())?;
    Some(format!("../{}", words(folder.strip_prefix(parent).ok()?)?))
}

/// Changes when one of the files does that belong to a library.
fn mark_of(folder: &Path) -> io::Result<String> {
    let mut mark = Sha256::new();
    for file in place::list(folder)? {
        mark.update(file.name.as_bytes());
        mark.update([0]);
        mark.update(Sha256::digest(fs::read(&file.path)?));
    }
    Ok(short(mark))
}

fn copies_of(project: &Path, id: &str) -> PathBuf {
    project.join(COPIES).join(id)
}

/// Whether nobody changed the copied files since `text` was written for them. A project
/// without them has nothing that could get lost.
pub fn is_untouched(project: &Path, id: &str, text: &str) -> bool {
    let folder = copies_of(project, id);
    if !folder.exists() {
        return true;
    }
    let mark = text.lines().find_map(|line| line.strip_prefix(MARK));
    mark.is_some_and(|mark| mark_of(&folder).is_ok_and(|now| now == mark))
}

/// Puts the files of a library into a project, in place of older ones.
pub fn copy(own: &Own, project: &Path) -> io::Result<()> {
    let root = own.root();
    let mut files = BTreeMap::new();
    for file in place::list(&root)? {
        files.insert(file.name, fs::read(&file.path)?);
    }
    place::put(&files, &copies_of(project, &id(&own.entry.name)))
}

/// Deletes them. Ask `is_untouched` before.
pub fn delete(project: &Path, id: &str) -> io::Result<()> {
    let folder = copies_of(project, id);
    if folder.is_dir() {
        fs::remove_dir_all(&folder)?;
        // Only if nothing else is in it.
        let _ = fs::remove_dir(project.join(COPIES));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_every_library_a_name_of_its_own() {
        assert_eq!(id("greet"), "greet");
        assert_eq!(id("My_Vec"), "my_vec");
        assert_eq!(id("fmt"), "fmt-own");
        assert!(id("vec 2").starts_with("lib-vec-2-"));
        assert_ne!(id("été"), id("eté"));
    }

    #[test]
    fn finds_the_way_to_a_folder() {
        let way = |folder: &str| beside(Path::new(folder), Path::new("/home/me/app"));
        assert_eq!(way("/home/me/app/libs/vec").as_deref(), Some("libs/vec"));
        assert_eq!(way("/home/me/vec").as_deref(), Some("../vec"));
        assert_eq!(way("/opt/vec"), None);
        assert_eq!(beside(Path::new("/opt/vec"), Path::new("/app")), None);
    }
}
