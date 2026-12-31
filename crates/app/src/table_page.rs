//! A CSV file as a table. It only shows the file; changes happen in the text.

use std::sync::Arc;
use std::time::Duration;

use clover_formats::table::{Column, Separator, Table};
use clover_words::{plural, t};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::table::{
    self, ColumnSort, DataTable, TableDelegate, TableEvent, TableState,
};
use gpui_kit::component::{FocusableExt, Sizable, Size};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u, zoom};
use crate::pages::{self, PAUSE, PageEvent};
use crate::widgets::menu_item;
use crate::widgets::{Reachable, column, hint, icon, icon_button, paragraph, row, text};

const ROW: f32 = 28.;
const LETTERS: f32 = 13.;
/// How wide a letter of a code font is, compared with its height.
const LETTER: f32 = 0.61;
/// Longer values are cut in the table and whole below it.
const WIDEST: usize = 40;
const LONGEST: usize = 20_000;

/// What was read, with everything that takes a while for a long file.
struct Read {
    table: Table,
    columns: Vec<Column>,
    separator: Separator,
    has_names: bool,
    uneven: Vec<usize>,
}

impl Read {
    fn new(source: String, separator: Option<Separator>, has_names: Option<bool>) -> Self {
        let separator = separator.unwrap_or_else(|| Separator::of(&source));
        let table = Table::read(source, separator);
        let has_names = has_names.unwrap_or_else(|| table.has_names()) && !table.is_empty();
        Self {
            columns: table.columns(has_names),
            uneven: table.uneven(),
            table,
            separator,
            has_names,
        }
    }

    /// How many rows there are without the names.
    fn len(&self) -> usize {
        self.table.len() - usize::from(self.has_names)
    }
}

/// The rows as the table of the toolkit asks for them. Its first column has the
/// numbers of the lines.
struct Rows {
    page: WeakEntity<TablePage>,
    read: Option<Arc<Read>>,
    /// The rows that are shown, in their order.
    shown: Vec<usize>,
    words: String,
    sort: Option<(usize, bool)>,
}

pub struct TablePage {
    editor: Entity<EditorState>,
    rows: Entity<TableState<Rows>>,
    field: Entity<InputState>,
    /// What someone chose instead of what was found.
    separator: Option<Separator>,
    has_names: Option<bool>,
    reading: Option<Task<()>>,
    arranging: Option<Task<()>>,
    _changes: [Subscription; 3],
}

impl EventEmitter<PageEvent> for TablePage {}

impl Focusable for TablePage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.rows.focus_handle(cx)
    }
}

