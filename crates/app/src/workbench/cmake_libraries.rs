//! Libraries in projects that CMake builds. CMake doesn't know `clover-project.json`, so
//! the library goes into the files of the project itself. Then everyone can build it, also
//! without this app.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clover_cmake::{FILE_NAME, uses};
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

/// The libraries of a project with their versions, for the page of libraries.
pub(super) fn used(folder: &Path) -> BTreeMap<String, String> {
    let root = read(&folder.join(FILE_NAME)).unwrap_or_default();
    let known = uses::used(&root).into_iter();
    let known = known.filter_map(|id| recipe::find(&id));
    known
        .map(|library| {
            let text = read(&place(folder, &library.id)).unwrap_or_default();
            let first = text.lines().next().unwrap_or_default();
            let version = first
                .strip_prefix(&format!("# {} ", library.name))
                .and_then(|rest| rest.split_once(','))
                .map_or(library.version.as_str(), |(version, _)| version);
            (library.id.clone(), version.to_owned())
        })
        .collect()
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
fn write_files(folder: &Path, library: &'static Recipe) -> Result<(), String> {
    let files = cmake::files(library);
    let name = |name: &str| format!("{}/{name}", uses::FOLDER);
    for (file, _) in &files {
        let path = folder.join(uses::FOLDER).join(file);
        if path.exists() && !read(&path).is_some_and(|text| is_ours(&text)) {
            return Err(t!(
                "The project has a file {name} of its own already.",
                name = name(file)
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
    for (file, text) in files {
        let path = folder.join(uses::FOLDER).join(&file);
        if read(&path).as_ref() != Some(&text) {
            save::write(&path, text.as_bytes()).map_err(|error| {
                t!(
                    "{name} can't be written: {error}",
                    name = name(&file),
                    error
                )
            })?;
        }
    }
    Ok(())
}

/// Deletes the files that no library of the project needs anymore.
fn delete_files(folder: &Path, library: &Recipe) {
    let root = read(&folder.join(FILE_NAME)).unwrap_or_default();
    let used = uses::used(&root);
    let used: Vec<&str> = used.iter().map(String::as_str).collect();
    let still = recipe::with_needs(&used);
    for old in recipe::with_needs(&[&library.id]) {
        let path = place(folder, &old.id);
        let is_needed = still.iter().any(|it| it.id == old.id);
        if !is_needed && read(&path).is_some_and(|text| is_ours(&text)) {
            // It can be written again at any time.
            let _ = std::fs::remove_file(path);
        }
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
        let chosen = || self.chosen_target()?.built_as;
        of_file.or_else(chosen).or_else(|| {
            let builder = self.builder.read(cx);
            self.likely_program(builder.configuration()?)
        })
    }

    /// `target` is what needs the library, or nothing for what someone works on.
    pub(super) fn add_cmake_library(
        &mut self,
        library: &'static Recipe,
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
                name = library.name
            );
            return tell(words, window, cx);
        };
        let files = self.files.clone();
        let place = folder.clone();
        let is_for_run = then.is_some();
        let work = cx.background_executor().spawn(async move {
            // Before CMake says the same in many more words.
            for needed in recipe::with_needs(&[&library.id]) {
                check(needed, &compiler).map_err(|problem| problem.to_string())?;
            }
            let file = targets(&place, &files).into_iter().find(|it| it.name == target);
            let root = place.join(FILE_NAME);
            let file = file.map(|target| target.file);
            let is_clear = |file: &PathBuf| {
                let linked = read(file).and_then(|text| uses::link(&text, &target, &library.id));
                let root = read(&root).and_then(|text| uses::include(&text, &library.id));
                linked.is_some() && root.is_some()
            };
            let Some(file) = file.filter(is_clear) else {
                write_files(&place, library)?;
                return Err(t!("It isn't clear where this project makes {target}, so the last step is yours. The file {folder}/{file} is ready. Write these two lines in your CMakeLists.txt, the first before {target} is made and the second after it:\n\ninclude({folder}/{file})\ntarget_link_libraries({target} PRIVATE {id})", target, folder = uses::FOLDER, file = cmake::file_name(&library.id), id = library.id));
            };
            let has = |path, line: &dyn Fn(&str) -> Option<String>| {
                read(path).is_some_and(|text| line(&text).as_ref() == Some(&text))
            };
            let is_there = has(&root, &|text| uses::include(text, &library.id))
                && has(&file, &|text| uses::link(text, &target, &library.id));
            if is_there && is_for_run {
                // Adding it again would only fail again.
                return Err(t!("{target} uses {name} already, but the compiler doesn't find this header in it. The library may have another name for it now.", target, name = library.name));
            }
            write_files(&place, library)?;
            Ok((root, file, target))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Another folder can be open by now.
                if this.folder.as_ref() != Some(&folder) {
                    return;
                }
                let (root, file, target) = match result {
                    Ok(places) => places,
                    Err(problem) => return failed(problem, window, cx),
                };
                let new = |path: &Path, source: &str| {
                    let mut text = source.to_owned();
                    if path == root {
                        text = uses::include(&text, &library.id)?;
                    }
                    if path == file {
                        text = uses::link(&text, &target, &library.id)?;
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
                        let line = library.include_line();
                        this.include_library(&library.name, line, library.is_cpp(), window, cx);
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
        library: &'static Recipe,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let is_cmake = |path: &&PathBuf| path.file_name().is_some_and(|name| name == FILE_NAME);
        let files: Vec<_> = self.files.iter().filter(is_cmake).cloned().collect();
        let new = |_: &Path, source: &str| {
            let text = uses::without(source, &library.id);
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
            delete_files(&folder, library);
            let _ = this.update_in(cx, |this, window, cx| {
                this.files_changed(window, cx);
                this.read_project(window, cx);
                tell(
                    t!(
                        "The project doesn't use {name} anymore.",
                        name = library.name
                    ),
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

        write_files(folder, imgui).unwrap();
        assert!(exists("imgui") && exists("glfw"));
        root("project(a)\ninclude(cmake/imgui.cmake)\n");
        let versions = used(folder);
        assert_eq!(versions["imgui"], imgui.version);
        assert_eq!(versions.len(), 1);

        // Another library still needs one of them.
        root("project(a)\ninclude(cmake/glfw.cmake)\n");
        delete_files(folder, imgui);
        assert!(!exists("imgui") && exists("glfw"));

        // What a person wrote stays.
        std::fs::write(place(folder, "glfw"), "find_package(glfw3)\n").unwrap();
        assert!(
            write_files(folder, imgui)
                .unwrap_err()
                .contains("cmake/glfw.cmake")
        );
        root("project(a)\n");
        delete_files(folder, glfw);
        assert!(exists("glfw") && !exists("imgui"));
    }
}
