//! How a notebook looks.

use clover_cells::chapters;
use clover_cells::file::{Kind, Mode};
use clover_settings::commands::Command;
use clover_words::{plural, t};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Editor, EditorState, Input, MoveDown, MoveUp, RopeExt};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, Size, WindowExt};
use gpui_kit::{prelude::*, *};

use super::map::map;
use super::{Cell, Drawings, NotebookView, OUTSIDE};
use crate::coverage;
use crate::debug_marks;
use crate::look::{Look, c, look, u};
use crate::markdown;
use crate::preferences::settings;
use crate::profiler;
use crate::sides::Sides;
use crate::together;
use crate::vim;
use crate::widgets::menu_item;
use crate::widgets::{Reachable, column, hint, hint_of, icon, icon_button, row, text};

/// Longer output scrolls in its place, so that the next cell stays near.
const MOST_ROWS: usize = 24;
const GUTTER: f32 = 62.;

type Act = fn(&mut NotebookView, &mut Window, &mut Context<NotebookView>);

impl NotebookView {
    fn render_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let is_busy = self.is_busy();
        let can_change = !self.only_looks;
        let tool = |id: &'static str, sign: &str, words: &'static str, about: SharedString| {
            let hover = c(look.hover);
            row()
                .id(id)
                .role(Role::Button)
                .reachable(cx)
                .aria_label(words)
                .tooltip(hint(about))
                .flex_none()
                .h(u(28.))
                .px(u(9.))
                .gap(u(6.))
                .rounded(u(7.))
                .hover(move |style| style.bg(hover))
                .child(icon(sign, 14., look.muted))
                .child(text(words, 12.5, look.soft))
        };
        let keys = |words: &str, command| hint_of(words, Some(command), cx);
        let line = || div().w(px(1.)).h(u(16.)).mx(u(5.)).bg(c(look.line));
        let add = |kind| cx.listener(move |this, _: &ClickEvent, _, cx| this.add(kind, cx));
        let code = tool(
            "add-code",
            "plus",
            t("Code"),
            keys(t("Add a cell with code"), Command::AddCodeCell),
        )
        .on_click(add(Kind::Code));
        let markdown = tool(
            "add-markdown",
            "plus",
            "Markdown",
            keys(t("Add a cell with text"), Command::AddMarkdownCell),
        )
        .on_click(add(Kind::Markdown));
        let declarations = tool(
            "add-declarations",
            "file-braces",
            t("Declarations"),
            t("Add a cell for functions, types and globals, which stand outside of main").into(),
        )
        .on_click(add(Kind::Declarations));
        let restart = tool(
            "restart",
            "rotate-ccw",
            t("Restart"),
            keys(
                t("Forget the variables. The outputs stay."),
                Command::RestartNotebook,
            ),
        )
        .on_click(cx.listener(|this, _, _, cx| this.restart(cx)));
        let clear = tool(
            "clear",
            "x",
            t("Clear outputs"),
            keys(
                t("Remove all outputs. The variables stay."),
                Command::ClearOutputs,
            ),
        )
        .on_click(cx.listener(|this, _, _, cx| this.clear_outputs(cx)));
        let restore = tool(
            "restore",
            "undo-2",
            t("Undo delete"),
            t("Bring the last removed cell back").into(),
        )
        .on_click(cx.listener(|this, _, _, cx| this.restore(cx)));
        row()
            .id("notebook-bar")
            .h(u(38.))
            .flex_none()
            .px(u(14.))
            .gap(u(2.))
            .overflow_x_scroll()
            .border_b_1()
            .border_color(c(look.edge))
            .when(can_change, |bar| {
                bar.child(code)
                    .child(markdown)
                    .child(declarations)
                    .child(line())
            })
            .when(!is_busy && self.has_session(), |bar| bar.child(restart))
            .when(!is_busy, |bar| bar.child(clear))
            .when(can_change && self.steps.has_removed(), |bar| {
                bar.child(restore)
            })
            .child(div().flex_1())
            .child(self.render_mode(cx))
            .into_any_element()
    }

    fn render_mode(&self, cx: &mut Context<Self>) -> AnyElement {
        let mode = self.mode();
        let this = cx.entity();
        let button = Button::new("mode")
            .ghost()
            .small()
            .dropdown_caret(true)
            .text_size(u(12.5))
            .disabled(self.is_busy() || self.only_looks)
            .tooltip(match mode {
                Mode::Free => t("Free: a cell goes on with the variables of what ran last"),
                Mode::TopToBottom => t("Top to bottom: each run starts again from the first cell"),
            })
            .label(match mode {
                Mode::Free => t("Free"),
                Mode::TopToBottom => t("Top to bottom"),
            });
        button
            .dropdown_menu(move |menu, _, _| {
                let item = |words, other: Mode| {
                    let this = this.clone();
                    menu_item(words)
                        .checked(mode == other)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| this.set_mode(other, cx));
                        })
                };
                menu.label(t("What running a cell does"))
                    .item(item(t("Free: go on with the variables"), Mode::Free))
                    .item(item(
                        t("Top to bottom: start again from the first cell"),
                        Mode::TopToBottom,
                    ))
            })
            .into_any_element()
    }

    fn render_row(
        &mut self,
        row_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = self.visible.get(row_index).copied();
        let page = |content: AnyElement| {
            row()
                .w_full()
                .justify_center()
                .px(u(18.))
                .child(div().w_full().max_w(u(1060.)).child(content))
                .into_any_element()
        };
        let Some((id, index)) = id.and_then(|id| Some((id, self.index_of(id)?))) else {
            let end = row().ps(u(GUTTER)).pt(u(14.)).pb(u(90.)).gap(u(8.)).when(
                !self.only_looks,
                |end| {
                    end.child(self.add_button("end", Kind::Code, self.cells.len(), cx))
                        .child(self.add_button("end", Kind::Markdown, self.cells.len(), cx))
                },
            );
            return page(end.into_any_element());
        };
        let between = row()
            .group("between")
            .h(u(24.))
            .w_full()
            .ps(u(GUTTER))
            .justify_center()
            .when(index > 0 && !self.only_looks, |strip| {
                let buttons = row()
                    .gap(u(8.))
                    .invisible()
                    .group_hover("between", |style| style.visible())
                    .child(self.add_button("between", Kind::Code, index, cx))
                    .child(self.add_button("between", Kind::Markdown, index, cx));
                strip.child(buttons)
            });
        let cell = self.render_cell(id, index, window, cx);
        page(column().child(between).child(cell).into_any_element())
    }

    fn add_button(
        &self,
        place: &'static str,
        kind: Kind,
        at: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let words = if kind == Kind::Code {
            t("Code")
        } else {
            "Markdown"
        };
        let hover = c(look.hover);
        row()
            .id(SharedString::from(format!("{place}-{words}-{at}")))
            .role(Role::Button)
            .reachable(cx)
            .aria_label(t!("Add {words} here", words))
            .h(u(22.))
            .px(u(9.))
            .gap(u(5.))
            .rounded(u(6.))
            .border_1()
            .border_color(c(look.line))
            .bg(c(look.bg))
            .hover(move |style| style.bg(hover))
            .child(icon("plus", 12., look.muted))
            .child(text(words, 12., look.soft))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.insert(at, kind, String::new(), cx);
            }))
            .into_any_element()
    }

    fn render_cell(
        &mut self,
        id: u64,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let is_active = self.active == id;
        let is_rendered = self.is_rendered(&self.cells[index]);
        let is_folded = self.cells[index].is_folded;
        if self.wants_focus == Some(id) {
            self.wants_focus = None;
            let editor = (!is_rendered && !is_folded).then(|| self.make_editor(index, window, cx));
            cx.defer_in(window, move |this, window, cx| match editor {
                // What someone types is for the question or the tour over the notebook.
                _ if window.has_active_dialog(cx) || crate::tour::is_open(cx) => {}
                Some(editor) => editor.update(cx, |editor, cx| editor.focus(window, cx)),
                None => window.focus(&this.focus, cx),
            });
        }
        let content = if is_rendered {
            self.render_page(id, index, cx)
        } else if is_folded {
            self.render_folded(id, index, cx)
        } else {
            let editor = self.make_editor(index, window, cx);
            let name = t!("Cell {index}", index = index + 1);
            let view = self
                .render_editor(&editor, usize::MAX, window, cx)
                .aria_label(name)
                .into_any_element();
            let path = self.path_of_code(id);
            let view = debug_marks::around(view, &editor, path.clone(), cx);
            let is_quiet = debug_marks::is_paused(cx);
            let view = coverage::around(view, &editor, path.clone(), is_quiet, cx);
            let view = profiler::around(view, &editor, path, is_quiet, cx);
            let view = vim::around(view, &editor, cx);
            together::around(view, &editor, cx)
        };
        let is_plain = is_rendered && !is_active;
        let label = (self.cells[index].kind == Kind::Declarations && !is_folded)
            .then(|| text(t(OUTSIDE), 11., look.hint).px(u(14.)).pt(u(7.)));
        let block = column()
            .id(("cell", id))
            .track_focus(&self.cells[index].focus)
            .w_full()
            .rounded(u(10.))
            .border_1()
            .border_color(match (is_active, is_plain) {
                (true, _) => c(look.accent).opacity(0.55),
                (_, true) => transparent_black(),
                _ => c(look.edge),
            })
            .when(!is_rendered, |block| block.bg(c(look.bg)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.choose(id, cx)),
            )
            .children(label)
            .child(content)
            .children(self.render_output(id, index, window, cx))
            .children(self.render_input(id, window, cx));
        // A border is drawn over everything inside of it, so the buttons are beside the block.
        let block = div()
            .group("cell")
            .relative()
            .flex_1()
            .min_w_0()
            .child(block)
            .when(!self.only_looks, |block| {
                block.child(self.render_tools(id, index, is_active, cx))
            });
        row()
            .items_start()
            .child(self.render_gutter(id, index, cx))
            .child(block)
            .into_any_element()
    }

    /// The button that runs the cell and the number of its last run, or the button
    /// that opens and closes a chapter.
    fn render_gutter(&self, id: u64, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let gutter = column()
            .w(u(GUTTER))
            .flex_none()
            .items_center()
            .pt(u(5.))
            .gap(u(2.));
        let cell = &self.cells[index];
        if cell.kind == Kind::Markdown {
            let starts = chapters::heading(&cell.source(cx)).is_some();
            if !starts || cell.is_edited {
                return gutter.into_any_element();
            }
            let (sign, words) = if cell.is_closed {
                ("chevron-right", t("Show the cells of this chapter"))
            } else {
                ("chevron-down", t("Hide the cells of this chapter"))
            };
            let button = icon_button(("chapter", id), sign, words, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.close_chapter(id, cx)));
            return gutter.child(button).into_any_element();
        }
        let is_waiting = self.is_waiting(id);
        let runs = is_waiting && self.is_running();
        let words = match (runs, self.mode()) {
            (true, _) => t("Stop"),
            (_, Mode::Free) => t("Run this cell"),
            (_, Mode::TopToBottom) => t("Run from the first cell to this one"),
        };
        let hover = c(look.hover);
        let (sign, color) = match (runs, is_waiting) {
            (true, _) => ("square", look.bad),
            (_, true) => ("clock", look.accent),
            _ if self.is_busy() => ("play", look.hint),
            _ => ("play", look.accent),
        };
        let command = if runs {
            Command::Stop
        } else {
            Command::RunCell
        };
        let button = row()
            .id(("run", id))
            .role(Role::Button)
            .reachable(cx)
            .aria_label(words)
            .tooltip(hint(hint_of(words, Some(command), cx)))
            .justify_center()
            .size(u(28.))
            .rounded(u(8.))
            .hover(move |style| style.bg(hover))
            .child(icon(sign, 15., color))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.is_running() {
                    return this.stop();
                }
                this.active = id;
                this.run_chosen(false, window, cx);
            }));
        let number = match self.number(index, cx) {
            _ if is_waiting => "*".to_owned(),
            Some(number) => number.to_string(),
            None => " ".to_owned(),
        };
        gutter
            .child(button)
            .child(
                text(format!("[{number}]"), 11., look.hint)
                    .font(look.code_font.clone())
                    .id(("number", id))
                    .tooltip(hint(t("When it ran last in this session"))),
            )
            .into_any_element()
    }

    fn render_tools(
        &self,
        id: u64,
        index: usize,
        is_active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let cell = &self.cells[index];
        let button = |name: &'static str, sign: &str, words: &str, act: Act| {
            icon_button((name, id), sign, words, cx)
                .size(u(25.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.active = id;
                    act(this, window, cx);
                }))
        };
        let markdown = (cell.kind == Kind::Markdown).then(|| {
            if cell.is_edited {
                button("page", "check", t("Show as a page"), |this, window, cx| {
                    this.edit_markdown(this.active, false, window, cx);
                })
            } else {
                button(
                    "text",
                    "pencil",
                    t("Change the text"),
                    |this, window, cx| {
                        this.edit_markdown(this.active, true, window, cx);
                    },
                )
            }
        });
        let this = cx.entity();
        let menu = Button::new(("more", id))
            .ghost()
            .xsmall()
            .child(icon("ellipsis", 15., look.muted))
            .tooltip(t("More"))
            .dropdown_menu(move |menu, _, cx| Self::menu(&this, id, menu, cx));
        row()
            .absolute()
            .top(u(-15.))
            .end(u(10.))
            .h(u(29.))
            .px(u(3.))
            .rounded(u(8.))
            .border_1()
            .border_color(c(look.line))
            .bg(look.floating())
            // Clicks here must not reach the text below.
            .occlude()
            .when(!is_active, |tools| {
                tools
                    .invisible()
                    .group_hover("cell", |style| style.visible())
            })
            .children(markdown)
            .child(button("up", "arrow-up", t("Move up"), |this, _, cx| {
                this.move_cell(false, cx);
            }))
            .child(button(
                "down",
                "arrow-down",
                t("Move down"),
                |this, _, cx| {
                    this.move_cell(true, cx);
                },
            ))
            .child(button("copy", "copy", t("Duplicate"), |this, _, cx| {
                this.duplicate(cx);
            }))
            .child(button("remove", "trash", t("Delete"), |this, _, cx| {
                this.remove(cx);
            }))
            .child(menu)
            .into_any_element()
    }

    fn menu(this: &Entity<Self>, id: u64, menu: PopupMenu, cx: &App) -> PopupMenu {
        let item = |words: &'static str, act: Act| {
            let this = this.clone();
            menu_item(words).on_click(move |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.active = id;
                    act(this, window, cx);
                });
            })
        };
        let read = this.read(cx);
        let Some(cell) = read.index_of(id).map(|index| &read.cells[index]) else {
            return menu;
        };
        let (kind, is_folded) = (cell.kind, cell.is_folded);
        let mut menu = menu
            .label(t("Kind of cell"))
            .item(
                item(t("Code"), |this, _, cx| this.convert(Kind::Code, cx))
                    .checked(kind == Kind::Code),
            )
            .item(
                item(t("Declarations"), |this, _, cx| {
                    this.convert(Kind::Declarations, cx);
                })
                .checked(kind == Kind::Declarations),
            )
            .item(
                item("Markdown", |this, _, cx| this.convert(Kind::Markdown, cx))
                    .checked(kind == Kind::Markdown),
            )
            .separator()
            .item(item(t("Insert code above"), |this, _, cx| {
                this.insert(this.at(), Kind::Code, String::new(), cx);
            }))
            .item(item(t("Insert code below"), |this, _, cx| {
                this.add(Kind::Code, cx);
            }));
        if kind.runs() {
            let fold = if is_folded {
                t("Show the code")
            } else {
                t("Hide the code")
            };
            menu = menu
                .separator()
                .item(
                    item(t("Run all to this cell"), |this, _, cx| {
                        this.run_through(cx)
                    })
                    .disabled(read.is_busy()),
                )
                .item(
                    item(t("Debug cell"), |this, _, cx| this.debug_chosen(cx))
                        .disabled(read.is_busy()),
                )
                .item(item(fold, |this, _, cx| this.fold(this.active, cx)))
                .item(
                    item(t("Clear output"), |this, _, cx| {
                        this.clear_output(this.active, cx);
                    })
                    .disabled(cell.output.is_none()),
                );
        }
        menu
    }

    fn render_page(&self, id: u64, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let cell = &self.cells[index];
        let source = cell.source(cx);
        let content = if source.trim().is_empty() {
            text(t("Double-click to write something"), 13.5, look.hint).into_any_element()
        } else {
            let folder = self.path.parent().map(std::path::Path::to_owned);
            markdown::page(("page", id), source, folder, cx).into_any_element()
        };
        let hidden = cell.is_closed.then(|| {
            let count = self.chapters(cx).get(index).map_or(0, |place| place.inside);
            let words = plural(count, "{count} hidden cell", "{count} hidden cells", &[]);
            row()
                .id(("hidden", id))
                .role(Role::Button)
                .aria_label(words.clone())
                .reachable(cx)
                .pt(u(6.))
                .child(text(words, 12., look.accent))
                .on_click(cx.listener(move |this, _, _, cx| this.close_chapter(id, cx)))
        });
        div()
            .id(("shown", id))
            .px(u(14.))
            .py(u(8.))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.edit_markdown(id, true, window, cx);
                } else if event.click_count() == 1 {
                    window.focus(&this.focus, cx);
                }
            }))
            .child(content)
            .children(hidden)
            .into_any_element()
    }

    fn render_folded(&self, id: u64, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let source = self.cells[index].source(cx);
        let first = source.lines().find(|line| !line.trim().is_empty());
        let words = plural(source.lines().count(), "{count} line", "{count} lines", &[]);
        row()
            .id(("folded", id))
            .role(Role::Button)
            .aria_label(words.clone())
            .reachable(cx)
            .h(u(36.))
            .px(u(12.))
            .gap(u(8.))
            .overflow_hidden()
            .child(icon("chevron-right", 14., look.muted))
            .child(text(words, 12., look.muted))
            .child(
                text(first.unwrap_or("").trim().to_owned(), 12.5, look.hint)
                    .font(look.code_font.clone())
                    .truncate(),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.fold(id, cx)))
            .into_any_element()
    }

    /// An editor as high as its text, up to a number of rows.
    fn render_editor(
        &self,
        editor: &Entity<EditorState>,
        most: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Editor {
        let count = |editor: &EditorState| {
            // Before it was drawn once, nothing is known about wrapped lines.
            let lines = editor.text().lines_len();
            match editor.line_height() {
                Some(_) => editor.display_map().display_row_count().max(1),
                None => lines.max(1),
            }
        };
        let read = editor.read(cx);
        let rows = count(read);
        let high = read
            .line_height()
            .unwrap_or((cx.theme().mono_font_size * 1.5).round());
        // The editor keeps this much room above and below its text.
        let around = Size::Medium.input_py() * 2.;
        let height = high * rows.min(most) as f32 + around;
        let drawn = editor.clone();
        // Only drawing it tells where its lines wrap.
        cx.on_next_frame(window, move |_, _, cx| {
            if count(drawn.read(cx)) != rows {
                cx.notify();
            }
        });
        Editor::new(editor)
            .appearance(false)
            .readonly(self.only_looks)
            .bordered(false)
            .font(look(cx).code_font.clone())
            .h(height)
            .context_menu({
                let (is_code, editor) = (self.is_in_code(editor), editor.clone());
                move |menu, _, cx| crate::workbench::editor_menu(menu, &editor, is_code, None, cx)
            })
    }

    fn render_output(
        &mut self,
        id: u64,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let look = look(cx).clone();
        let shown = self.show_output(index, window, cx);
        let folder = self.folder();
        let Drawings { charts, pictures } = self.cells[index].drawings(&folder, cx);
        let cell = &self.cells[index];
        let output = cell.output.as_ref()?;
        let has_more = !(charts.is_empty() && pictures.is_empty() && cell.sounds.is_empty());
        if shown.is_none() && !has_more {
            return None;
        }
        let is_hidden = cell.hides_output;
        let note = self.output_note(cell);
        let toggle = icon_button(
            ("toggle-output", id),
            if is_hidden {
                "chevron-right"
            } else {
                "chevron-down"
            },
            if is_hidden {
                t("Show the output")
            } else {
                t("Hide the output")
            },
            cx,
        )
        .size(u(22.))
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(index) = this.index_of(id) {
                this.cells[index].hides_output ^= true;
                cx.notify();
            }
        }));
        let through = (self.active == id && !cell.is_fresh && !self.is_busy()).then(|| {
            row()
                .id(("through", id))
                .role(Role::Button)
                .reachable(cx)
                .aria_label(t("Run all to this cell"))
                .tooltip(hint(t(
                    "Start again and run everything from the first cell to this one",
                )))
                .gap(u(5.))
                .child(icon("play", 11., look.accent))
                .child(text(t("Run all to this cell"), 12., look.accent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active = id;
                    this.run_through(cx);
                }))
        });
        let head = (note.is_some() || is_hidden || through.is_some()).then(|| {
            row()
                .gap(u(12.))
                .ps(u(12.))
                .pe(u(34.))
                .pt(u(7.))
                .pb(u(if is_hidden { 7. } else { 0. }))
                .children(note.map(|words| text(words, 12., look.hint)))
                .when(is_hidden, |head| {
                    head.child(text(t("Output hidden"), 12., look.hint))
                })
                .children(through)
        });
        let is_old = output.stale;
        let color = if output.error { look.bad } else { look.fg };
        let body = shown.filter(|_| !is_hidden).map(|shown| {
            div().when(is_old, |body| body.opacity(0.6)).child(
                self.render_editor(&shown, MOST_ROWS, window, cx)
                    .readonly(true)
                    .text_color(c(color))
                    .aria_label(t!("Output of cell {index}", index = index + 1)),
            )
        });
        let more = (has_more && !is_hidden).then(|| {
            column()
                .items_start()
                .gap(u(14.))
                .ps(u(12.))
                // Below the button that hides the output, or beside it.
                .pe(u(if body.is_some() { 12. } else { 36. }))
                .py(u(10.))
                .when(is_old, |more| more.opacity(0.6))
                .children(charts)
                .children(pictures)
                .children(cell.sounds.clone())
        });
        let output = column()
            .relative()
            .border_t_1()
            .border_color(c(look.edge))
            .bg(c(look.cell))
            .rounded_b(u(9.))
            .children(head)
            .children(body)
            .children(more)
            .child(div().absolute().top(u(5.)).end(u(6.)).child(toggle));
        Some(output.into_any_element())
    }

    /// Why an output may not fit to the code.
    fn output_note(&self, cell: &Cell) -> Option<&'static str> {
        let output = cell.output.as_ref()?;
        if self.is_waiting(cell.id) && cell.is_fresh {
            None
        } else if !cell.is_fresh {
            Some(t("From the last time"))
        } else if output.stale {
            Some(t("From before the change"))
        } else {
            None
        }
    }

    /// Where people type for a running program.
    fn render_input(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.asks_in(cx) != Some(id) {
            return None;
        }
        if std::mem::take(&mut self.wants_input) {
            let input = self.input.clone();
            cx.defer_in(window, move |_, window, cx| {
                input.update(cx, |input, cx| input.focus(window, cx));
            });
        }
        let look = look(cx).clone();
        let end = icon_button(
            "end-input",
            "circle-check",
            t("Nothing more to type: the program reaches the end of its input"),
            cx,
        )
        .on_click(cx.listener(|this, _, _, cx| this.end_input(cx)));
        let field = row()
            .border_t_1()
            .border_color(c(look.edge))
            .ps(u(12.))
            .pe(u(6.))
            .h(u(38.))
            .gap(u(8.))
            .child(icon("keyboard", 15., look.accent))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.input)
                        .appearance(false)
                        .bordered(false)
                        .font(look.code_font.clone()),
                ),
            )
            .child(end);
        Some(field.into_any_element())
    }

    /// At the edge of a cell, the arrow keys go on to the next one.
    fn on_arrow(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave_at_edge(down, window, cx) {
            cx.stop_propagation();
        }
    }

    /// To the next cell, if the cursor is on the last line of this one. Says whether it
    /// did.
    pub fn leave_at_edge(
        &mut self,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.editor(cx) else {
            return false;
        };
        let read = editor.read(cx);
        if !read.focus_handle(cx).is_focused(window) || read.selections().len() > 1 {
            return false;
        }
        let map = read.display_map();
        let row = map.offset_to_display_row(read.cursor(), false);
        let is_edge = if down {
            row + 1 >= map.display_row_count()
        } else {
            row == 0
        };
        is_edge && self.step_out(down, window, cx)
    }

    /// Keys while a page of Markdown is chosen, which has no cursor.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let is_here = self.focus.is_focused(window)
            || self.cells.iter().any(|cell| cell.focus.is_focused(window));
        if event.keystroke.key == "escape" && self.finder.is_open() {
            cx.stop_propagation();
            return self.close_finder(window, cx);
        }
        let modifiers = event.keystroke.modifiers;
        if !is_here || modifiers.alt || modifiers.shift {
            return;
        }
        match event.keystroke.key.as_str() {
            // With Ctrl too, as in a file.
            "home" => self.go_to(0, cx),
            "end" => self.go_to(self.cells.len() - 1, cx),
            _ if modifiers.modified() => return,
            "up" => drop(self.step_out(false, window, cx)),
            "down" => drop(self.step_out(true, window, cx)),
            "enter" => {
                let at = self.at();
                if self.is_rendered(&self.cells[at]) {
                    self.edit_markdown(self.active, true, window, cx);
                } else {
                    self.go_to(at, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for NotebookView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.asks_in(cx).is_none() && self.input.focus_handle(cx).is_focused(window) {
            // The field is gone, and the keys must go somewhere.
            cx.defer_in(window, |this, window, cx| window.focus(&this.focus, cx));
        }
        if self.mistake.is_some() {
            cx.defer_in(window, |this, window, cx| this.go_to_mistake(window, cx));
        }
        let look: Look = look(cx).clone();
        let rows = list(
            self.list.clone(),
            cx.processor(|this, index, window, cx| this.render_row(index, window, cx)),
        );
        let scroll = self.scroll(cx);
        let has_map = settings(cx).editor.minimap;
        let map = has_map.then(|| map(cx.entity(), scroll.clone(), cx));
        let rows = row()
            .items_stretch()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(rows.size_full())
                    .vertical_scrollbar(&scroll),
            )
            .children(map);
        column()
            .id("notebook")
            .key_context("Notebook")
            .track_focus(&self.focus)
            .size_full()
            .bg(c(look.bg))
            .capture_action(cx.listener(Self::on_undo))
            .capture_action(cx.listener(Self::on_redo))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                this.on_arrow(false, window, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                this.on_arrow(true, window, cx);
            }))
            .on_key_down(cx.listener(Self::on_key))
            .child(self.render_bar(cx))
            .children(self.render_finder(cx))
            .child(rows)
    }
}