impl TablePage {
    pub fn new(editor: Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(t("Filter rows")));
        let page = cx.weak_entity();
        let rows = cx.new(|cx| {
            let rows = Rows {
                page,
                read: None,
                shown: Vec::new(),
                words: String::new(),
                sort: None,
            };
            TableState::new(rows, window, cx)
                .cell_selectable(true)
                .row_selectable(false)
                .row_header(false)
                .col_selectable(false)
                .col_movable(false)
                .loop_selection(false)
        });
        let changes = [
            cx.subscribe(&editor, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read(PAUSE, cx);
                }
            }),
            cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.arrange(cx);
                }
            }),
            cx.subscribe(&rows, |this, _, event, cx| match event {
                TableEvent::DoubleClickedCell(..) => this.show_in_text(cx),
                _ => cx.notify(),
            }),
        ];
        let mut this = Self {
            editor,
            rows,
            field,
            separator: None,
            has_names: None,
            reading: None,
            arranging: None,
            _changes: changes,
        };
        this.read(Duration::ZERO, cx);
        this
    }

    pub fn field(&self) -> Entity<InputState> {
        self.field.clone()
    }

    fn read(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let (separator, has_names) = (self.separator, self.has_names);
        self.reading = Some(cx.spawn(async move |this, cx| {
            if !pause.is_zero() {
                cx.background_executor().timer(pause).await;
            }
            let source = this.update(cx, |this, cx| this.editor.read(cx).text().to_string());
            let Ok(source) = source else { return };
            let read = cx.background_spawn(async move { Read::new(source, separator, has_names) });
            let read = Arc::new(read.await);
            let _ = this.update(cx, |this, cx| {
                this.rows.update(cx, |state, cx| {
                    let rows = state.delegate_mut();
                    let columns = rows.read.as_ref().map(|read| &read.columns);
                    let is_other = columns != Some(&read.columns);
                    if is_other {
                        let count = read.columns.len();
                        rows.sort = rows.sort.filter(|(column, _)| *column < count);
                    }
                    rows.shown.retain(|row| *row < read.table.len());
                    rows.read = Some(read);
                    // This also takes back the widths that someone chose.
                    if is_other {
                        state.refresh(cx);
                    }
                });
                this.arrange(cx);
            });
        }));
    }

    /// Filters and sorts the rows.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let words = self.field.read(cx).value().to_string();
        let rows = self.rows.read(cx).delegate();
        let (Some(read), sort) = (rows.read.clone(), rows.sort) else {
            return;
        };
        self.arranging = Some(cx.spawn(async move |this, cx| {
            let wanted = words.clone();
            let shown = cx.background_spawn(async move {
                let first = usize::from(read.has_names);
                let mut shown = read.table.find(&wanted, first);
                if let Some((column, is_down)) = sort {
                    read.table.sort(&mut shown, column, is_down);
                }
                shown
            });
            let shown = shown.await;
            let _ = this.update(cx, |this, cx| {
                this.rows.update(cx, |state, cx| {
                    let is_same = state.delegate().shown == shown;
                    let rows = state.delegate_mut();
                    (rows.shown, rows.words) = (shown, words.to_lowercase());
                    if !is_same && state.selected_cell().is_some() {
                        state.clear_selection(cx);
                    }
                    cx.notify();
                });
                cx.notify();
            });
        }));
    }

    /// The row in the file and the column that are selected.
    fn selected(&self, cx: &App) -> Option<(usize, usize)> {
        let state = self.rows.read(cx);
        let (row, column) = state.selected_cell()?;
        Some((*state.delegate().shown.get(row)?, column.checked_sub(1)?))
    }

    fn show_in_text(&self, cx: &mut Context<Self>) {
        let read = self.rows.read(cx).delegate().read.clone();
        if let (Some((row, _)), Some(read)) = (self.selected(cx), read) {
            cx.emit(PageEvent::GoTo(read.table.line(row), 1));
        }
    }

    fn copy(&self, cx: &mut Context<Self>) -> bool {
        let Some((row, column)) = self.selected(cx) else {
            return false;
        };
        let read = self.rows.read(cx).delegate().read.clone();
        let value = read.and_then(|read| Some(read.table.value(row, column)?.into_owned()));
        if let Some(value) = value {
            cx.write_to_clipboard(ClipboardItem::new_string(value));
        }
        true
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let focus = self.rows.focus_handle(cx);
        if !focus.is_focused(window) {
            if keys.key == "escape" {
                window.focus(&focus, cx);
                cx.stop_propagation();
            }
            return;
        }
        let is_known = match keys.key.as_str() {
            "enter" if !keys.modifiers.modified() => {
                self.show_in_text(cx);
                true
            }
            "c" if keys.modifiers.secondary(cx) => self.copy(cx),
            _ => false,
        };
        if is_known {
            cx.stop_propagation();
        }
    }

    fn render_bar(&self, read: &Read, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let mut separators = row().flex_none().gap(u(2.));
        for separator in Separator::ALL {
            let is_on = separator == read.separator;
            let color = if is_on { look.fg } else { look.muted };
            let hover = c(look.hover);
            separators = separators.child(
                row()
                    .id(separator.name())
                    .h(u(24.))
                    .px(u(8.))
                    .rounded(u(6.))
                    .when(is_on, |button| button.bg(c(look.hover)))
                    .hover(move |style| style.bg(hover))
                    .role(Role::Button)
                    .reachable(cx)
                    .aria_label(separator.name())
                    .child(text(separator.name(), 12., color))
                    .tooltip(hint(t("What is between two values")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.separator = Some(separator);
                        this.read(Duration::ZERO, cx);
                    })),
            );
        }
        let names = Checkbox::new("names")
            .label(t("The first row has names"))
            .checked(read.has_names)
            .small()
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                this.has_names = Some(*checked);
                this.read(Duration::ZERO, cx);
            }));
        pages::bar(cx)
            .child(separators)
            .child(div().flex_none().child(names))
            .child(div().flex_1())
            .child(pages::finder(&self.field))
    }

    /// All of the selected value, which can be too long for its cell.
    fn render_value(
        &self,
        read: &Read,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let (row_, column_) = self.selected(cx)?;
        let look = look(cx).clone();
        let name = read.columns.get(column_)?.name.clone();
        let value = read.table.value(row_, column_);
        let (value, color) = match value {
            None => (t("No value: this row is shorter.").to_owned(), look.muted),
            Some(value) if value.is_empty() => (t("Empty").to_owned(), look.muted),
            Some(value) => (short(&value, LONGEST), look.fg),
        };
        let words = t!("Edit line {line} as text", line = read.table.line(row_));
        Some(
            row()
                .flex_none()
                .items_start()
                .gap(u(12.))
                .px(u(14.))
                .py(u(8.))
                .border_t_1()
                .border_color(c(look.edge))
                .child(
                    text(name, 12.5, look.muted)
                        .max_w(u(200.))
                        .truncate()
                        .pt(u(4.)),
                )
                .child(
                    div()
                        .id("value")
                        .flex_1()
                        .min_w_0()
                        .max_h(u(120.))
                        .pt(u(3.))
                        .overflow_y_scroll()
                        .font(look.code_font.clone())
                        .child(paragraph(value, 12.5, color)),
                )
                .child(
                    icon_button("copy-value", "copy", t("Copy the value"), cx).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.copy(cx);
                        }),
                    ),
                )
                .child(
                    icon_button("edit-value", "pencil", &words, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.show_in_text(cx))),
                ),
        )
    }

    fn render_foot(&self, read: &Read, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx).clone();
        let rows = self.rows.read(cx).delegate();
        let all = rows_of(read.len());
        let mut words = if rows.words.is_empty() {
            all
        } else {
            t!("{shown} of {all}", shown = rows.shown.len(), all)
        };
        words = format!("{words} · {}", columns_of(read.columns.len()));
        let hover = c(look.hover);
        let problem = problem(read).map(|(words, line)| {
            row()
                .id("problem")
                .h(u(20.))
                .px(u(6.))
                .gap(u(6.))
                .rounded(u(5.))
                .min_w_0()
                .hover(move |style| style.bg(hover))
                .role(Role::Button)
                .aria_label(words.clone())
                .child(icon("triangle-alert", 13., look.warn))
                .child(text(words, 12., look.soft).truncate())
                .tooltip(hint(t("Show it in the text")))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(PageEvent::GoTo(line, 1))))
        });
        row()
            .h(u(28.))
            .flex_none()
            .px(u(14.))
            .gap(u(10.))
            .border_t_1()
            .border_color(c(look.edge))
            .child(text(words, 12., look.muted).flex_none())
            .children(problem)
    }
}

