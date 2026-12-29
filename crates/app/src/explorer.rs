//! The files of the open folder, as a tree.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use clover_settings::commands::Command;
use clover_words::t;
use clover_workspace::files::{self, Entry};
use clover_workspace::{names, trash};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::{prelude::*, *};

use crate::ask::{Answer, ask, failed};
use crate::git::Git;
use crate::git_panel::color_of;
use crate::look::{c, look, u};
use crate::sides::Sides;
use crate::widgets::menu_item;
use crate::widgets::{
    carried, column, command_button, file_icon, heading, icon, icon_button, paragraph, row, text,
};

pub enum ExplorerEvent {
    Open(PathBuf),
    /// Opens it, but the keyboard stays with the files, for Rename and Delete.
    Look(PathBuf),
    /// Someone wants a class or a header in this folder.
    NewCode(PathBuf),
    /// Someone wants to compare this file with another one.
    Compare(PathBuf),
    /// Someone wants a link to this file.
    Link(PathBuf),
    Moved {
        from: PathBuf,
        to: PathBuf,
    },
    Deleted(PathBuf),
}

#[derive(Clone)]
struct Row {
    depth: usize,
    entry: Entry,
    open: bool,
}

#[derive(Clone)]
enum Naming {
    File(PathBuf),
    Folder(PathBuf),
    Rename(PathBuf),
}

/// A file or folder that is being moved.
#[derive(Clone)]
struct Moving {
    path: PathBuf,
    name: SharedString,
}

impl Render for Moving {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        carried(self.name.clone(), cx)
    }
}

pub struct Explorer {
    git: Entity<Git>,
    root: Option<PathBuf>,
    open: HashSet<PathBuf>,
    rows: Vec<Row>,
    pub selected: Option<PathBuf>,
    naming: Option<(Naming, Entity<InputState>, Subscription)>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    reading: Option<Task<()>>,
}

impl EventEmitter<ExplorerEvent> for Explorer {}

/// What is visible in the tree. Reading a folder on a network can take long, so
/// this runs in the background.
fn visible(folder: &Path, open: &HashSet<PathBuf>, depth: usize, rows: &mut Vec<Row>) {
    let Ok(entries) = files::list(folder) else {
        return;
    };
    for entry in entries {
        let is_open = entry.is_folder && open.contains(&entry.path);
        let path = entry.path.clone();
        rows.push(Row {
            depth,
            entry,
            open: is_open,
        });
        if is_open {
            visible(&path, open, depth + 1, rows);
        }
    }
}

