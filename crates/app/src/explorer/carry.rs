//! Copying, moving and deleting files of the tree, one or many at a time.

use std::path::{Path, PathBuf};

use clover_words::{plural, t};
use clover_workspace::{files, trash};
use gpui_kit::*;

use super::{Explorer, ExplorerEvent};
use crate::ask::{Answer, ask, failed};
use crate::document::Stores;

/// What Copy or Cut took, until something else is copied.
pub(super) struct Clip {
    paths: Vec<PathBuf>,
    is_cut: bool,
    /// What the clipboard of the system got, to see whether it is still this.
    text: String,
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Explorer {
    /// What a command is about: all that is selected if this is a part of it.
    pub(super) fn chosen(&self, path: &Path) -> Vec<PathBuf> {
        match self.picked.has(path) {
            true => self
                .picked
                .roots(self.rows.iter().map(|row| &row.entry.path)),
            false => vec![path.to_owned()],
        }
    }

    pub(super) fn take(&mut self, paths: Vec<PathBuf>, is_cut: bool, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let lines = paths.iter().map(|path| path.to_string_lossy());
        let text = lines.collect::<Vec<_>>().join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.clip = Some(Clip {
            paths,
            is_cut,
            text,
        });
        cx.notify();
    }

    /// Whether this waits for Paste to move it.
    pub(super) fn is_cut(&self, path: &Path) -> bool {
        let clip = self.clip.as_ref().filter(|clip| clip.is_cut);
        clip.is_some_and(|clip| clip.paths.iter().any(|cut| path.starts_with(cut)))
    }

    /// The files in the clipboard, also from the file manager, and whether they move.
    fn waiting(&self, cx: &App) -> Option<(Vec<PathBuf>, bool)> {
        let item = cx.read_from_clipboard()?;
        let text = item.text();
        if let Some(clip) = &self.clip
            && text.as_deref() == Some(&*clip.text)
        {
            return Some((clip.paths.clone(), clip.is_cut));
        }
        item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(paths) => Some((paths.paths().to_vec(), false)),
            _ => None,
        })
    }

    pub(super) fn can_paste(&self, cx: &App) -> bool {
        self.root.is_some() && self.waiting(cx).is_some_and(|(paths, _)| !paths.is_empty())
    }

    pub(super) fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((folder, (paths, is_cut))) = self.target().zip(self.waiting(cx)) else {
            return;
        };
        if is_cut {
            self.clip = None;
            self.move_into(&folder, &paths, window, cx);
        } else {
            self.copy_into(&folder, paths, window, cx);
        }
    }

    pub(super) fn delete(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.only_looks {
            return;
        }
        let (title, what) = match &paths[..] {
            [] => return,
            [path] => (
                t!("Delete {name}?", name = name_of(path)),
                match path.is_dir() {
                    true => t(
                        "The folder and everything in it go to the trash, so you can get them back.",
                    ),
                    false => t("It goes to the trash, so you can get it back."),
                },
            ),
            _ => (
                plural(
                    paths.len(),
                    "Delete {count} file or folder?",
                    "Delete {count} files and folders?",
                    &[],
                ),
                t("They go to the trash, so you can get them back."),
            ),
        };
        let this = cx.entity();
        let answers = vec![
            Answer::close(t("Cancel")),
            Answer::new(t("Move to trash"), move |window, cx| {
                this.update(cx, |this, cx| {
                    let mut problem = None;
                    let history = cx.global::<Stores>().history.clone();
                    for path in &paths {
                        // The trash has it too, so a full disk doesn't stop anyone.
                        let _ = history.keep_before_deleting(path);
                        match trash::move_to_trash(path) {
                            Ok(()) => cx.emit(ExplorerEvent::Deleted(path.clone())),
                            Err(error) => problem = problem.or(Some((name_of(path), error))),
                        }
                    }
                    this.picked.only(None);
                    this.refresh(cx);
                    if let Some((name, error)) = problem {
                        let message = t!("“{name}” can't be deleted: {error}", name, error);
                        failed(message, window, cx);
                    }
                });
            })
            .main(),
        ];
        ask(title, what, answers, window, cx);
    }

    pub(super) fn duplicate(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.only_looks {
            return;
        }
        let mut made = Vec::new();
        for path in paths {
            let to = files::free_name(path);
            if let Err(error) = files::copy(path, &to) {
                failed(t!("It can't be copied: {error}", error), window, cx);
                break;
            }
            made.push(to);
        }
        if !made.is_empty() {
            self.picked.set(made);
        }
        self.refresh(cx);
    }

    /// Moves files and folders into a folder of the project.
    pub(super) fn move_into(
        &mut self,
        folder: &Path,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.only_looks {
            return;
        }
        let mut moved = Vec::new();
        for from in paths {
            // Let go where it already was.
            if from == folder || from.parent() == Some(folder) {
                continue;
            }
            let Some(name) = from.file_name() else {
                continue;
            };
            let to = folder.join(name);
            if let Err(error) = files::rename(from, &to) {
                let name = name_of(from);
                failed(
                    t!("“{name}” can't be moved: {error}", name, error),
                    window,
                    cx,
                );
                break;
            }
            // The folders inside a moved one stay open.
            let follow = |path: PathBuf| files::new_path(&path, from, &to).unwrap_or(path);
            self.open = self.open.drain().map(follow).collect();
            cx.emit(ExplorerEvent::Moved {
                from: from.clone(),
                to: to.clone(),
            });
            moved.push(to);
        }
        if moved.is_empty() {
            return;
        }
        self.open.insert(folder.to_owned());
        self.picked.set(moved);
        self.refresh(cx);
    }

    /// Copies files, also those of another program, such as the file manager.
    pub(super) fn copy_into(
        &mut self,
        folder: &Path,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.only_looks {
            return;
        }
        self.open.insert(folder.to_owned());
        let folder = folder.to_owned();
        // A folder can be large.
        let copied = cx.background_executor().spawn(async move {
            let mut made = Vec::new();
            for from in paths {
                let Some(name) = from.file_name() else {
                    continue;
                };
                let to = files::free_name(&folder.join(name));
                if let Err(error) = files::copy(&from, &to) {
                    let name = name.to_string_lossy();
                    let message = t!("“{name}” can't be copied: {error}", name, error);
                    return (made, Some(message));
                }
                made.push(to);
            }
            (made, None)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (made, problem) = copied.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !made.is_empty() {
                    this.picked.set(made);
                }
                if let Some(message) = problem {
                    failed(message, window, cx);
                }
                this.refresh(cx);
            });
        })
        .detach();
    }
}
