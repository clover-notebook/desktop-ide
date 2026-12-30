//! Libraries in projects that CMake builds. CMake doesn't know `clover-project.json`, so
//! the library goes into the files of the project itself. Then everyone can build it, also
//! without this app.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clover_cmake::{FILE_NAME, uses};
use clover_libraries::own::{Own, OwnShelf, cmake as own_cmake};
use clover_libraries::recipe::{self, Recipe};
use clover_libraries::{check, cmake};
use clover_words::t;
use clover_workspace::save;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use super::libraries::NO_COMPILER;
use super::new_code::{read, targets};
use super::run::{Goal, Target};
use crate::ask::{failed, tell};
use crate::builder::System;

/// What the files start with, after the name of the library. Others belong to a person.
const OURS: &str = "# Written by Clover Notebook.";

/// A library that a project can get.
#[derive(Clone)]
pub(super) enum Library {
    Known(&'static Recipe),
    /// One of the person, with all others that it can need.
    Own(Box<Own>, Vec<Own>, OwnShelf),
}

/// A file for `cmake/`.
struct Piece {
    id: String,
    text: String,
    /// The library whose own files the project gets too.
    copied: Option<Own>,
}

impl Library {
    pub(super) fn id(&self) -> String {
        match self {
            Self::Known(recipe) => recipe.id.clone(),
            Self::Own(own, ..) => own_cmake::id(&own.entry.name),
        }
    }

    pub(super) fn name(&self) -> &str {
        match self {
            Self::Known(recipe) => &recipe.name,
            Self::Own(own, ..) => &own.entry.name,
        }
    }

    fn include_line(&self) -> Option<String> {
        match self {
            Self::Known(recipe) => Some(recipe.include_line().to_owned()),
            Self::Own(own, ..) => own.include_line(),
        }
    }

    fn is_cpp(&self) -> bool {
        match self {
            Self::Known(recipe) => recipe.is_cpp(),
            Self::Own(own, ..) => own.state.as_ref().is_ok_and(|library| library.is_cpp),
        }
    }

    /// What the project needs for it, and which libraries of the catalog are among that.
    fn pieces(&self, project: &Path) -> Result<(Vec<Piece>, Vec<&'static Recipe>), String> {
        let known = |recipes: Vec<&'static Recipe>| {
            let mut pieces: Vec<Piece> = Vec::new();
            for (name, text) in recipes.iter().flat_map(|recipe| cmake::files(recipe)) {
                let id = name.trim_end_matches(".cmake").to_owned();
                if pieces.iter().all(|piece| piece.id != id) {
                    let copied = None;
                    pieces.push(Piece { id, text, copied });
                }
            }
            pieces
        };
        match self {
            Self::Known(recipe) => Ok((known(vec![recipe]), recipe::with_needs(&[&recipe.id]))),
            Self::Own(own, all, shelf) => {
                let found = own_cmake::pieces(own, all, shelf, project);
                let found = found.map_err(|error| error.to_string())?;
                let (own, needed) = found.ok_or_else(|| t("It can't be built").to_owned())?;
                let needed: Vec<&str> = needed.iter().map(String::as_str).collect();
                let recipes = recipe::with_needs(&needed);
                let mut pieces = known(recipes.clone());
                pieces.extend(own.into_iter().map(|piece| Piece {
                    id: piece.id,
                    text: piece.text,
                    copied: piece.copied,
                }));
                Ok((pieces, recipes))
            }
        }
    }
}

/// The libraries of a project with their versions, for the page of libraries. Those of
/// the person have none.
pub(super) fn used(folder: &Path) -> BTreeMap<String, String> {
    let root = read(&folder.join(FILE_NAME)).unwrap_or_default();
    let known = uses::used(&root).into_iter();
    let known = known.filter_map(|id| {
        let text = read(&place(folder, &id)).unwrap_or_default();
        let Some(library) = recipe::find(&id) else {
            return is_ours(&text).then(|| (id, String::new()));
        };
        let first = text.lines().next().unwrap_or_default();
        let version = first
            .strip_prefix(&format!("# {} ", library.name))
            .and_then(|rest| rest.split_once(','))
            .map_or(library.version.as_str(), |(version, _)| version);
        Some((id, version.to_owned()))
    });
    known.collect()
}

fn place(folder: &Path, id: &str) -> PathBuf {
    folder.join(uses::FOLDER).join(cmake::file_name(id))
}

fn is_ours(text: &str) -> bool {
    text.lines()
        .nth(1)
        .is_some_and(|line| line.starts_with(OURS))
}