/// What looks wrong with the file, and the line where that is.
fn problem(read: &Read) -> Option<(String, u32)> {
    if let Some(line) = read.table.open_quote {
        return Some((t!("The quote on line {line} is never closed", line), line));
    }
    let first = *read.uneven.first()?;
    let line = read.table.line(first);
    let expected = read.table.width(0);
    let words = if read.uneven.len() == 1 {
        let width = values_of(read.table.width(first));
        t!(
            "Line {line} has {width}, not {expected}",
            line,
            width,
            expected
        )
    } else {
        let rows = rows_of(read.uneven.len());
        let width = values_of(expected);
        t!(
            "{rows} don’t have {width}, first on line {line}",
            rows,
            width,
            line
        )
    };
    Some((words, line))
}

fn rows_of(count: usize) -> String {
    plural(count, "{count} row", "{count} rows", &[])
}

fn columns_of(count: usize) -> String {
    plural(count, "{count} column", "{count} columns", &[])
}

fn values_of(count: usize) -> String {
    plural(count, "{count} value", "{count} values", &[])
}

fn short(value: &str, most: usize) -> String {
    match value.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &value[..end]),
        None => value.to_owned(),
    }
}

/// A value on one line.
fn on_one_line(value: &str) -> String {
    short(value, 400).replace("\r\n", "\n").replace('\n', " ⏎ ")
}

