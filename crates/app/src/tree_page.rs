//! A JSON file as a tree. It only shows the file; changes happen in the text.

use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use clover_formats::json::{Kind, Node, Problem, Style, Tree};
use clover_formats::position;
use clover_words::{plural, t};
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u};
use crate::pages::{self, PAUSE, PageEvent};
use crate::widgets::Reachable as _;
use crate::widgets::menu_item;
use crate::widgets::{
    code_icon, code_row, column, hint, icon, icon_button, main_button, paragraph, row, text,
};

/// How many rows a file shows when it opens.
const FIRST_ROWS: usize = 200;
/// Longer values are cut. The text has all of them.
const LONGEST: usize = 400;
const ROW: f32 = 24.;

/// Why there is no tree.
#[derive(Debug, PartialEq, Eq)]
enum Missing {
    Wrong {
        message: String,
        line: u32,
        column: u32,
    },
    TooLarge(String),
}

pub struct TreePage {
    editor: Entity<EditorState>,
    style: Style,
    /// Nothing until the file was read.
    tree: Option<Result<Arc<Tree>, Missing>>,
    /// The last one that could be read, so that a mistake while typing doesn't
    /// close everything.
    last: Option<Arc<Tree>>,
    open: HashSet<u32>,
    rows: Vec<u32>,
    /// The row that makes the list as wide as it is.
    widest: Option<usize>,
    selected: u32,
    field: Entity<InputState>,
    found: Vec<u32>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    reading: Option<Task<()>>,
    _changes: [Subscription; 2],
}

impl EventEmitter<PageEvent> for TreePage {}

impl Focusable for TreePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// VS Code allows comments in its own files, which end with `.json` too.
pub fn style_of(path: &Path) -> Style {
    let is_relaxed = path.extension().is_some_and(|end| end == "jsonc")
        || path
            .parent()
            .is_some_and(|folder| folder.ends_with(".vscode"));
    if is_relaxed {
        Style::Relaxed
    } else {
        Style::Strict
    }
}

fn read(source: String, style: Style) -> Result<Arc<Tree>, Missing> {
    // The tree takes the text, but a mistake has to be found in it.
    let kept = source.clone();
    Tree::read(source, style)
        .map(Arc::new)
        .map_err(|problem| match problem {
            Problem::Wrong { message, at } => {
                let (line, column) = position(&kept, at);
                Missing::Wrong {
                    message,
                    line,
                    column,
                }
            }
            Problem::TooLarge(message) => Missing::TooLarge(message),
        })
}