/// Writes the files of a library and of those that it needs.
fn write_files(folder: &Path, pieces: &[Piece]) -> Result<(), String> {
    let name = |id: &str| format!("{}/{}", uses::FOLDER, cmake::file_name(id));
    for piece in pieces {
        let path = place(folder, &piece.id);
        let before = read(&path).unwrap_or_default();
        if path.exists() && !is_ours(&before) {
            return Err(t!(
                "The project has a file {name} of its own already.",
                name = name(&piece.id)
            ));
        }
        let is_untouched = |text: &str| own_cmake::is_untouched(folder, &piece.id, text);
        if piece.copied.is_some() && !is_untouched(&before) && !is_untouched(&piece.text) {
            return Err(t!(
                "The files in {folder} were changed in this project, so they stay as they are. To get new ones, rename or delete that folder first.",
                folder = format!("{}/{}", own_cmake::COPIES, piece.id)
            ));
        }
    }
    std::fs::create_dir_all(folder.join(uses::FOLDER)).map_err(|error| {
        t!(
            "The folder {uses} can't be made: {error}",
            uses = uses::FOLDER,
            error
        )
    })?;
    for piece in pieces {
        let failed = |name: String, error: std::io::Error| {
            t!("{name} can't be written: {error}", name, error)
        };
        if let Some(own) = &piece.copied {
            own_cmake::copy(own, folder)
                .map_err(|error| failed(format!("{}/{}", own_cmake::COPIES, piece.id), error))?;
        }
        let path = place(folder, &piece.id);
        if read(&path).as_ref() != Some(&piece.text) {
            save::write(&path, piece.text.as_bytes())
                .map_err(|error| failed(name(&piece.id), error))?;
        }
    }
    Ok(())
}

/// Libraries and what they need, as their files in the project say.
fn with_needs(folder: &Path, ids: Vec<String>) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut open = ids;
    while let Some(id) = open.pop() {
        if found.contains(&id) {
            continue;
        }
        let text = read(&place(folder, &id)).unwrap_or_default();
        if is_ours(&text) {
            let needed = text.lines().filter_map(|line| {
                let name = line.strip_prefix("include(${CMAKE_CURRENT_LIST_DIR}/")?;
                name.strip_suffix(".cmake)").map(str::to_owned)
            });
            open.extend(needed);
        }
        found.push(id);
    }
    found
}

/// Deletes the files that no library of the project needs anymore.
fn delete_files(folder: &Path, id: &str) {
    let root = read(&folder.join(FILE_NAME)).unwrap_or_default();
    let still = with_needs(folder, uses::used(&root));
    for old in with_needs(folder, vec![id.to_owned()]) {
        let path = place(folder, &old);
        let Some(text) = read(&path).filter(|text| is_ours(text)) else {
            continue;
        };
        if still.contains(&old) {
            continue;
        }
        // Everything here can be written again at any time, but not what someone changed.
        let has_copy = text.contains(&format!("/../{}/{old} ", own_cmake::COPIES));
        if has_copy && own_cmake::is_untouched(folder, &old, &text) {
            let _ = own_cmake::delete(folder, &old);
        }
        let _ = std::fs::remove_file(path);
    }
    // Only if nothing else is in it.
    let _ = std::fs::remove_dir(folder.join(uses::FOLDER));
}

impl Workbench {
    /// What CMake builds from this file, if it does.
    pub(super) fn cmake_target_of(&self, file: &Path, cx: &App) -> Option<String> {
        let builder = self.builder.read(cx);
        if builder.system() != Some(System::CMake) {
            return None;
        }
        let target = builder.configuration()?.target_of(file)?;
        target.is_own.then(|| target.name.clone())
    }

    pub(super) fn is_cmake_project(&self, cx: &App) -> bool {
        let builder = self.builder.read(cx);
        builder.system() == Some(System::CMake) && builder.model().is_some()
    }

    /// The program or library that someone works on.
    fn cmake_target_in_front(&self, cx: &App) -> Option<String> {
        let last = self.last_document.as_ref().and_then(WeakEntity::upgrade);
        let path = last.map(|document| document.read(cx).path.clone());
        let of_file = path.and_then(|path| self.cmake_target_of(&path, cx));
        let chosen = || self.chosen_target(cx)?.built_as;
        of_file.or_else(chosen).or_else(|| {
            let builder = self.builder.read(cx);
            self.likely_program(builder.configuration()?)
        })
    }

