//! The files of the open folder, as a tree.

mod carry;
mod picked;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use clover_settings::commands::Command;
use clover_words::{plural, t};
use clover_workspace::files::{self, Entry};
use clover_workspace::names;
use gpui_kit::component::input::{Copy, Cut, Input, InputEvent, InputState, Paste, SelectAll};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::{prelude::*, *};

use self::carry::Clip;
use self::picked::Picked;
use crate::ask::failed;
use crate::git::Git;
use crate::git_panel::color_of;
use crate::look::{c, look, u};
use crate::movement::{Rearrangement, share};
use crate::pages::is_zip;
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
    /// Someone wants to compare this file or folder with another one.
    Compare(PathBuf),
    /// Someone wants to see how these two differ.
    CompareBoth(PathBuf, PathBuf),
    /// Someone wants a link to this file.
    Link(PathBuf),
    /// Someone wants this ZIP file as a folder.
    Unpack(PathBuf),
    /// Someone misses a file that was deleted.
    BringBack,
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

/// Files and folders that are being moved.
#[derive(Clone)]
struct Moving {
    paths: Vec<PathBuf>,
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
    picked: Picked,
    clip: Option<Clip>,
    naming: Option<(Naming, Entity<InputState>, Subscription)>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    reading: Option<Task<()>>,
    /// Someone visits the project of another person and may only look.
    pub only_looks: bool,
    /// How the rows make room after a folder was opened or closed.
    rearrangement: Option<Rearrangement>,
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
            picked: Picked::default(),
            clip: None,
            naming: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            reading: None,
            only_looks: false,
            rearrangement: None,
        }
    }

    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        self.root = root;
        self.open.clear();
        self.rows.clear();
        self.picked.only(None);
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
                this.rearrangement = Rearrangement::new(&this.rows, &rows, |row| &row.entry.path);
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
        if self.picked.has(path) || !path.starts_with(&root) {
            return;
        }
        self.picked.only(Some(path.to_owned()));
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
        self.picked.only(Some(entry.path.clone()));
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

    /// A click with Shift, Ctrl or Cmd selects several and opens nothing.
    fn pick_more(
        &mut self,
        path: &Path,
        keys: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if keys.shift {
            let order = self.rows.iter().map(|row| &row.entry.path);
            self.picked.reach(path, keys.secondary(cx), order);
        } else {
            self.picked.toggle(path);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The place for something new after a right click. An empty one is the project.
    fn pick_target(&mut self, path: PathBuf) {
        self.picked
            .only(Some(path).filter(|path| path.parent().is_some()));
    }

    /// Where something new goes: into the selected folder, or beside the
    /// selected file.
    pub fn target(&self) -> Option<PathBuf> {
        let root = self.root.clone()?;
        let selected = self.picked.lead().filter(|path| path.starts_with(&root));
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
        if let Some(path) = self.picked.lead().cloned() {
            self.name(Naming::Rename(path), window, cx);
        }
    }

    fn name(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        if self.only_looks {
            return;
        }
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
                    self.picked.only(Some(path.clone()));
                    cx.emit(ExplorerEvent::Open(path));
                })
            }
            Naming::Folder(folder) => {
                let path = parts
                    .iter()
                    .fold(folder.clone(), |path, part| path.join(part));
                std::fs::create_dir_all(&path).map(|()| self.picked.only(Some(path)))
            }
            Naming::Rename(from) => {
                let to = from.with_file_name(name);
                if parts.len() > 1 {
                    return failed(t("A name can't have a slash."), window, cx);
                }
                files::rename(from, &to).map(|()| {
                    self.picked.only(Some(to.clone()));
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
                this.move_into(&target, &moving.paths, window, cx);
            }))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.copy_into(&folder, paths.paths().to_vec(), window, cx);
            }))
    }

    fn menu(this: &Entity<Self>, entry: Option<&Entry>, menu: PopupMenu, cx: &App) -> PopupMenu {
        type Act = fn(&mut Explorer, PathBuf, &mut Window, &mut Context<Explorer>);
        let place = entry.map(|entry| entry.path.clone()).unwrap_or_default();
        let item = |words: &'static str, act: Act| {
            let (this, path) = (this.clone(), place.clone());
            menu_item(words).on_click(move |_, window, cx| {
                this.update(cx, |this, cx| act(this, path.clone(), window, cx));
            })
        };
        let explorer = this.read(cx);
        let chosen = entry.map_or_else(Vec::new, |entry| explorer.chosen(&entry.path));
        let is_one = chosen.len() < 2;
        let may_change = !explorer.only_looks;
        let paste = (may_change && explorer.can_paste(cx)).then(|| {
            item(t("Paste"), |this, path, window, cx| {
                if path.parent().is_none() {
                    this.pick_target(path);
                }
                this.paste(window, cx);
            })
        });
        let menu = menu.when(is_one && may_change, |menu| {
            menu.item(item(t("New file"), |this, path, window, cx| {
                this.pick_target(path);
                this.new_file(window, cx);
            }))
            .item(item(t("New class or header…"), |this, path, _, cx| {
                this.pick_target(path);
                if let Some(folder) = this.target() {
                    cx.emit(ExplorerEvent::NewCode(folder));
                }
            }))
            .item(item(t("New folder"), |this, path, window, cx| {
                this.pick_target(path);
                this.new_folder(window, cx);
            }))
            .separator()
        });
        let Some(entry) = entry else {
            let back = item(t("Bring back a deleted file…"), |_, _, _, cx| {
                cx.emit(ExplorerEvent::BringBack);
            });
            return menu
                .when_some(paste, |menu, paste| menu.item(paste))
                .when(may_change, |menu| menu.item(back));
        };
        let are_files = chosen.iter().all(|path| !path.is_dir());
        let are_folders = chosen.iter().all(|path| path.is_dir());
        let compare = match chosen.len() {
            0 | 1 => Some(item(t("Compare with…"), |_, path, _, cx| {
                cx.emit(ExplorerEvent::Compare(path));
            })),
            2 if are_files || are_folders => {
                Some(item(t("Compare the two"), |this, path, _, cx| {
                    if let [one, other] = &this.chosen(&path)[..] {
                        cx.emit(ExplorerEvent::CompareBoth(one.clone(), other.clone()));
                    }
                }))
            }
            _ => None,
        };
        let shows = if cfg!(target_os = "macos") {
            t("Show in Finder")
        } else {
            t("Show in the file manager")
        };
        let paths = if is_one {
            t("Copy path")
        } else {
            t("Copy the paths")
        };
        let unpack = (is_one && is_zip(&entry.path)).then(|| {
            item(t("Unpack…"), |_, path, _, cx| {
                cx.emit(ExplorerEvent::Unpack(path));
            })
        });
        menu.when_some(unpack, |menu, unpack| menu.item(unpack))
            .when_some(compare, |menu, compare| menu.item(compare).separator())
            .when(may_change, |menu| {
                menu.item(item(t("Cut"), |this, path, _, cx| {
                    this.take(this.chosen(&path), true, cx);
                }))
            })
            .item(item(t("Copy"), |this, path, _, cx| {
                this.take(this.chosen(&path), false, cx);
            }))
            .when_some(paste, |menu, paste| menu.item(paste))
            .separator()
            .when(is_one && may_change, |menu| {
                menu.item(item(t("Rename"), |this, path, window, cx| {
                    this.name(Naming::Rename(path), window, cx);
                }))
            })
            .when(may_change, |menu| {
                menu.item(item(t("Duplicate"), |this, path, window, cx| {
                    this.duplicate(&this.chosen(&path), window, cx);
                }))
                .item(item(t("Delete"), |this, path, window, cx| {
                    this.delete(this.chosen(&path), window, cx);
                }))
                .separator()
            })
            .item(item(paths, |this, path, _, cx| {
                let chosen = this.chosen(&path);
                let lines = chosen.iter().map(|path| path.to_string_lossy());
                let text = lines.collect::<Vec<_>>().join("\n");
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }))
            .when(is_one, |menu| {
                menu.when(!entry.is_folder, |menu| {
                    menu.item(item(t("Copy a link"), |_, path, _, cx| {
                        cx.emit(ExplorerEvent::Link(path));
                    }))
                })
                .item(item(shows, |_, path, _, cx| cx.reveal_path(&path)))
            })
    }

    fn pick_all(&mut self, cx: &mut Context<Self>) {
        let lead = self.picked.lead().cloned();
        let mut all: Vec<_> = self.rows.iter().map(|row| row.entry.path.clone()).collect();
        // The keyboard stays where it is.
        all.extend(lead);
        self.picked.set(all);
        cx.notify();
    }

    /// The commands of the Edit menu while the keyboard is here.
    fn take_chosen(&mut self, is_cut: bool, cx: &mut Context<Self>) {
        if let Some(path) = self
            .picked
            .lead()
            .cloned()
            .filter(|_| self.naming.is_none())
        {
            self.take(self.chosen(&path), is_cut, cx);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.naming.is_some() {
            if event.keystroke.key == "escape" {
                self.naming = None;
                window.focus(&self.focus, cx);
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        let place = self.picked.lead();
        let at = place.and_then(|path| self.rows.iter().position(|row| row.entry.path == *path));
        let row = at.map(|at| self.rows[at].clone());
        let keys = event.keystroke.modifiers;
        if keys.secondary(cx) && !keys.shift && !keys.alt {
            let chosen = row
                .as_ref()
                .map_or_else(Vec::new, |row| self.chosen(&row.entry.path));
            match event.keystroke.key.as_str() {
                "a" => self.pick_all(cx),
                "c" => self.take(chosen, false, cx),
                "x" => self.take(chosen, true, cx),
                "v" => self.paste(window, cx),
                "backspace" => self.delete(chosen, window, cx),
                _ => return,
            }
            return cx.stop_propagation();
        }
        let go = |this: &mut Self, at: usize, cx: &mut Context<Self>| {
            if let Some(row) = this.rows.get(at) {
                let path = row.entry.path.clone();
                match keys.shift {
                    true => {
                        let order = this.rows.iter().map(|row| &row.entry.path);
                        this.picked.reach(&path, false, order);
                    }
                    false => this.picked.only(Some(path)),
                }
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
            ("delete", Some(row)) => self.delete(self.chosen(&row.entry.path), window, cx),
            ("escape", Some(row)) if self.picked.count() > 1 || self.clip.is_some() => {
                self.clip = None;
                self.picked.only(Some(row.entry.path));
                cx.notify();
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
                            .aria_label(t("Name"))
                            .appearance(false)
                            .h(u(22.))
                            .py_0()
                            .text_size(u(13.)),
                    ),
            )
            .into_any_element()
    }

    /// A row at the place where it is on its way.
    fn render_moving_row(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = self.render_row(index, window, cx);
        let rearrangement = self.rearrangement.as_ref();
        match rearrangement.and_then(|it| Some((it, it.part(cx)?))) {
            Some((rearrangement, part)) => {
                window.request_animation_frame();
                let (below, seen) = rearrangement.place(index, part);
                let row = div().w_full().relative().top(u(below * 26.)).child(row);
                row.opacity(seen).into_any_element()
            }
            None => row,
        }
    }

    fn render_row(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let row_ = self.rows[index].clone();
        let look = look(cx).clone();
        let entry = row_.entry.clone();
        if let Some((Naming::Rename(path), input, _)) = &self.naming
            && *path == entry.path
        {
            return self.render_name(row_.depth, input, cx);
        }
        let selected = self.picked.has(&entry.path);
        let has_keyboard = window.last_input_was_keyboard()
            && self.focus.is_focused(window)
            && self.picked.lead() == Some(&entry.path);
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
        let picked = share(("picked", index), selected, window, cx);
        let hover = c(look.hover);
        let (clicked, under) = (entry.clone(), entry.path.clone());
        let cut = self.is_cut(&entry.path);
        let paths = self.chosen(&entry.path);
        let moving = Moving {
            name: match paths.len() {
                0 | 1 => entry.name.clone().into(),
                count => plural(count, "{count} file", "{count} files", &[]).into(),
            },
            paths,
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
            .when(cut, |row| row.opacity(0.5))
            .role(Role::TreeItem)
            .aria_selected(selected)
            .aria_label(entry.name.clone())
            .bg(c(look.pick).opacity(picked))
            .when(has_keyboard, |row| {
                row.border_1().border_color(c(look.accent))
            })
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
                let keys = event.modifiers();
                if keys.shift || keys.secondary(cx) {
                    this.pick_more(&clicked.path, keys, window, cx);
                } else {
                    this.click(&clicked, event.click_count() < 2, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    // The menu is about all that is selected, or about this one.
                    if !this.picked.has(&under) {
                        this.picked.only(Some(under.clone()));
                        cx.notify();
                    }
                    window.focus(&this.focus, cx);
                }),
            )
            .context_menu(move |menu, _, cx| Self::menu(&this, Some(&entry), menu, cx))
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
                let new = [
                    ("file-plus-corner", Command::NewFile),
                    ("folder-plus", Command::NewFolder),
                ];
                let new = new.into_iter().filter(|_| !self.only_looks);
                head.children(new.map(|(icon, command)| command_button(icon, command, cx)))
                    .child(command_button("search", Command::FindInFiles, cx))
                    .child(fold)
            });
        let new = self.new_place();
        let this = cx.entity();
        let list = uniform_list(
            "files",
            self.rows.len() + usize::from(new.is_some()),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                let draw = |index| match &new {
                    Some((at, depth, input)) if index == *at => this.render_name(*depth, input, cx),
                    Some((at, ..)) if index > *at => this.render_moving_row(index - 1, window, cx),
                    _ => this.render_moving_row(index, window, cx),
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
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.take_chosen(false, cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| this.take_chosen(true, cx)))
            .on_action(cx.listener(|this, _: &Paste, window, cx| this.paste(window, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.pick_all(cx)))
            .child(head)
            .child(if let Some(root) = self.root.clone() {
                Self::receive(div().id("files-area"), root, c(look.accent).opacity(0.3), cx)
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .context_menu(move |menu, _, cx| Self::menu(&this, None, menu, cx))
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