impl TreePage {
    pub fn new(
        editor: Entity<EditorState>,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(t("Find")));
        let changes = [
            cx.subscribe(&editor, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read(PAUSE, cx);
                }
            }),
            cx.subscribe(&field, |this, _, event, cx| match event {
                InputEvent::Change => {
                    this.search(cx);
                    this.go_to_found(None, cx);
                }
                InputEvent::PressEnter { shift, .. } => this.go_to_found(Some(!shift), cx),
                _ => {}
            }),
        ];
        let mut this = Self {
            editor,
            style: style_of(path),
            tree: None,
            last: None,
            open: HashSet::new(),
            rows: Vec::new(),
            widest: None,
            selected: 0,
            field,
            found: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            reading: None,
            _changes: changes,
        };
        this.read(Duration::ZERO, cx);
        this
    }

    pub fn field(&self) -> Entity<InputState> {
        self.field.clone()
    }

    pub fn moved(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.style = style_of(path);
        self.read(Duration::ZERO, cx);
    }

    fn read(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let style = self.style;
        self.reading = Some(cx.spawn(async move |this, cx| {
            if !pause.is_zero() {
                cx.background_executor().timer(pause).await;
            }
            let source = this.update(cx, |this, cx| this.editor.read(cx).text().to_string());
            let Ok(source) = source else { return };
            let tree = cx.background_spawn(async move { read(source, style) });
            let tree = tree.await;
            let _ = this.update(cx, |this, cx| this.take(tree, cx));
        }));
    }

    fn take(&mut self, tree: Result<Arc<Tree>, Missing>, cx: &mut Context<Self>) {
        if let Ok(tree) = &tree {
            (self.open, self.selected) = match &self.last {
                Some(last) => {
                    let mut open = last.follow(&self.open, tree);
                    open.retain(|number| tree.node(*number).count > 0);
                    let same = last.follow(&HashSet::from([self.selected]), tree);
                    (open, same.into_iter().next().unwrap_or(0))
                }
                None => (tree.first_open(FIRST_ROWS), 0),
            };
            self.last = Some(tree.clone());
        }
        self.tree = Some(tree);
        self.search(cx);
        self.arrange(cx);
    }

    fn tree(&self) -> Option<&Arc<Tree>> {
        self.tree.as_ref()?.as_ref().ok()
    }

    /// Lists the rows again after something was opened or closed.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        self.rows = self.tree().map_or(Vec::new(), |tree| tree.rows(&self.open));
        self.widest = self.tree().and_then(|tree| {
            let rows = self.rows.iter().enumerate();
            let widest = rows.max_by_key(|(_, number)| letters(tree.node(**number)));
            widest.map(|(row, _)| row)
        });
        // What is around a closed value is still there.
        if let Some(tree) = self.tree().cloned()
            && self.row_of(self.selected).is_none()
        {
            let around = tree.around(self.selected);
            let seen = around.into_iter().find(|it| self.row_of(*it).is_some());
            self.selected = seen.unwrap_or(0);
        }
        cx.notify();
    }

    fn row_of(&self, number: u32) -> Option<usize> {
        self.rows.binary_search(&number).ok()
    }

    fn set_open(&mut self, number: u32, is_open: bool, cx: &mut Context<Self>) {
        let has_inside = self.tree().is_some_and(|tree| tree.node(number).count > 0);
        if has_inside && is_open {
            self.open.insert(number);
        } else {
            self.open.remove(&number);
        }
        self.arrange(cx);
    }

    fn select_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let row = row.min(last);
        self.selected = self.rows[row];
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let words = self.field.read(cx).value().to_string();
        self.found = self.tree().map_or(Vec::new(), |tree| tree.find(&words));
        cx.notify();
    }

    /// To the next one or the one before, or without a direction to the first
    /// from here on.
    fn go_to_found(&mut self, forward: Option<bool>, cx: &mut Context<Self>) {
        let (Some(tree), Some(last)) = (self.tree().cloned(), self.found.len().checked_sub(1))
        else {
            return;
        };
        let at = match forward {
            None => self.found.partition_point(|it| *it < self.selected),
            Some(true) => self.found.partition_point(|it| *it <= self.selected),
            Some(false) => {
                let before = self.found.partition_point(|it| *it < self.selected);
                before.checked_sub(1).unwrap_or(last)
            }
        };
        // After the last comes the first again.
        let number = self.found[if at > last { 0 } else { at }];
        self.open.extend(tree.around(number));
        self.selected = number;
        self.arrange(cx);
        if let Some(row) = self.row_of(number) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    fn show_in_text(&self, number: u32, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        let (line, column) = position(tree.source(), tree.node(number).text.start);
        cx.emit(PageEvent::GoTo(line, column));
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.key == "escape" && !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
            return cx.stop_propagation();
        }
        let held = keys.modifiers;
        if held.alt || held.shift || !self.focus.is_focused(window) {
            return;
        }
        let (Some(tree), Some(row)) = (self.tree().cloned(), self.row_of(self.selected)) else {
            return;
        };
        if held.secondary(cx) && keys.key == "c" {
            let value = tree.text(self.selected).to_owned();
            cx.write_to_clipboard(ClipboardItem::new_string(value));
            return cx.stop_propagation();
        }
        if held.control || held.platform {
            return;
        }
        let node = tree.node(self.selected);
        let is_open = self.open.contains(&self.selected);
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        let page = (height / u(ROW).to_pixels(window.rem_size())) as usize;
        let page = page.saturating_sub(1).max(1);
        match keys.key.as_str() {
            "up" => self.select_row(row.saturating_sub(1), cx),
            "down" => self.select_row(row + 1, cx),
            "pageup" => self.select_row(row.saturating_sub(page), cx),
            "pagedown" => self.select_row(row + page, cx),
            "home" => self.select_row(0, cx),
            "end" => self.select_row(self.rows.len(), cx),
            "right" if is_open => self.select_row(row + 1, cx),
            "right" => self.set_open(self.selected, true, cx),
            "left" if is_open => self.set_open(self.selected, false, cx),
            "left" => {
                let around = self.row_of(node.parent);
                self.select_row(around.unwrap_or(0), cx);
            }
            "enter" | "space" if node.count > 0 => {
                self.set_open(self.selected, !is_open, cx);
            }
            "enter" => self.show_in_text(self.selected, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn menu(this: &WeakEntity<Self>, number: u32, menu: PopupMenu, cx: &App) -> PopupMenu {
        let Some(tree) = this
            .upgrade()
            .and_then(|this| this.read(cx).tree().cloned())
        else {
            return menu;
        };
        let copy = |label: &'static str, words: String| {
            menu_item(label).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(words.clone()));
            })
        };
        let path = tree.path(number);
        let key = tree.key(number);
        let name = key.map(|key| key[1..key.len() - 1].to_owned());
        let shown = this.clone();
        menu.item(menu_item(t("Show in the text")).on_click(move |_, _, cx| {
            let _ = shown.update(cx, |this, cx| this.show_in_text(number, cx));
        }))
        .separator()
        .item(copy(t("Copy value"), tree.text(number).to_owned()))
        .when_some(name, |menu, name| menu.item(copy(t("Copy name"), name)))
        .when(!path.is_empty(), |menu| {
            menu.item(copy(t("Copy path"), path))
        })
    }

    fn render_row(&self, row_: usize, cx: &mut Context<Self>) -> AnyElement {
        let (Some(tree), Some(&number)) = (self.tree(), self.rows.get(row_)) else {
            return div().into_any_element();
        };
        let look = look(cx);
        let node = tree.node(number);
        let is_open = self.open.contains(&number);
        let is_selected = number == self.selected;
        let is_group = matches!(node.kind, Kind::Object | Kind::Array);
        let is_found = self.found.binary_search(&number).is_ok();
        let name = match tree.key(number) {
            Some(key) => Some((key.to_owned(), look.func)),
            None if tree.is_in_array(number) => Some((node.index.to_string(), look.muted)),
            None => None,
        };
        let (value, color) = match node.kind {
            Kind::Object => (inside(["{", "}"], node.count), look.muted),
            Kind::Array => (inside(["[", "]"], node.count), look.muted),
            Kind::Text => (short(tree.text(number)), look.string),
            Kind::Number | Kind::Word => (short(tree.text(number)), look.number),
        };
        let hover = c(look.hover);
        let label = match &name {
            Some((name, _)) => format!("{name}: {value}"),
            None => value.clone(),
        };
        let arrow = if is_open {
            "chevron-down"
        } else {
            "chevron-right"
        };
        let arrow = (node.count > 0).then(|| code_icon(arrow, 13., look.hint));
        let part = |words: String, color| text(words, 13., color).font(look.code_font.clone());
        let this = cx.weak_entity();
        code_row()
            .id(("value", number as usize))
            .h(u(ROW))
            .min_w_full()
            .flex_none()
            .pl(u(10. + f32::from(node.depth) * 18.))
            .pr(u(16.))
            .role(Role::TreeItem)
            .aria_label(label)
            .aria_expanded(is_open)
            .when(is_selected, |row| row.bg(c(look.pick)))
            .when(!is_selected, |row| row.hover(move |style| style.bg(hover)))
            .child(code_row().w(u(20.)).flex_none().children(arrow))
            .child(
                code_row()
                    .flex_none()
                    .rounded(u(3.))
                    .when(is_found, |row| row.bg(c(look.accent).opacity(0.22)))
                    .children(name.map(|(name, color)| {
                        code_row()
                            .child(part(name, color))
                            .child(part(": ".into(), look.muted))
                    }))
                    .child(part(value, color)),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.selected = number;
                if is_group {
                    let is_open = this.open.contains(&number);
                    this.set_open(number, !is_open, cx);
                } else if event.click_count() == 2 {
                    this.show_in_text(number, cx);
                }
                cx.notify();
            }))
            .context_menu(move |menu, _, cx| Self::menu(&this, number, menu, cx))
            .into_any_element()
    }

    fn render_bar(&self, tree: &Arc<Tree>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let path = tree.path(self.selected);
        let copied = path.clone();
        let words = self.field.read(cx).value();
        let count = match self.found.len() {
            _ if words.is_empty() => None,
            0 => Some(t("Nothing found").to_owned()),
            all => {
                let at = self.found.binary_search(&self.selected);
                Some(at.map_or_else(
                    |_| all.to_string(),
                    |at| t!("{index} of {all}", index = at + 1, all),
                ))
            }
        };
        let every = tree.clone();
        pages::bar(cx)
            .child(row().flex_1().min_w_0().when(!path.is_empty(), |bar| {
                bar.child(
                    text(path, 12.5, look.soft)
                        .font(look.code_font.clone())
                        .id("path-of-value")
                        .role(Role::Button)
                        .aria_description(t("Copy the path"))
                        .reachable(cx)
                        .truncate()
                        .cursor_pointer()
                        .tooltip(hint(t("Copy the path")))
                        .on_click(move |_, _, cx| {
                            let path = ClipboardItem::new_string(copied.clone());
                            cx.write_to_clipboard(path);
                        }),
                )
            }))
            .children(count.map(|count| text(count, 12., look.muted).flex_none()))
            .child(pages::finder(&self.field))
            .child(
                icon_button("open-all", "chevrons-up-down", t("Open all"), cx).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.open = every.all_open();
                        this.arrange(cx);
                    }),
                ),
            )
            .child(
                icon_button("close-all", "chevrons-down-up", t("Close all"), cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.open.clear();
                        this.arrange(cx);
                    }),
                ),
            )
    }

    fn render_missing(missing: &Missing, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let (title, words, button, place) = match missing {
            Missing::Wrong {
                message,
                line,
                column,
            } => (
                t("This is not valid JSON"),
                t!(
                    "Line {line}, column {column}: {message}.",
                    line,
                    column,
                    message
                ),
                t("Go to the mistake"),
                (*line, *column),
            ),
            Missing::TooLarge(message) => (
                t("This file is too large for the tree"),
                t!("{message} You can still read and edit it as text.", message),
                t("Show the text"),
                (1, 1),
            ),
        };
        let go =
            main_button("go-to-text", "", button, cx).on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(PageEvent::GoTo(place.0, place.1));
            }));
        column()
            .size_full()
            .p(u(24.))
            .gap(u(12.))
            .items_center()
            .justify_center()
            .child(icon("triangle-alert", 28., look.warn))
            .child(text(title, 15., look.fg).font_weight(FontWeight::SEMIBOLD))
            .child(paragraph(words, 13., look.muted).text_center())
            .child(go)
    }
}

