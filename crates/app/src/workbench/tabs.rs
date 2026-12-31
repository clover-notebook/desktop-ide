//! The open files with their tabs, and the panel below them.

use std::time::Duration;

use clover_settings::commands::Command;
use clover_tryout::place_at;
use clover_words::t;
use gpui_kit::component::input::{self, Editor, EditorState};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::{prelude::*, *};

use super::page::page_switch;
use super::{Edge, Panel, Tab, Workbench};
use crate::change_marks;
use crate::comparison::Before;
use crate::coverage;
use crate::debug_marks;
use crate::document::{Content, Document};
use crate::line_authors;
use crate::look::{c, look, u};
use crate::minimap::minimap;
use crate::movement::{fade_in, grow};
use crate::pictures;
use crate::preferences::{Do, settings};
use crate::profiler;
use crate::ruler;
use crate::sides::{Sides, is_right_to_left};
use crate::sticky;
use crate::terminal_view::Purpose;
use crate::test_signs;
use crate::together;
use crate::topics;
use crate::vim;
use crate::widgets::{ProgressLine, Reachable, menu_item, quiet_button};
use crate::widgets::{
    carried, column, command_button, file_icon, hint, icon, icon_button, row, text,
};

/// A tab that is being moved.
#[derive(Clone)]
struct Moving {
    pane: usize,
    tab: usize,
    name: SharedString,
}

impl Render for Moving {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        carried(self.name.clone(), cx)
    }
}

