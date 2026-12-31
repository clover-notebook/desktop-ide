//! A project as one ZIP file, to send it or to go on in the web version, and back.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_settings::commands::Command;
use clover_words::{plural, t};
use clover_workspace::pack::{self, Package};
use gpui_kit::*;

use super::Workbench;
use crate::ask::{failed, no_file_window, tell};
use crate::repository_form::{self, Question};
use crate::save_file::file_name;

pub(super) fn is_zip(path: &Path) -> bool {
    let end = path.extension().and_then(OsStr::to_str);
    end.is_some_and(|end| end.eq_ignore_ascii_case("zip")) && path.is_file()
}

fn count(files: usize) -> String {
    plural(files, "{count} file", "{count} files", &[])
}

/// What isn't there, as a sentence. A long list helps nobody.
fn without(left_out: &[String]) -> String {
    const MOST: usize = 3;
    if left_out.is_empty() {
        return String::new();
    }
    let names = left_out.iter().take(MOST).map(String::as_str);
    let mut names = names.collect::<Vec<_>>().join(", ");
    if left_out.len() > MOST {
        names += &t!(" and {more} more", more = left_out.len() - MOST);
    }
    t!(" Left out: {names}.", names)
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl Workbench {
    pub(super) fn run_zip_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if command == Command::SaveZip {
            return self.save_zip(window, cx);
        }
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        this.open_zip(path, window, cx);
                    }
                }
                Ok(Err(error)) => no_file_window(&error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    /// Asks where the project should be, unpacks it there and opens it.
    pub(super) fn open_zip(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let (path, title) = (path.to_owned(), t!("Open {name}", name = name_of(path)));
        let work = cx
            .background_executor()
            .spawn(async move { Package::open(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let package = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let package = match package {
                    Ok(package) => Arc::new(package),
                    Err(problem) => return failed(problem, window, cx),
                };
                let files = count(package.files());
                let question = Question {
                    title,
                    name: package.name.clone(),
                    detail: Some(format!("{files}.{}", without(&package.left_out))),
                    act: t("Open"),
                };
                let parent = this.projects_folder();
                let this = cx.entity();
                let done = move |folder: PathBuf, window: &mut Window, cx: &mut App| {
                    let package = package.clone();
                    this.update(cx, |this, cx| this.unpack(package, folder, window, cx));
                };
                repository_form::place(question, &parent, done, window, cx);
            });
        })
        .detach();
    }

    fn unpack(
        &mut self,
        package: Arc<Package>,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session.copies_folder = folder.parent().map(PathBuf::from);
        self.session.came_from_others(&folder);
        self.save_session(cx);
        let place = folder.clone();
        let work = cx
            .background_executor()
            .spawn(async move { package.unpack(&place) });
        cx.spawn_in(window, async move |this, cx| {
            let unpacked = work.await;
            let _ = this.update_in(cx, |this, window, cx| match unpacked {
                Ok(()) => this.open_folder(&folder, window, cx),
                Err(error) => failed(t!("It can't be unpacked: {error}.", error), window, cx),
            });
        })
        .detach();
    }

    fn save_zip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return tell(t("Open the folder of your project first."), window, cx);
        };
        let saved = self.save_all(cx);
        let name = format!("{}.zip", file_name(&name_of(&folder), "project"));
        // Beside the project, or the next one would have to leave this one out.
        let beside = folder.parent().unwrap_or(&folder);
        let answer = cx.prompt_for_new_path(beside, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let target = match answer.await {
                Ok(Ok(Some(target))) => target,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |_, window, cx| no_file_window(&error, window, cx));
                    return;
                }
                _ => return,
            };
            // A failed save already said why.
            if !saved.await {
                return;
            }
            let name = name_of(&target);
            let work = cx
                .background_executor()
                .spawn(async move { pack::pack(&folder, &target) });
            let packed = work.await;
            let _ = this.update_in(cx, |_, window, cx| match packed {
                Ok(packed) => {
                    let without = without(&packed.left_out);
                    let words = t!(
                        "{name} has {count}.{without}",
                        name,
                        count = count(packed.files),
                        without
                    );
                    tell(words, window, cx);
                }
                Err(error) => failed(t!("{name} wasn't saved. {error}.", name, error), window, cx),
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
    fn says_what_is_missing() {
        let without = |names: &[&str]| {
            let names: Vec<_> = names.iter().map(|&name| name.to_owned()).collect();
            without(&names)
        };
        assert_eq!(without(&[]), "");
        assert_eq!(without(&["build", "out"]), " Left out: build, out.");
        let long = without(&["a", "b", "c", "d", "e"]);
        assert_eq!(long, " Left out: a, b, c and 2 more.");
    }
}