/// Wide enough for so many letters.
fn width(letters: usize, cx: &App) -> Pixels {
    px((letters as f32 * LETTERS * LETTER + 34.) * zoom(cx))
}

impl TableDelegate for Rows {
    fn columns_count(&self, _: &App) -> usize {
        self.read.as_ref().map_or(0, |read| read.columns.len() + 1)
    }

    fn rows_count(&self, _: &App) -> usize {
        self.shown.len()
    }

    fn column(&self, at: usize, cx: &App) -> table::Column {
        let Some(read) = &self.read else {
            return table::Column::new("", "");
        };
        let Some(at) = at.checked_sub(1) else {
            let last = read.table.len().checked_sub(1);
            let line = last.map_or(1, |last| read.table.line(last));
            return table::Column::new("line", "")
                .width(width(line.to_string().len(), cx) - px(8. * zoom(cx)))
                .text_right()
                .fixed_left()
                .resizable(false)
                .selectable(false);
        };
        let column = &read.columns[at];
        let sort = match self.sort {
            Some((sorted, false)) if sorted == at => ColumnSort::Ascending,
            Some((sorted, true)) if sorted == at => ColumnSort::Descending,
            _ => ColumnSort::Default,
        };
        let named = table::Column::new(at.to_string(), column.name.clone())
            // The sign for sorting needs room too.
            .width(width(column.length.clamp(3, WIDEST) + 2, cx))
            .min_width(px(48. * zoom(cx)))
            .sort(sort);
        if column.is_number {
            named.text_right()
        } else {
            named
        }
    }

    fn perform_sort(
        &mut self,
        at: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort = match (at.checked_sub(1), sort) {
            (Some(at), ColumnSort::Ascending) => Some((at, false)),
            (Some(at), ColumnSort::Descending) => Some((at, true)),
            _ => None,
        };
        let page = self.page.clone();
        // The page reads this table, which is being changed now.
        cx.defer(move |cx| {
            let _ = page.update(cx, |page, cx| page.arrange(cx));
        });
    }