impl Explorer {
    pub fn new(git: Entity<Git>, cx: &mut Context<Self>) -> Self {
        cx.observe(&git, |_, _, cx| cx.notify()).detach();
        Self {
            git,
            root: None,
            open: HashSet::new(),
            rows: Vec::new(),
            selected: None,
            naming: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            reading: None,
        }
    }

    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        self.root = root;
        self.open.clear();
        self.rows.clear();
        self.selected = None;
        self.naming = None;
        self.refresh(cx);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            self.reading = None;
            cx.notify();
            return;
        };
        let open = self.open.clone();
        let work = cx.background_executor().spawn(async move {
            let mut rows = Vec::new();
            visible(&root, &open, 0, &mut rows);
            rows
        });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let rows = work.await;
            let _ = this.update(cx, |this, cx| {
                this.rows = rows;
                cx.notify();
            });
        }));
    }

    /// Selects a file and opens the folders around it.
    pub fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.selected.as_deref() == Some(path) || !path.starts_with(&root) {
            return;
        }
        self.selected = Some(path.to_owned());
        let parents = path
            .ancestors()
            .skip(1)
            .take_while(|folder| *folder != root);
        let mut changed = false;
        for folder in parents {
            changed |= self.open.insert(folder.to_owned());
        }
        if changed {
            self.refresh(cx);
        }
        cx.notify();
    }

    fn toggle(&mut self, folder: &Path, cx: &mut Context<Self>) {
        if !self.open.remove(folder) {
            self.open.insert(folder.to_owned());
        }
        self.refresh(cx);
    }

    fn click(&mut self, entry: &Entry, look: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(entry.path.clone());
        window.focus(&self.focus, cx);
        if entry.is_folder {
            self.toggle(&entry.path, cx);
        } else if look {
            cx.emit(ExplorerEvent::Look(entry.path.clone()));
        } else {
            cx.emit(ExplorerEvent::Open(entry.path.clone()));
        }
        cx.notify();
    }

    /// Where something new goes: into the selected folder, or beside the
    /// selected file.
    pub fn target(&self) -> Option<PathBuf> {
        let root = self.root.clone()?;
        let selected = self
            .selected
            .as_ref()
            .filter(|path| path.starts_with(&root));
        Some(match selected {
            Some(path) if path.is_dir() => path.clone(),
            Some(path) => path.parent().unwrap_or(&root).to_owned(),
            None => root,
        })
    }

    pub fn new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(folder) = self.target() {
            self.name(Naming::File(folder), window, cx);
        }
    }

    pub fn new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(folder) = self.target() {
            self.name(Naming::Folder(folder), window, cx);
        }
    }

    /// The command Rename while the keyboard is here.
    pub fn rename_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.selected.clone() {
            self.name(Naming::Rename(path), window, cx);
        }
    }

    fn name(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        let before = match &naming {
            Naming::Rename(path) => path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            _ => String::new(),
        };
        if let Naming::File(folder) | Naming::Folder(folder) = &naming
            && Some(folder) != self.root.as_ref()
            && self.open.insert(folder.clone())
        {
            self.refresh(cx);
        }
        let stem = before
            .rfind('.')
            .filter(|&at| at > 0)
            .unwrap_or(before.len());
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).default_value(before);
            input.set_selected_range(0..stem, cx);
            input
        });
        let events = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            match event {
                InputEvent::PressEnter { .. } => {
                    let name = input.read(cx).value().trim().to_owned();
                    this.named(&name, window, cx);
                }
                // A click elsewhere ends it without a change.
                InputEvent::Blur => {
                    this.naming = None;
                    cx.notify();
                }
                _ => {}
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.naming = Some((naming, input, events));
        cx.notify();
    }

    fn named(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = self.naming.as_ref().map(|(naming, ..)| naming.clone()) else {
            return;
        };
        // "src/list.c" makes the folder too.
        let parts: Vec<&str> = name.split(['/', '\\']).collect();
        if let Some(problem) = parts.iter().find_map(|part| names::problem(part)) {
            return failed(problem, window, cx);
        }
        let done = match &naming {
            Naming::File(folder) => {
                let path = parts
                    .iter()
                    .fold(folder.clone(), |path, part| path.join(part));
                let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
                made.and_then(|()| files::create_file(&path, "")).map(|()| {
                    self.selected = Some(path.clone());
                    cx.emit(ExplorerEvent::Open(path));
                })
            }
            Naming::Folder(folder) => {
                let path = parts
                    .iter()
                    .fold(folder.clone(), |path, part| path.join(part));
                std::fs::create_dir_all(&path).map(|()| self.selected = Some(path))
            }
            Naming::Rename(from) => {
                let to = from.with_file_name(name);
                if parts.len() > 1 {
                    return failed(t("A name can't have a slash."), window, cx);
                }
                files::rename(from, &to).map(|()| {
                    self.selected = Some(to.clone());
                    if self.open.remove(from) {
                        self.open.insert(to.clone());
                    }
                    cx.emit(ExplorerEvent::Moved {
                        from: from.clone(),
                        to,
                    });
                })
            }
        };
        match done {
            Ok(()) => {
                self.naming = None;
                window.focus(&self.focus, cx);
                self.refresh(cx);
            }
            Err(error) => failed(
                t!("“{name}” can't be used: {error}", name, error),
                window,
                cx,
            ),
        }
    }

    fn delete(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let what = if path.is_dir() {
            t("The folder and everything in it go to the trash, so you can get them back.")
        } else {
            t("It goes to the trash, so you can get it back.")
        };
        let this = cx.entity();
        let answers = vec![
            Answer::close(t("Cancel")),
            Answer::new(t("Move to trash"), move |window, cx| {
                this.update(cx, |this, cx| match trash::move_to_trash(&path) {
                    Ok(()) => {
                        cx.emit(ExplorerEvent::Deleted(path.clone()));
                        this.selected = None;
                        this.refresh(cx);
                    }
                    Err(error) => failed(t!("It can't be deleted: {error}", error), window, cx),
                });
            })
            .main(),
        ];
        ask(t!("Delete {name}?", name), what, answers, window, cx);
    }

    fn duplicate(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let to = files::free_name(path);
        match files::copy(path, &to) {
            Ok(()) => {
                self.selected = Some(to);
                self.refresh(cx);
            }
            Err(error) => failed(t!("It can't be copied: {error}", error), window, cx),
        }
    }

    /// Moves something into a folder of the project.
    fn move_into(
        &mut self,
        folder: &Path,
        moving: &Moving,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = &moving.path;
        let Some(name) = from.file_name() else { return };
        // Let go where it already was.
        if from == folder || from.parent() == Some(folder) {
            return;
        }
        let to = folder.join(name);
        if let Err(error) = files::rename(from, &to) {
            let message = t!(
                "“{name}” can't be moved: {error}",
                name = moving.name,
                error
            );
            return failed(message, window, cx);
        }
        // The folders inside a moved one stay open.
        let follow = |path: PathBuf| files::new_path(&path, from, &to).unwrap_or(path);
        self.open = self.open.drain().map(follow).collect();
        self.open.insert(folder.to_owned());
        self.selected = Some(to.clone());
        cx.emit(ExplorerEvent::Moved {
            from: from.clone(),
            to,
        });
        self.refresh(cx);
    }

    /// Copies what comes from another program, such as the file manager.
    fn copy_into(
        &mut self,
        folder: &Path,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open.insert(folder.to_owned());
        let (folder, paths) = (folder.to_owned(), paths.paths().to_vec());
        // A folder can be large.
        let copied = cx.background_executor().spawn(async move {
            let mut last = None;
            for from in paths {
                let Some(name) = from.file_name() else {
                    continue;
                };
                let to = files::free_name(&folder.join(name));
                if let Err(error) = files::copy(&from, &to) {
                    let name = name.to_string_lossy();
                    return Err(t!("“{name}” can't be copied: {error}", name, error));
                }
                last = Some(to);
            }
            Ok(last)
        });
        cx.spawn_in(window, async move |this, cx| {
            let copied = copied.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match copied {
                    Ok(last) => this.selected = last,
                    Err(message) => failed(message, window, cx),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Lets people drop something here that belongs in this folder.
    fn receive(
        place: Stateful<Div>,
        folder: PathBuf,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let target = folder.clone();
        place
            .drag_over::<Moving>(move |style, _, _, _| style.bg(accent.opacity(0.18)))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(accent.opacity(0.18)))
            .on_drop(cx.listener(move |this, moving: &Moving, window, cx| {
                this.move_into(&target, moving, window, cx);
            }))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.copy_into(&folder, paths, window, cx);
            }))
    }

    fn menu(this: &Entity<Self>, entry: Option<&Entry>, menu: PopupMenu) -> PopupMenu {
        type Act = fn(&mut Explorer, PathBuf, &mut Window, &mut Context<Explorer>);
        let item = |words: &'static str, path: PathBuf, act: Act| {
            let this = this.clone();
            menu_item(words).on_click(move |_, window, cx| {
                this.update(cx, |this, cx| act(this, path.clone(), window, cx));
            })
        };
        let place = entry.map(|entry| entry.path.clone()).unwrap_or_default();
        let menu = menu
            .item(item(
                t("New file"),
                place.clone(),
                |this, path, window, cx| {
                    this.selected = Some(path).filter(|path| path.parent().is_some());
                    this.new_file(window, cx);
                },
            ))
            .item(item(
                t("New class or header…"),
                place.clone(),
                |this, path, _, cx| {
                    this.selected = Some(path).filter(|path| path.parent().is_some());
                    if let Some(folder) = this.target() {
                        cx.emit(ExplorerEvent::NewCode(folder));
                    }
                },
            ))
            .item(item(
                t("New folder"),
                place.clone(),
                |this, path, window, cx| {
                    this.selected = Some(path).filter(|path| path.parent().is_some());
                    this.new_folder(window, cx);
                },
            ));
        let Some(entry) = entry else {
            return menu;
        };
        let shows = if cfg!(target_os = "macos") {
            t("Show in Finder")
        } else {
            t("Show in the file manager")
        };
        let menu = menu.separator().when(!entry.is_folder, |menu| {
            menu.item(item(
                t("Compare with…"),
                place.clone(),
                |_, path, _, cx| {
                    cx.emit(ExplorerEvent::Compare(path));
                },
            ))
        });
        menu.item(item(
            t("Rename"),
            place.clone(),
            |this, path, window, cx| {
                this.name(Naming::Rename(path), window, cx);
            },
        ))
        .item(item(
            t("Duplicate"),
            place.clone(),
            |this, path, window, cx| {
                this.duplicate(&path, window, cx);
            },
        ))
        .item(item(t("Delete"), place.clone(), Self::delete))
        .separator()
        .item(item(t("Copy path"), place.clone(), |_, path, _, cx| {
            let path = path.to_string_lossy().into_owned();
            cx.write_to_clipboard(ClipboardItem::new_string(path));
        }))
        .when(!entry.is_folder, |menu| {
            menu.item(item(t("Copy a link"), place.clone(), |_, path, _, cx| {
                cx.emit(ExplorerEvent::Link(path));
            }))
        })
        .item(item(shows, place, |_, path, _, cx| cx.reveal_path(&path)))
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.naming.is_some() {
            if event.keystroke.key == "escape" {
                self.naming = None;
                window.focus(&self.focus, cx);
                cx.notify();
            }
            return;
        }
        let place = self.selected.as_ref();
        let at = place.and_then(|path| self.rows.iter().position(|row| row.entry.path == *path));
        let row = at.map(|at| self.rows[at].clone());
        let go = |this: &mut Self, at: usize, cx: &mut Context<Self>| {
            if let Some(row) = this.rows.get(at) {
                this.selected = Some(row.entry.path.clone());
                this.scroll.scroll_to_item(at, ScrollStrategy::Center);
                cx.notify();
            }
        };
        match (event.keystroke.key.as_str(), row) {
            ("down", _) => go(self, at.map_or(0, |at| at + 1), cx),
            ("up", _) => go(self, at.map_or(0, |at| at.saturating_sub(1)), cx),
            ("right", Some(row)) if row.entry.is_folder && !row.open => {
                self.toggle(&row.entry.path, cx);
            }
            ("left", Some(row)) if row.open => self.toggle(&row.entry.path, cx),
            ("left", Some(row)) => {
                let parent = row.entry.path.parent();
                let at = self
                    .rows
                    .iter()
                    .position(|row| Some(&*row.entry.path) == parent);
                if let Some(at) = at {
                    go(self, at, cx);
                }
            }
            (key @ ("enter" | "space"), Some(row)) => {
                self.click(&row.entry, key == "space", window, cx);
            }
            ("delete", Some(row)) => self.delete(row.entry.path, window, cx),
            ("backspace", Some(row)) if event.keystroke.modifiers.platform => {
                self.delete(row.entry.path, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The row, depth and field of the name that is being written for a new file.
    fn new_place(&self) -> Option<(usize, usize, Entity<InputState>)> {
        let (Naming::File(folder) | Naming::Folder(folder), input, _) = self.naming.as_ref()?
        else {
            return None;
        };
        let parent = self.rows.iter().position(|row| row.entry.path == *folder);
        let (at, depth) = parent.map_or((0, 0), |at| (at + 1, self.rows[at].depth + 1));
        Some((at, depth, input.clone()))
    }

    fn render_name(&self, depth: usize, input: &Entity<InputState>, cx: &App) -> AnyElement {
        row()
            .w_full()
            .h(u(26.))
            .ps(u(12. + depth as f32 * 14. + 18.))
            .pe(u(10.))
            .child(
                row()
                    .flex_1()
                    .h(u(24.))
                    .rounded(u(5.))
                    .border_1()
                    .border_color(c(look(cx).accent))
                    .child(
                        Input::new(input)
                            .appearance(false)
                            .h(u(22.))
                            .py_0()
                            .text_size(u(13.)),
                    ),
            )
            .into_any_element()
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row_ = self.rows[index].clone();
        let look = look(cx).clone();
        let entry = row_.entry.clone();
        if let Some((Naming::Rename(path), input, _)) = &self.naming
            && *path == entry.path
        {
            return self.render_name(row_.depth, input, cx);
        }
        let selected = self.selected.as_ref() == Some(&entry.path);
        let this = cx.entity();
        let sign = if entry.is_folder {
            let (arrow, folder) = if row_.open {
                ("chevron-down", "folder-open")
            } else {
                ("chevron-right", "folder")
            };
            row()
                .gap(u(5.))
                .child(icon(arrow, 13., look.hint))
                .child(icon(folder, 15., look.muted))
        } else {
            row().ps(u(18.)).child(file_icon(&entry.name, 15., cx))
        };
        let kind = self.git.read(cx).kind_of(&entry.path);
        let color = match kind {
            Some(kind) => color_of(kind, &look),
            None if selected => look.fg,
            None => look.soft,
        };
        let hover = c(look.hover);
        let clicked = entry.clone();
        let moving = Moving {
            path: entry.path.clone(),
            name: entry.name.clone().into(),
        };
        // What is dropped on a file goes beside it.
        let folder = match entry.path.parent() {
            Some(parent) if !entry.is_folder => parent.to_owned(),
            _ => entry.path.clone(),
        };
        // Without this, the whole panel would light up as well while something is
        // held over a row.
        let place = row().id(("file", index)).block_mouse_except_scroll();
        Self::receive(place, folder, c(look.accent), cx)
            .h(u(26.))
            .w_full()
            .ps(u(12. + row_.depth as f32 * 14.))
            .pe(u(10.))
            .gap(u(7.))
            .overflow_hidden()
            .role(Role::TreeItem)
            .aria_label(entry.name.clone())
            .when(selected, |row| row.bg(c(look.pick)))
            .when(!selected, |row| row.hover(move |style| style.bg(hover)))
            .on_drag(moving, |moving, _, _, cx| cx.new(|_| moving.clone()))
            .child(sign)
            .child(
                text(entry.name.clone(), 13., color)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .when_some(kind.filter(|_| !entry.is_folder), |row, kind| {
                row.child(
                    text(kind.letter(), 11., color)
                        .flex_none()
                        .font(look.code_font.clone()),
                )
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.click(&clicked, event.click_count() < 2, window, cx);
            }))
            .context_menu(move |menu, _, _| Self::menu(&this, Some(&entry), menu))
            .into_any_element()
    }
}

impl Focusable for Explorer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let title = self
            .root
            .as_ref()
            .and_then(|root| root.file_name())
            .map_or(t("Files").into(), |name| {
                name.to_string_lossy().into_owned()
            });
        let has_root = self.root.is_some();
        let fold = icon_button("fold", "chevrons-down-up", t("Close all folders"), cx).on_click(
            cx.listener(|this, _, _, cx| {
                this.open.clear();
                this.refresh(cx);
            }),
        );
        let head = row()
            .h(u(38.))
            .flex_none()
            .ps(u(14.))
            .pe(u(6.))
            .child(heading(&title, cx).flex_1().min_w_0().truncate())
            .when(has_root, |head| {
                head.child(command_button("file-plus-corner", Command::NewFile, cx))
                    .child(command_button("folder-plus", Command::NewFolder, cx))
                    .child(fold)
            });
        let new = self.new_place();
        let this = cx.entity();
        let list = uniform_list(
            "files",
            self.rows.len() + usize::from(new.is_some()),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let draw = |index| match &new {
                    Some((at, depth, input)) if index == *at => this.render_name(*depth, input, cx),
                    Some((at, ..)) if index > *at => this.render_row(index - 1, cx),
                    _ => this.render_row(index, cx),
                };
                range.map(draw).collect()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        column()
            .id("explorer")
            .key_context("Explorer")
            .track_focus(&self.focus)
            .role(Role::Tree)
            .aria_label(t("Files"))
            .size_full()
            .on_key_down(cx.listener(Self::on_key))
            .child(head)
            .child(if let Some(root) = self.root.clone() {
                Self::receive(div().id("files-area"), root, c(look.accent).opacity(0.3), cx)
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .context_menu(move |menu, _, _| Self::menu(&this, None, menu))
                    .into_any_element()
            } else {
                column()
                    .p(u(14.))
                    .gap(u(12.))
                    .child(paragraph(
                        t("Open a folder to see its files here. Programs find the other files they need in it."),
                        13.,
                        look.muted,
                    ))
                    .child(
                        crate::widgets::main_button("open-folder", "folder-open", t("Open folder"), cx)
                            .on_click(|_, window, cx| {
                                let open = crate::preferences::Do(Command::OpenFolder);
                                window.dispatch_action(Box::new(open), cx);
                            }),
                    )
                    .into_any_element()
            })
    }
}