impl Workbench {
    pub(super) fn render_panes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.panes.len() == 1 {
            return self.render_pane(0, window, cx);
        }
        let panes: Vec<_> = (0..self.panes.len())
            .map(|pane| resizable_panel().child(self.render_pane(pane, window, cx)))
            .collect();
        h_resizable("panes").children(panes).into_any_element()
    }

    fn render_pane(&mut self, pane: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tabs = &self.panes[pane];
        let content = match tabs.tabs.get(tabs.active) {
            None => return self.start_page.clone().into_any_element(),
            Some(Tab::Settings(view)) => view.clone().into_any_element(),
            Some(Tab::Libraries(view)) => view.clone().into_any_element(),
            Some(Tab::Library(view)) => view.clone().into_any_element(),
            Some(Tab::Comparison(view)) => view.clone().into_any_element(),
            Some(Tab::Assembly(view)) => view.clone().into_any_element(),
            Some(Tab::CodeMap(view)) => view.clone().into_any_element(),
            Some(Tab::Blocks(view)) => view.clone().into_any_element(),
            Some(Tab::Drawing(view)) => view.clone().into_any_element(),
            Some(Tab::Merge(view)) => view.clone().into_any_element(),
            Some(Tab::Topics(view)) => view.clone().into_any_element(),
            Some(Tab::Topic(view)) => view.clone().into_any_element(),
            Some(Tab::Folders(view)) => view.clone().into_any_element(),
            Some(Tab::Commits(view)) => view.clone().into_any_element(),
            Some(Tab::Document(document)) => self.render_document(pane, document, cx),
        };
        column()
            .id(("pane", pane))
            .size_full()
            .bg(c(look(cx).bg))
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                if this.pane != pane {
                    this.pane = pane;
                    cx.notify();
                }
            }))
            .child(self.render_tabs(pane, cx))
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    fn render_tabs(&self, pane: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let tabs = &self.panes[pane];
        let shown = tabs.tabs.iter().enumerate().map(|(index, tab)| {
            let (name, dirty) = match tab {
                Tab::Document(document) => {
                    let document = document.read(cx);
                    (self.name_of_tab(&document.path, cx), document.dirty)
                }
                Tab::Comparison(comparison) => (comparison.read(cx).name(), false),
                Tab::Folders(page) => (page.read(cx).name(), false),
                Tab::Commits(commits) => (commits.read(cx).name(), false),
                Tab::Topics(topics) => (topics.read(cx).name().to_owned(), false),
                Tab::Topic(page) => (page.read(cx).name(), page.read(cx).has_words(cx)),
                Tab::Assembly(page) => (Self::name_of_assembly(page.read(cx)), false),
                Tab::CodeMap(_) => (t("Code map").to_owned(), false),
                Tab::Drawing(_) => (t("Memory").to_owned(), false),
                Tab::Merge(page) => (page.read(cx).name(), false),
                Tab::Blocks(page) => (page.read(cx).title(), false),
                Tab::Libraries(_) => (t("Libraries").to_owned(), false),
                Tab::Library(about) => (about.read(cx).name().to_owned(), false),
                Tab::Settings(_) => (t("Settings").to_owned(), false),
            };
            self.render_tab(pane, index, name, dirty, cx)
        });
        let shown: Vec<_> = shown.collect();
        let accent = c(look.accent);
        row()
            .h(u(38.))
            .flex_none()
            .bg(c(look.bar))
            .border_b_1()
            .border_color(c(look.edge))
            .child(
                row()
                    .id(("tabs", pane))
                    .role(Role::TabList)
                    .aria_label(t("Files"))
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .track_scroll(&tabs.scroll)
                    .children(shown)
                    // Beside the last tab.
                    .child(
                        div()
                            .id(("after-tabs", pane))
                            .flex_1()
                            .h_full()
                            .min_w(u(30.))
                            .drag_over::<Moving>(move |style, _, _, _| {
                                style.bg(accent.opacity(0.1))
                            })
                            .on_drop(cx.listener(move |this, moving: &Moving, window, cx| {
                                let last = this.panes[pane].tabs.len();
                                this.move_tab(moving, pane, last, window, cx);
                            })),
                    ),
            )
            .child(
                row()
                    .px(u(6.))
                    .child(command_button("columns-2", Command::SplitEditor, cx)),
            )
            .into_any_element()
    }

    /// Its folder tells files with the same name apart.
    fn name_of_tab(&self, path: &std::path::Path, cx: &App) -> String {
        let last = |path: &std::path::Path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let name = last(path);
        let documents = self.documents();
        let is_other = |document: &Entity<Document>| {
            let other = &document.read(cx).path;
            other != path && last(other) == name
        };
        match path.parent() {
            Some(folder) if documents.iter().any(is_other) => format!("{} / {name}", last(folder)),
            _ => name,
        }
    }

    pub(super) fn is_pinned(&self, tab: &Tab, cx: &App) -> bool {
        let document = tab.document();
        document.is_some_and(|document| self.pinned.contains(&document.read(cx).path))
    }

    /// A pinned tab stays when others are closed, and comes before them.
    pub(super) fn pin_tab(&mut self, pane: usize, tab: usize, cx: &mut Context<Self>) {
        let Some(document) = self.panes[pane].tabs.get(tab).and_then(Tab::document) else {
            return;
        };
        let path = document.read(cx).path.clone();
        if !self.pinned.remove(&path) {
            self.pinned.insert(path);
        }
        for pane in 0..self.panes.len() {
            let tabs = &self.panes[pane];
            let active = tabs.tabs.get(tabs.active).map(Tab::id);
            let mut tabs = std::mem::take(&mut self.panes[pane].tabs);
            tabs.sort_by_key(|tab| !self.is_pinned(tab, cx));
            let at = tabs.iter().position(|tab| Some(tab.id()) == active);
            self.panes[pane].active = at.unwrap_or(0);
            self.panes[pane].tabs = tabs;
        }
        self.save_session(cx);
        cx.notify();
    }

    /// Those that aren't pinned.
    pub(super) fn close_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for pane in (0..self.panes.len()).rev() {
            self.close_tabs_in(pane, |_| true, window, cx);
        }
    }

    fn close_tabs_in(
        &mut self,
        pane: usize,
        which: impl Fn(usize) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tabs) = self.panes.get(pane).map(|pane| pane.tabs.len()) else {
            return;
        };
        for tab in (0..tabs).rev().filter(|tab| which(*tab)) {
            let pinned = self.panes[pane].tabs.get(tab);
            if !pinned.is_some_and(|tab| self.is_pinned(tab, cx)) {
                self.close_tab(pane, tab, window, cx);
            }
        }
    }

    fn render_tab(
        &self,
        pane: usize,
        index: usize,
        name: String,
        dirty: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let active = self.panes[pane].active == index;
        let front = active && self.pane == pane;
        let sign = match &self.panes[pane].tabs[index] {
            Tab::Comparison(comparison) => {
                let sign = match comparison.read(cx).before {
                    Before::Version(_) => "clock",
                    Before::Other(_) => "arrow-left-right",
                    Before::Clipboard { .. } => "clipboard",
                    Before::Saved => "save",
                    _ => "git-commit-horizontal",
                };
                icon(sign, 14., look.muted).into_any_element()
            }
            Tab::Folders(_) => icon("arrow-left-right", 14., look.muted).into_any_element(),
            Tab::Commits(_) => icon("git-graph", 14., look.muted).into_any_element(),
            Tab::Topics(topics) => icon(topics.read(cx).icon(), 14., look.muted).into_any_element(),
            Tab::Topic(page) => {
                let page = page.read(cx);
                topics::sign(page.kind, page.state(), 14., &look).into_any_element()
            }
            Tab::Assembly(_) => icon("cpu", 14., look.muted).into_any_element(),
            Tab::CodeMap(_) => icon("workflow", 14., look.muted).into_any_element(),
            Tab::Drawing(_) => icon("waypoints", 14., look.muted).into_any_element(),
            Tab::Merge(_) => icon("git-merge", 14., look.muted).into_any_element(),
            Tab::Blocks(_) => icon("blocks", 14., look.muted).into_any_element(),
            Tab::Libraries(_) => icon("boxes", 14., look.muted).into_any_element(),
            Tab::Library(about) => about.read(cx).emblem(16., cx).into_any_element(),
            Tab::Settings(_) => icon("settings", 14., look.muted).into_any_element(),
            _ => file_icon(&name, 15., cx),
        };
        let is_pinned = self.is_pinned(&self.panes[pane].tabs[index], cx);
        let hover = c(look.hover);
        let accent = c(look.accent);
        let this = cx.entity();
        let moving = Moving {
            pane,
            tab: index,
            name: name.clone().into(),
        };
        let close = div()
            .id(("close", index))
            .group("close")
            .flex()
            .items_center()
            .justify_center()
            .size(u(20.))
            .rounded(u(5.))
            .role(Role::Button)
            .reachable(cx)
            .aria_label(if is_pinned {
                t("Pin the tab").to_owned()
            } else {
                t!("Close {name}", name)
            })
            .hover(move |style| style.bg(hover))
            .map(|button| {
                if dirty {
                    // A dot for unsaved text, which turns into the cross. Both keep
                    // their place: the window toolkit ends the app when the mouse
                    // decides whether something has one.
                    button
                        .relative()
                        .child(
                            div()
                                .size(u(8.))
                                .rounded_full()
                                .bg(c(look.soft))
                                .group_hover("close", |style| style.invisible()),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .invisible()
                                .group_hover("close", |style| style.visible())
                                .child(icon("x", 13., look.fg)),
                        )
                } else if is_pinned {
                    button.child(icon("pin", 13., look.hint))
                } else {
                    button.child(icon("x", 13., look.hint))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if is_pinned {
                    this.pin_tab(pane, index, cx);
                } else {
                    this.close_tab(pane, index, window, cx);
                }
            }));
        let tab = row()
            .id(("tab", index))
            .role(Role::Tab)
            .reachable(cx)
            .aria_label(name.clone())
            .aria_selected(active)
            .relative()
            .h_full()
            .flex_none()
            .ps(u(13.))
            .pe(u(7.))
            .gap(u(8.))
            .border_end()
            .border_color(c(look.edge))
            .when(active, |tab| tab.bg(c(look.bg)))
            .when(!active, |tab| tab.hover(move |style| style.bg(hover)))
            .when(front, |tab| {
                let line = div().absolute().top_0().h(u(2.)).bg(accent);
                tab.child(grow(line, "in-front", cx))
            })
            .child(sign)
            .child(text(name, 13., if active { look.fg } else { look.muted }))
            .child(close)
            .on_click(
                cx.listener(move |this, _, window, cx| this.activate(pane, index, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| this.close_tab(pane, index, window, cx)),
            )
            .on_drag(moving, |moving, _, _, cx| cx.new(|_| moving.clone()))
            .drag_over::<Moving>(move |style, _, _, _| style.bg(accent.opacity(0.18)))
            .on_drop(cx.listener(move |this, moving: &Moving, window, cx| {
                this.move_tab(moving, pane, index, window, cx);
            }))
            .context_menu(move |menu, _, _| {
                type Act = fn(&mut Workbench, usize, usize, &mut Window, &mut Context<Workbench>);
                let item = |words: &'static str, act: Act| {
                    let this = this.clone();
                    menu_item(words).on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| act(this, pane, index, window, cx));
                    })
                };
                menu.item(item(t("Close"), |this, pane, tab, window, cx| {
                    this.close_tab(pane, tab, window, cx);
                }))
                .item(item(
                    t("Close the others"),
                    |this, pane, tab, window, cx| {
                        this.close_tabs_in(pane, |other| other != tab, window, cx);
                    },
                ))
                .item(item(
                    t("Close those after it"),
                    |this, pane, tab, window, cx| {
                        this.close_tabs_in(pane, |other| other > tab, window, cx);
                    },
                ))
                .item(item(Command::PinTab.label(), |this, pane, tab, _, cx| {
                    this.pin_tab(pane, tab, cx);
                }))
                .item(item(
                    t("Open to the side"),
                    |this, pane, tab, window, cx| {
                        this.activate(pane, tab, window, cx);
                        this.split(window, cx);
                    },
                ))
                .item(item(
                    t("Move to the side"),
                    |this, pane, tab, window, cx| {
                        this.activate(pane, tab, window, cx);
                        this.move_to_side(window, cx);
                    },
                ))
                .separator()
                .item(item(t("Copy path"), |this, pane, tab, _, cx| {
                    if let Some(document) = this.panes[pane].tabs[tab].document() {
                        let path = document.read(cx).path.to_string_lossy().into_owned();
                        cx.write_to_clipboard(ClipboardItem::new_string(path));
                    }
                }))
                .item(item(t("Copy a link"), |this, pane, tab, window, cx| {
                    if let Some(document) = this.panes[pane].tabs[tab].document() {
                        let path = document.read(cx).path.clone();
                        this.copy_link(path, window, cx);
                    }
                }))
                .item(item(
                    t("Show in the file manager"),
                    |this, pane, tab, _, cx| {
                        if let Some(document) = this.panes[pane].tabs[tab].document() {
                            cx.reveal_path(&document.read(cx).path);
                        }
                    },
                ))
            });
        fade_in(tab, ("opens", index), cx).into_any_element()
    }

    fn move_tab(
        &mut self,
        from: &Moving,
        pane: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The tabs may have changed since the drag began.
        if self
            .panes
            .get(from.pane)
            .is_none_or(|tabs| from.tab >= tabs.tabs.len())
        {
            return;
        }
        let tab = self.panes[from.pane].tabs.remove(from.tab);
        let to = to.min(self.panes[pane].tabs.len());
        self.panes[pane].tabs.insert(to, tab);
        let left = &mut self.panes[from.pane];
        left.active = left.active.min(left.tabs.len().saturating_sub(1));
        let mut pane = pane;
        if left.tabs.is_empty() && self.panes.len() > 1 {
            self.panes.remove(from.pane);
            pane = 0;
        }
        self.activate(pane, to, window, cx);
        self.settle_second_views(window, cx);
    }

    fn render_document(
        &self,
        pane: usize,
        document: &Entity<Document>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let look = look(cx);
        let read = document.read(cx);
        let content = match &read.content {
            _ if let (true, Some(page)) = (read.shown().hides_text(), read.page()) => page.view(),
            Content::Text(editor) => {
                let view = Editor::new(editor)
                    .appearance(false)
                    .readonly(read.is_locked())
                    .bordered(false)
                    .font(look.code_font.clone())
                    .h_full()
                    .aria_label(read.name())
                    .context_menu({
                        let is_code = matches!(read.language, "c" | "cpp");
                        let trial = is_code.then_some(read.language == "cpp");
                        let editor = editor.clone();
                        move |menu, _, cx| editor_menu(menu, &editor, is_code, trial, cx)
                    });
                let path = read.path_of_code().map(ToOwned::to_owned);
                let here = self.debugger.read(cx).here();
                let is_debugged = here.is_some_and(|(file, _)| file == read.path);
                let is_marked =
                    self.covered.read(cx).has(&read.path) || self.measured.read(cx).has(&read.path);
                let view = debug_marks::around(view.into_any_element(), editor, path.clone(), cx);
                let view = match self.test_signs.get(&document.entity_id()) {
                    Some(signs) => test_signs::around(view, signs, cx),
                    None => view,
                };
                let view = coverage::around(view, editor, path.clone(), is_debugged, cx);
                let view = profiler::around(view, editor, path, is_debugged, cx);
                let view = vim::around(view, editor, cx);
                let view = together::around(view, editor, cx);
                let view = ruler::around(view, editor, read.ruler(cx));
                let view = match self.changes.get(&document.entity_id()) {
                    Some(marks) => change_marks::around(view, marks),
                    None => view,
                };
                let view = match self.sticky.get(&document.entity_id()) {
                    Some(lines) => sticky::around(view, lines, cx),
                    None => view,
                };
                let view = match self.authors.get(&document.entity_id()) {
                    Some(authors) => line_authors::around(view, authors, is_debugged || is_marked),
                    None => view,
                };
                // Two texts beside each other need the room.
                let has_map = settings(cx).editor.minimap && read.page().is_none();
                let map = has_map.then(|| minimap(editor, cx));
                let share = self.session.preview_share.unwrap_or(0.5).clamp(0.2, 0.8);
                let edge = Edge::Preview(pane);
                let page = read.page().map(|page| {
                    div()
                        .relative()
                        .flex_none()
                        .w(relative(share))
                        .h_full()
                        .border_start()
                        .border_color(c(look.line))
                        .child(page.view())
                        .child(self.render_edge(edge, cx))
                });
                let (undone, redone) = (document.clone(), document.clone());
                let undo = cx.listener(move |this, action: &input::Undo, window, cx| {
                    if this.undo_elsewhere(&undone, action, window, cx) {
                        cx.stop_propagation();
                    }
                });
                let redo = cx.listener(move |this, action: &input::Redo, window, cx| {
                    if this.undo_elsewhere(&redone, action, window, cx) {
                        cx.stop_propagation();
                    }
                });
                row()
                    .items_stretch()
                    .size_full()
                    .capture_action(undo)
                    .capture_action(redo)
                    .on_drag_move(cx.listener(move |this, drag: &DragMoveEvent<Edge>, _, cx| {
                        if *drag.drag(cx) == edge {
                            let all = drag.bounds;
                            let width = match is_right_to_left() {
                                true => drag.event.position.x - all.left(),
                                false => all.right() - drag.event.position.x,
                            };
                            let share = f32::from(width) / f32::from(all.size.width);
                            this.session.preview_share = Some(share.clamp(0.2, 0.8));
                            cx.notify();
                        }
                    }))
                    .child(div().flex_1().min_w_0().h_full().child(view))
                    .children(map)
                    .children(page)
                    .into_any_element()
            }
            Content::Notebook(view) => view.clone().into_any_element(),
            Content::Image => {
                let muted = look.muted;
                row()
                    .size_full()
                    .p(u(30.))
                    .justify_center()
                    .child(
                        img(pictures::file(read.path.clone()))
                            .max_w_full()
                            .max_h_full()
                            .object_fit(ObjectFit::ScaleDown)
                            .with_fallback(move || {
                                let words = t("This picture is damaged or too large to show.");
                                text(words, 13., muted).into_any_element()
                            }),
                    )
                    .into_any_element()
            }
            // These always have a page above.
            Content::Pdf(_) | Content::Other => div().into_any_element(),
        };
        let where_ = if read.untitled {
            t("Not saved yet").to_owned()
        } else {
            self.short_path(&read.path)
        };
        let parts: Vec<_> = where_.split('/').filter(|part| !part.is_empty()).collect();
        let mut path = row()
            .id(("path", pane))
            .h(u(27.))
            .flex_none()
            .px(u(16.))
            .gap(u(5.))
            .overflow_hidden();
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                path = path.child(icon("chevron-right", 11., look.hint));
            }
            path = path.child(text((*part).to_owned(), 12., look.muted));
        }
        let path = row().flex_none().child(path.flex_1().min_w_0()).children(
            read.kind_of_page()
                .map(|kind| page_switch(pane, kind, read.shown(), cx)),
        );
        column()
            .size_full()
            .child(path)
            .children(read.notice.clone().map(|words| {
                row()
                    .flex_none()
                    .px(u(16.))
                    .py(u(7.))
                    .gap(u(8.))
                    .bg(c(look.warn).opacity(0.12))
                    .child(icon("triangle-alert", 14., look.warn))
                    .child(text(words, 12.5, look.fg))
            }))
            .children(
                read.editor().and_then(|editor| {
                    crate::hidden_letters::bar(pane, editor, read.is_locked(), cx)
                }),
            )
            .children(
                // Of a file of someone else, the line about the visit says it.
                (read.is_locked() && !read.only_looks())
                    .then(|| render_lock(pane, document.clone(), cx)),
            )
            .children(match self.render_waiting(pane, read, cx) {
                Some(waiting) => Some(waiting),
                None => self.render_lacked(pane, read, cx),
            })
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    /// Which library this file waits for. Until it is there, its header is a mistake.
    fn render_waiting(&self, pane: usize, document: &Document, cx: &App) -> Option<Div> {
        let libraries = self.libraries.read(cx);
        if !matches!(document.language, "c" | "cpp") || !libraries.is_busy() {
            return None;
        }
        let editor = document.editor_in_use(cx)?;
        let progress = libraries.waited_for(&editor.read(cx).text().to_string())?;
        let look = look(cx);
        let words = format!("{}, {} %", progress.words, progress.percent);
        let line = ProgressLine {
            id: format!("waiting-{pane}").into(),
            percent: progress.percent,
        };
        let bar = row()
            .flex_none()
            .px(u(16.))
            .py(u(7.))
            .gap(u(10.))
            .bg(c(look.accent).opacity(0.1))
            .child(icon("download", 14., look.accent))
            .child(text(words, 12.5, look.fg))
            .child(div().w(u(160.)).child(line));
        Some(bar)
    }

    /// The tabs of the terminals. One of them is marked if a terminal is shown.
    pub(super) fn render_terminal_tabs(
        &self,
        shown: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let terminals = self.terminals.iter().enumerate().map(|(index, terminal)| {
            let terminal = terminal.read(cx);
            let active = shown && self.terminal == index;
            let sign = if terminal.purpose != Purpose::Shell {
                "play"
            } else {
                "square-terminal"
            };
            let color = if terminal.is_running() {
                look.accent
            } else {
                look.muted
            };
            let close = icon_button(("close-terminal", index), "x", t("Close"), cx)
                .size(u(18.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_terminal(index, window, cx);
                }));
            self.panel_tab(
                ("terminal-tab", index).into(),
                terminal.title.clone(),
                active,
                cx,
            )
            .child(icon(sign, 12., color))
            .child(text(
                terminal.title.clone(),
                12.5,
                if active { look.fg } else { look.muted },
            ))
            .child(close)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.terminal = index;
                this.reveal_terminal(window, cx);
                cx.notify();
            }))
        });
        row()
            .id("terminal-tabs")
            .h_full()
            .min_w_0()
            .overflow_x_scroll()
            .children(terminals.collect::<Vec<_>>())
    }

    pub(super) fn render_panel(
        &self,
        panel: Option<Panel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let active = panel == Some(Panel::Problems);
        let count = self.problems(cx).len();
        let problems = self
            .panel_tab("problems-tab".into(), t("Problems"), active, cx)
            .child(text(
                t("Problems"),
                12.5,
                if active { look.fg } else { look.muted },
            ))
            .when(count > 0, |tab| {
                tab.child(div().px(u(6.)).rounded(u(8.)).bg(c(look.hover)).child(text(
                    count.to_string(),
                    11.,
                    look.soft,
                )))
            })
            .on_click(cx.listener(|this, _, _, cx| this.show_panel(Panel::Problems, cx)));
        let uses = self.uses.as_ref().map(|_| {
            let active = panel == Some(Panel::Uses);
            self.panel_tab("uses-tab".into(), t("Uses"), active, cx)
                .child(text(
                    t("Uses"),
                    12.5,
                    if active { look.fg } else { look.muted },
                ))
                .on_click(cx.listener(|this, _, _, cx| this.show_panel(Panel::Uses, cx)))
        });
        let has_bookmarks = panel == Some(Panel::Bookmarks);
        let has_bookmarks = has_bookmarks || self.bookmarks.read(cx).has_listed();
        let bookmarks = has_bookmarks.then(|| {
            let active = panel == Some(Panel::Bookmarks);
            self.panel_tab("bookmarks-tab".into(), t("Bookmarks"), active, cx)
                .child(text(
                    t("Bookmarks"),
                    12.5,
                    if active { look.fg } else { look.muted },
                ))
                .on_click(cx.listener(|this, _, _, cx| this.show_panel(Panel::Bookmarks, cx)))
        });
        let has_hierarchy = !self.hierarchy.read(cx).is_empty();
        let hierarchy = has_hierarchy.then(|| {
            let active = panel == Some(Panel::Hierarchy);
            self.panel_tab("hierarchy-tab".into(), t("Hierarchy"), active, cx)
                .child(text(
                    t("Hierarchy"),
                    12.5,
                    if active { look.fg } else { look.muted },
                ))
                .on_click(cx.listener(|this, _, _, cx| this.show_panel(Panel::Hierarchy, cx)))
        });
        let layout = self.type_layout.read(cx).layout();
        let layout = layout.map(|layout| layout.name.clone()).map(|name| {
            let active = panel == Some(Panel::TypeLayout);
            self.panel_tab("layout-tab".into(), t("Type layout"), active, cx)
                .child(text(
                    t("Type layout"),
                    12.5,
                    if active { look.fg } else { look.muted },
                ))
                .tooltip(hint(name))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ask_layout_again(Duration::ZERO, cx);
                    this.show_panel(Panel::TypeLayout, cx);
                }))
        });
        let has_console = !self.debugger.read(cx).console.is_empty();
        let has_console = has_console || panel == Some(Panel::Console);
        let console = has_console.then(|| {
            let active = panel == Some(Panel::Console);
            self.panel_tab("console-tab".into(), t("Debug console"), active, cx)
                .child(text(
                    t("Debug console"),
                    12.5,
                    if active { look.fg } else { look.muted },
                ))
                .on_click(cx.listener(|this, _, _, cx| this.show_panel(Panel::Console, cx)))
        });
        // Once opened, they stay as long as the program is debugged.
        let is_debugging = self.debugger.read(cx).is_active();
        let below = [
            (Panel::Memory, "memory-tab", t("Memory")),
            (Panel::Machine, "machine-tab", t("Machine code")),
        ];
        let below = below.map(|(kind, id, name)| {
            let active = panel == Some(kind);
            let was_open = self.below_code.contains(&kind);
            (active || was_open && is_debugging).then(|| {
                let color = if active { look.fg } else { look.muted };
                self.panel_tab(id.into(), name, active, cx)
                    .child(text(name, 12.5, color))
                    .on_click(cx.listener(move |this, _, _, cx| this.show_panel(kind, cx)))
            })
        });
        let covered = self.covered.read(cx);
        let percent = covered.percent();
        let has_coverage = !covered.is_empty() || panel == Some(Panel::Coverage);
        let coverage = has_coverage.then(|| {
            let active = panel == Some(Panel::Coverage);
            self.panel_tab("coverage-tab".into(), t("Coverage"), active, cx)
                .child(text(
                    t("Coverage"),
                    12.5,
                    if active { look.fg } else { look.muted },
                ))
                .children(percent.map(|percent| {
                    let words = text(format!("{percent}%"), 11., look.soft);
                    div()
                        .px(u(6.))
                        .rounded(u(8.))
                        .bg(c(look.hover))
                        .child(words)
                }))
                .on_click(cx.listener(|this, _, _, cx| this.show_panel(Panel::Coverage, cx)))
        });
        let has_profile = !self.measured.read(cx).is_empty() || panel == Some(Panel::Profiler);
        let profiler = has_profile.then(|| {
            let active = panel == Some(Panel::Profiler);
            self.panel_tab("profiler-tab".into(), t("Profiler"), active, cx)
                .child(text(
                    t("Profiler"),
                    12.5,
                    if active { look.fg } else { look.muted },
                ))
                .on_click(cx.listener(|this, _, _, cx| this.show_panel(Panel::Profiler, cx)))
        });
        let has_speed = !self.speeds.read(cx).is_empty() || panel == Some(Panel::Speed);
        let speed = has_speed.then(|| {
            let active = panel == Some(Panel::Speed);
            self.panel_tab("speed-tab".into(), t("Speed"), active, cx)
                .child(text(
                    t("Speed"),
                    12.5,
                    if active { look.fg } else { look.muted },
                ))
                .on_click(cx.listener(|this, _, _, cx| this.show_panel(Panel::Speed, cx)))
        });
        let hide = icon_button("hide-panel", "chevron-down", t("Hide this panel"), cx).on_click(
            cx.listener(|this, _, window, cx| {
                this.panel = None;
                this.focus_editor(window, cx);
                cx.notify();
            }),
        );
        let shown = panel == Some(Panel::Terminal);
        let terminals = (!self.is_apart()).then(|| {
            row()
                .h_full()
                .min_w_0()
                .child(self.render_terminal_tabs(shown, cx))
                .child(command_button("plus", Command::NewTerminal, cx))
        });
        let apart =
            shown.then(|| command_button("picture-in-picture-2", Command::TerminalWindow, cx));
        let content = match (panel, self.terminals.get(self.terminal)) {
            (Some(Panel::Terminal), Some(terminal)) => terminal.clone().into_any_element(),
            (Some(Panel::Terminal), None) => row()
                .size_full()
                .justify_center()
                .child(text(
                    t("Run a program, or open a terminal with +"),
                    13.,
                    look.muted,
                ))
                .into_any_element(),
            (Some(Panel::Uses), _) => self.render_uses(window, cx),
            (Some(Panel::Bookmarks), _) => self.bookmarks.clone().into_any_element(),
            (Some(Panel::Hierarchy), _) => self.hierarchy.clone().into_any_element(),
            (Some(Panel::TypeLayout), _) => self.type_layout.clone().into_any_element(),
            (Some(Panel::Coverage), _) => self.covered.clone().into_any_element(),
            (Some(Panel::Speed), _) => self.speeds.clone().into_any_element(),
            (Some(Panel::Profiler), _) => self.measured.clone().into_any_element(),
            (Some(Panel::Console), _) => self.debug_console.clone().into_any_element(),
            (Some(Panel::Memory), _) => self.memory.clone().into_any_element(),
            (Some(Panel::Machine), _) => self.machine.clone().into_any_element(),
            _ => self.render_problems(cx),
        };
        column()
            .size_full()
            .bg(c(look.bg))
            .border_t_1()
            .border_color(c(look.edge))
            .child(
                row()
                    .h(u(35.))
                    .flex_none()
                    .px(u(8.))
                    .bg(c(look.side))
                    .border_b_1()
                    .border_color(c(look.edge))
                    .child(problems)
                    .children(uses)
                    .children(bookmarks)
                    .children(hierarchy)
                    .children(layout)
                    .children(console)
                    .children(below.into_iter().flatten())
                    .children(coverage)
                    .children(profiler)
                    .children(speed)
                    .children(terminals)
                    .child(div().flex_1())
                    .children(apart)
                    .child(hide),
            )
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    fn panel_tab(
        &self,
        id: ElementId,
        name: impl Into<SharedString>,
        active: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let look = look(cx);
        row()
            .id(id)
            .role(Role::Tab)
            .aria_label(name)
            .aria_selected(active)
            .reachable(cx)
            .relative()
            .h_full()
            .flex_none()
            .px(u(10.))
            .gap(u(7.))
            .when(active, |tab| {
                tab.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .start(u(8.))
                        .end(u(8.))
                        .h(u(2.))
                        .rounded(u(1.))
                        .bg(c(look.accent)),
                )
            })
    }
}