    fn fit_column(
        &mut self,
        at: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Option<Pixels> {
        let column = self.read.as_ref()?.columns.get(at.checked_sub(1)?)?;
        Some(width(column.length + 1, cx))
    }

    fn render_th(
        &mut self,
        at: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let name = self.column(at, cx).name;
        let is_number = self.is_number(at);
        let look = look(cx);
        text(on_one_line(&name), 12.5, look.fg)
            .font_weight(FontWeight::SEMIBOLD)
            .w_full()
            .truncate()
            .when(is_number, |name| name.text_right())
    }

    fn render_td(
        &mut self,
        row_: usize,
        at: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let look = look(cx);
        let cell = |words: String, color| {
            text(words, LETTERS - 0.5, color)
                .font(look.code_font.clone())
                .w_full()
                .truncate()
        };
        let (Some(read), Some(&row)) = (&self.read, self.shown.get(row_)) else {
            return div();
        };
        let Some(at) = at.checked_sub(1) else {
            return cell(read.table.line(row).to_string(), look.hint).text_right();
        };
        let Some(value) = read.table.value(row, at) else {
            return div();
        };
        let is_number = read.columns.get(at).is_some_and(|column| column.is_number);
        let is_found = !self.words.is_empty() && value.to_lowercase().contains(&self.words);
        cell(on_one_line(&value), look.code)
            .when(is_number, |cell| cell.text_right())
            .when(is_found, |cell| {
                cell.rounded(u(3.)).bg(c(look.accent).opacity(0.22))
            })
    }

    fn cell_label(&self, row: usize, at: usize, _: &App) -> Option<SharedString> {
        let (read, row) = (self.read.as_ref()?, *self.shown.get(row)?);
        match at.checked_sub(1) {
            Some(at) => Some(on_one_line(&read.table.value(row, at)?).into()),
            None => Some(t!("Line {line}", line = read.table.line(row)).into()),
        }
    }

    fn context_menu(
        &mut self,
        row: usize,
        menu: PopupMenu,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let (Some(read), Some(&row)) = (&self.read, self.shown.get(row)) else {
            return menu;
        };
        let line = read.table.line(row);
        let page = self.page.clone();
        let show = t!("Edit line {line} as text", line);
        let values = read.clone();
        menu.item(menu_item(show).on_click(move |_, _, cx| {
            let _ = page.update(cx, |_, cx| cx.emit(PageEvent::GoTo(line, 1)));
        }))
        .item(menu_item(t("Copy the row")).on_click(move |_, _, cx| {
            // With tabs, a spreadsheet puts each value in a cell of its own.
            let table = &values.table;
            let row = (0..table.width(row)).filter_map(|at| table.value(row, at));
            let row: Vec<_> = row.map(|value| value.replace(['\t', '\n'], " ")).collect();
            cx.write_to_clipboard(ClipboardItem::new_string(row.join("\t")));
        }))
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let words = match &self.read {
            None => "",
            Some(read) if read.len() > 0 => t("No row has this."),
            Some(read) if read.has_names => t("This file only has the names of the columns."),
            Some(_) => t("This file is empty."),
        };
        row()
            .size_full()
            .justify_center()
            .child(text(words, 13., look(cx).muted))
    }
}

impl Rows {
    fn is_number(&self, at: usize) -> bool {
        let columns = self.read.as_ref().map(|read| &read.columns);
        columns
            .zip(at.checked_sub(1))
            .and_then(|(columns, at)| columns.get(at))
            .is_some_and(|column| column.is_number)
    }
}

impl Render for TablePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = column()
            .id("table-page")
            .size_full()
            .on_key_down(cx.listener(Self::on_key));
        let Some(read) = self.rows.read(cx).delegate().read.clone() else {
            return page;
        };
        let height = u(ROW).to_pixels(window.rem_size());
        let table = DataTable::new(&self.rows)
            .with_size(Size::Size(height))
            .bordered(false)
            .focus_ring(false)
            .accessibility_label(t("Table"));
        page.child(self.render_bar(&read, cx))
            .child(div().flex_1().min_h_0().child(table))
            .children(self.render_value(&read, cx))
            .child(self.render_foot(&read, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn read(source: &str) -> Read {
        Read::new(source.to_owned(), None, None)
    }

    #[test]
    fn reads_what_a_file_has() {
        let table = read("name;size\na;1,5\nb;2\n");
        assert_eq!(table.separator, Separator::Semicolon);
        assert!(table.has_names);
        assert_eq!((table.len(), table.columns.len()), (2, 2));
        assert_eq!(read("").len(), 0);
        let chosen = Read::new("a,b\n1,2\n".into(), Some(Separator::Tab), Some(false));
        assert_eq!((chosen.len(), chosen.columns.len()), (2, 1));
    }

    #[test]
    fn says_what_looks_wrong() {
        let words = |source: &str| problem(&read(source));
        assert_eq!(words("a,b\n1,2\n"), None);
        assert_eq!(
            words("a,b\n1,2\n1\n"),
            Some(("Line 3 has 1 value, not 2".into(), 3))
        );
        assert_eq!(
            words("a,b\n1\n1,2,3\n"),
            Some(("2 rows don’t have 2 values, first on line 2".into(), 2))
        );
        assert_eq!(
            words("a,b\n1,\"2\n"),
            Some(("The quote on line 2 is never closed".into(), 2))
        );
    }

    #[test]
    fn keeps_a_value_on_one_line() {
        assert_eq!(on_one_line("a\nb\r\nc"), "a ⏎ b ⏎ c");
        assert_eq!(short("éé", 1), "é…");
    }
}