    /// `target` is what needs the library, or nothing for what someone works on.
    pub(super) fn add_cmake_library(
        &mut self,
        library: Library,
        target: Option<String>,
        then: Option<(Target, Goal)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let Some(compiler) = self.compiler(cx).cloned() else {
            return failed(t(NO_COMPILER), window, cx);
        };
        let Some(target) = target.or_else(|| self.cmake_target_in_front(cx)) else {
            let words = t!(
                "This project has several programs. Open a file of the one that needs {name}, then add it again.",
                name = library.name()
            );
            return tell(words, window, cx);
        };
        let files = self.files.clone();
        let place = folder.clone();
        let is_for_run = then.is_some();
        let id = library.id();
        let wanted = library.clone();
        let work = cx.background_executor().spawn(async move {
            let library = wanted;
            let (pieces, recipes) = library.pieces(&place)?;
            // Before CMake says the same in many more words.
            for needed in recipes {
                check(needed, &compiler).map_err(|problem| problem.to_string())?;
            }
            let targets = targets(&place, &files);
            let is_taken = |piece: &Piece| {
                let mut same = targets.iter().filter(|target| target.name == piece.id);
                recipe::find(&piece.id).is_none()
                    && same.any(|it| !read(&it.file).is_some_and(|text| is_ours(&text)))
            };
            if let Some(piece) = pieces.iter().find(|piece| is_taken(piece)) {
                return Err(t!(
                    "This project builds something with the name {name} already.",
                    name = piece.id
                ));
            }
            let file = targets.into_iter().find(|it| it.name == target);
            let root = place.join(FILE_NAME);
            let file = file.map(|target| target.file);
            let is_clear = |file: &PathBuf| {
                let linked = read(file).and_then(|text| uses::link(&text, &target, &id));
                let root = read(&root).and_then(|text| uses::include(&text, &id));
                linked.is_some() && root.is_some()
            };
            let Some(file) = file.filter(is_clear) else {
                write_files(&place, &pieces)?;
                return Err(t!("It isn't clear where this project makes {target}, so the last step is yours. The file {folder}/{file} is ready. Write these two lines in your CMakeLists.txt, the first before {target} is made and the second after it:\n\ninclude({folder}/{file})\ntarget_link_libraries({target} PRIVATE {id})", target, folder = uses::FOLDER, file = cmake::file_name(&id), id));
            };
            let has = |path, line: &dyn Fn(&str) -> Option<String>| {
                read(path).is_some_and(|text| line(&text).as_ref() == Some(&text))
            };
            let is_there = has(&root, &|text| uses::include(text, &id))
                && has(&file, &|text| uses::link(text, &target, &id));
            if is_there && is_for_run {
                // Adding it again would only fail again.
                return Err(t!("{target} uses {name} already, but the compiler doesn't find this header in it. The library may have another name for it now.", target, name = library.name()));
            }
            write_files(&place, &pieces)?;
            Ok((root, file, target, id))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Another folder can be open by now.
                if this.folder.as_ref() != Some(&folder) {
                    return;
                }
                let (root, file, target, id) = match result {
                    Ok(places) => places,
                    Err(problem) => return failed(problem, window, cx),
                };
                let new = |path: &Path, source: &str| {
                    let mut text = source.to_owned();
                    if path == root {
                        text = uses::include(&text, &id)?;
                    }
                    if path == file {
                        text = uses::link(&text, &target, &id)?;
                    }
                    (text != source).then_some(text)
                };
                let mut paths = vec![root.clone(), file.clone()];
                paths.dedup();
                let failures = this.change_files(&paths, new, window, cx);
                if let Some(problem) = failures.into_iter().next() {
                    return failed(problem, window, cx);
                }
                this.files_changed(window, cx);
                match then {
                    Some((_, Goal::Test)) => this.run_failed_tests(window, cx),
                    Some((target, goal)) => this.run_target(target, goal, window, cx),
                    None => {
                        if let Some(line) = library.include_line() {
                            let (name, is_cpp) = (library.name(), library.is_cpp());
                            this.include_library(name, &line, is_cpp, window, cx);
                        }
                        this.read_project(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn remove_cmake_library(
        &mut self,
        id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let is_cmake = |path: &&PathBuf| path.file_name().is_some_and(|name| name == FILE_NAME);
        let files: Vec<_> = self.files.iter().filter(is_cmake).cloned().collect();
        let new = |_: &Path, source: &str| {
            let text = uses::without(source, &id);
            (text != source).then_some(text)
        };
        let failures = self.change_files(&files, new, window, cx);
        if let Some(problem) = failures.into_iter().next() {
            return failed(problem, window, cx);
        }
        let saved = self.save_all(cx);
        cx.spawn_in(window, async move |this, cx| {
            if !saved.await {
                return;
            }
            delete_files(&folder, &id);
            let _ = this.update_in(cx, |this, window, cx| {
                this.files_changed(window, cx);
                this.read_project(window, cx);
                tell(
                    t!("The project doesn't use {name} anymore.", name),
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn keeps_the_files_of_a_project_in_order() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let root = |text: &str| std::fs::write(folder.join(FILE_NAME), text).unwrap();
        let exists = |id: &str| place(folder, id).is_file();
        let [imgui, glfw] = ["imgui", "glfw"].map(|id| recipe::find(id).unwrap());

        let write = |recipe: &'static Recipe| {
            let (pieces, _) = Library::Known(recipe).pieces(folder).unwrap();
            write_files(folder, &pieces)
        };

        write(imgui).unwrap();
        assert!(exists("imgui") && exists("glfw"));
        root("project(a)\ninclude(cmake/imgui.cmake)\n");
        let versions = used(folder);
        assert_eq!(versions["imgui"], imgui.version);
        assert_eq!(versions.len(), 1);

        // Another library still needs one of them.
        root("project(a)\ninclude(cmake/glfw.cmake)\n");
        delete_files(folder, &imgui.id);
        assert!(!exists("imgui") && exists("glfw"));

        // What a person wrote stays.
        std::fs::write(place(folder, "glfw"), "find_package(glfw3)\n").unwrap();
        assert!(write(imgui).unwrap_err().contains("cmake/glfw.cmake"));
        root("project(a)\n");
        delete_files(folder, &glfw.id);
        assert!(exists("glfw") && !exists("imgui"));
    }
}