/// What a right click in a text or a cell offers. `trial` is there where functions can be
/// tried, and says whether they are of C++.
pub fn editor_menu(
    menu: NativeMenu,
    editor: &Entity<EditorState>,
    is_code: bool,
    trial: Option<bool>,
    cx: &App,
) -> NativeMenu {
    let ours = |menu: NativeMenu, commands: &[Command]| {
        commands.iter().fold(menu, |menu, command| {
            menu.menu(command.label(), Box::new(Do(*command)))
        })
    };
    let menu = match crate::spelling::menu(menu, editor, cx) {
        // A word of a comment has no definition or references.
        Ok(menu) => menu,
        Err(menu) if is_code => {
            let menu = ours(
                menu,
                &[
                    Command::GoToDefinition,
                    Command::PeekDefinition,
                    Command::FindReferences,
                ],
            );
            let can_try = trial.is_some_and(|is_cpp| {
                let editor = editor.read(cx);
                place_at(&editor.text().to_string(), is_cpp, editor.cursor()).is_ok()
            });
            let menu = match can_try {
                true => ours(menu, &[Command::TryFunction]),
                false => menu,
            };
            let more = [
                Command::GoToType,
                Command::GoToImplementations,
                Command::CallHierarchy,
                Command::TypeHierarchy,
                Command::TypeLayout,
                Command::ExplainMacro,
                Command::CodeMap,
                Command::Assembly,
                Command::Blocks,
            ];
            let menu = menu
                .submenu(t("More about this name"), ours(NativeMenu::new(), &more))
                .separator();
            let change = [Command::Rename, Command::ShowFixes, Command::Format];
            let menu = match crate::code_colors::is_at_cursor(editor, cx) {
                true => ours(menu, &[Command::ChangeColor]),
                false => menu,
            };
            ours(menu, &change).separator()
        }
        Err(menu) if crate::hidden_letters::is_at_cursor(editor, cx) => {
            ours(menu, &[Command::ShowFixes]).separator()
        }
        Err(menu) => menu,
    };
    menu.menu(t("Cut"), Box::new(input::Cut))
        .menu(t("Copy"), Box::new(input::Copy))
        .menu(t("Paste"), Box::new(input::Paste))
        .menu(t("Select all"), Box::new(input::SelectAll))
}

/// Above a file of a compiler or a library.
fn render_lock(pane: usize, document: Entity<Document>, cx: &App) -> Div {
    let look = look(cx);
    let words = t(
        "This file belongs to a compiler or a library. It is locked, so that nothing breaks by accident.",
    );
    let open = quiet_button(("unlock", pane), "", t("Change it anyway"), cx)
        .h(u(26.))
        .on_click(move |_, _, cx| document.update(cx, |document, cx| document.lock(false, cx)));
    row()
        .flex_none()
        .px(u(16.))
        .py(u(6.))
        .gap(u(10.))
        .bg(c(look.hover))
        .child(icon("lock", 14., look.muted))
        .child(text(words, 12.5, look.fg).flex_1().min_w_0().truncate())
        .child(open)
}