/// About how many letters wide the row of a value is.
fn letters(node: &Node) -> usize {
    let name = node.key.as_ref().map_or(0, Range::len);
    let value = match node.kind {
        Kind::Object | Kind::Array => 12,
        _ => node.text.len().min(LONGEST),
    };
    usize::from(node.depth) * 2 + name + value
}

/// What a closed object or array has, such as `{ 3 fields }`.
fn inside([start, end]: [&str; 2], count: u32) -> String {
    let count = count as usize;
    let words = match (count, start) {
        (0, _) => return format!("{start} {end}"),
        (_, "{") => plural(count, "{count} field", "{count} fields", &[]),
        _ => plural(count, "{count} item", "{count} items", &[]),
    };
    format!("{start} {words} {end}")
}

fn short(value: &str) -> String {
    match value.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &value[..end]),
        None => value.to_owned(),
    }
}

impl Render for TreePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.tree {
            None => div().into_any_element(),
            Some(Err(missing)) => Self::render_missing(missing, cx).into_any_element(),
            Some(Ok(tree)) => {
                let tree = tree.clone();
                let list = uniform_list(
                    "values",
                    self.rows.len(),
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range.map(|row| this.render_row(row, cx)).collect()
                    }),
                )
                .with_width_from_item(self.widest)
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                .track_scroll(&self.scroll)
                .size_full();
                column()
                    .size_full()
                    .child(self.render_bar(&tree, cx))
                    .child(div().flex_1().min_h_0().py(u(6.)).child(list))
                    .into_any_element()
            }
        };
        div()
            .id("tree-page")
            .size_full()
            .track_focus(&self.focus)
            .role(Role::Tree)
            .aria_label(t("Tree"))
            .on_key_down(cx.listener(Self::on_key))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn allows_comments_where_vs_code_does() {
        assert_eq!(style_of(Path::new("a/.vscode/tasks.json")), Style::Relaxed);
        assert_eq!(style_of(Path::new("a/tasks.jsonc")), Style::Relaxed);
        assert_eq!(style_of(Path::new("a/vscode/tasks.json")), Style::Strict);
    }

    #[test]
    fn says_where_the_mistake_is() {
        let missing = read("{\n  \"é\": x\n}".into(), Style::Strict).unwrap_err();
        assert!(matches!(
            missing,
            Missing::Wrong {
                line: 2,
                column: 8,
                ..
            }
        ));
    }

    #[test]
    fn writes_short_rows() {
        assert_eq!(inside(["{", "}"], 0), "{ }");
        assert_eq!(inside(["[", "]"], 1), "[ 1 item ]");
        assert_eq!(inside(["[", "]"], 20), "[ 20 items ]");
        assert_eq!(short("é"), "é");
        assert_eq!(short(&"é".repeat(500)).chars().count(), LONGEST + 1);
    }
}
