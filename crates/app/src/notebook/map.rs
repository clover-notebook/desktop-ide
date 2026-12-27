//! The minimap of a notebook: its cells and their output below each other, with the
//! lines as they are written. Nobody knows how high a cell is before it is drawn, so
//! places are counted in lines.

use std::rc::Rc;

use clover_cells::file::Kind;
use gpui_kit::component::input::RopeExt;
use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::{prelude::*, *};

use super::NotebookView;
use crate::look::{c, look, zoom};
use crate::minimap::{Brush, LONGEST, WIDTH, first_line, on_point};

/// Lines between two cells.
const GAP: usize = 2;
/// Longer output scrolls in its place.
const MOST_OUTPUT: usize = 24;
/// About as high as a chart or a picture.
const DRAWING: usize = 16;
/// A line of code, for cells that weren't drawn yet.
const LINE: f32 = 21.;

/// How many lines each row of the notebook has.
#[derive(Default)]
struct Rows {
    /// Where each starts, and after them the end.
    starts: Vec<usize>,
}

impl Rows {
    fn new(heights: impl IntoIterator<Item = usize>) -> Self {
        let mut starts = vec![0];
        for height in heights {
            starts.push(starts[starts.len() - 1] + height.max(1));
        }
        Self { starts }
    }

    fn lines(&self) -> usize {
        self.starts[self.starts.len() - 1]
    }

    fn height(&self, row: usize) -> usize {
        self.starts[row + 1] - self.starts[row]
    }

    /// The line at a part of a row, from 0 to 1.
    fn line(&self, row: usize, part: f32) -> f32 {
        let row = row.min(self.starts.len().saturating_sub(2));
        self.starts[row] as f32 + self.height(row) as f32 * part.clamp(0., 1.)
    }

    /// The row that a line is in, and at which part of it.
    fn at(&self, line: f32) -> (usize, f32) {
        let line = line.clamp(0., self.lines() as f32);
        let row = self.starts.partition_point(|&start| start as f32 <= line);
        let row = row.clamp(1, self.starts.len() - 1) - 1;
        let inside = line - self.starts[row] as f32;
        (row, inside / self.height(row) as f32)
    }
}

/// Where the list of cells is. The list itself only knows the height of cells that
/// were drawn once, so its own scrollbar would jump around in a long notebook.
#[derive(Clone)]
pub struct Scroll {
    list: ListState,
    rows: Rc<Rows>,
    zoom: f32,
}

impl Scroll {
    /// The part that is on the screen, in lines.
    fn seen(&self) -> (f32, f32) {
        let (list, rows) = (&self.list, &self.rows);
        let top = list.logical_scroll_top();
        let bottom = list.viewport_bounds().bottom();
        let part = |inside: Pixels, item: Option<Bounds<Pixels>>| match item {
            Some(item) if item.size.height > px(0.) => inside / item.size.height,
            _ => 0.,
        };
        let first = list.bounds_for_item(top.item_ix);
        let from = rows.line(top.item_ix, part(top.offset_in_item, first));
        let mut to = from;
        for row in top.item_ix..list.item_count() {
            let Some(item) = list.bounds_for_item(row) else {
                break;
            };
            if item.top() >= bottom {
                break;
            }
            to = rows.line(row, part(bottom - item.top(), Some(item)));
        }
        (from, to)
    }

    /// The last line that can be at the top, for a part this long.
    fn last(&self, seen: f32) -> f32 {
        (self.rows.lines() as f32 - seen).max(1.)
    }

    /// Scrolls until this line is at the top.
    fn go(&self, line: f32) {
        let (row, part) = self.rows.at(line);
        let height = match self.list.bounds_for_item(row) {
            Some(item) => item.size.height,
            None => px(self.rows.height(row) as f32 * LINE * self.zoom),
        };
        self.list.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: height * part,
        });
    }

    fn hidden_height(&self) -> Pixels {
        self.content_size().height - self.viewport_bounds().size.height
    }
}

impl ScrollbarHandle for Scroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.list.viewport_bounds()
    }

    fn content_size(&self) -> Size<Pixels> {
        let window = self.viewport_bounds().size;
        let (from, to) = self.seen();
        let lines = self.rows.lines() as f32;
        // Everything fits.
        if from <= 0. && to >= lines {
            return window;
        }
        let height = px(lines * LINE * self.zoom);
        size(window.width, height.max(window.height * 1.05))
    }

    fn offset(&self) -> Point<Pixels> {
        let (from, to) = self.seen();
        let part = (from / self.last(to - from)).min(1.);
        point(px(0.), -self.hidden_height() * part)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let hidden = self.hidden_height();
        if hidden > px(0.) {
            let (from, to) = self.seen();
            let part = (-offset.y / hidden).clamp(0., 1.);
            self.go(part * self.last(to - from));
        }
    }
}

impl NotebookView {
    pub fn scroll(&self, cx: &App) -> Scroll {
        Scroll {
            list: self.list.clone(),
            rows: Rc::new(self.rows(cx)),
            zoom: zoom(cx),
        }
    }

    fn rows(&self, cx: &App) -> Rows {
        let cells = self.visible.iter().map(|&id| {
            let Some(index) = self.index_of(id) else {
                return 0;
            };
            let (code, output, drawings) = self.sizes(index, cx);
            GAP + code + output + drawings
        });
        // The buttons for a new cell come last.
        Rows::new(cells.chain([2 * GAP]))
    }

    /// The lines of its text, of its output and of its charts and pictures.
    fn sizes(&self, index: usize, cx: &App) -> (usize, usize, usize) {
        let cell = &self.cells[index];
        if cell.is_folded {
            return (1, 0, 0);
        }
        let code = match &cell.editor {
            Some(editor) => editor.read(cx).text().lines_len(),
            None => cell.text.split('\n').count(),
        };
        let Some(output) = cell.output.as_ref().filter(|_| !cell.hides_output) else {
            return (code, 0, 0);
        };
        let has = |list: &Option<serde_json::Value>| {
            let list = list.as_ref().and_then(|list| list.as_array());
            list.is_some_and(|list| !list.is_empty())
        };
        let draws = !output.series.is_empty() || has(&output.charts) || has(&output.pictures);
        let text = output.text.lines().take(MOST_OUTPUT).count();
        (code, text, if draws { DRAWING } else { 0 })
    }

    fn paint_map(
        &self,
        brush: &Brush,
        rows: &Rows,
        lines: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        let look = look(cx).clone();
        let height = brush.height();
        let (left, right) = (bounds.left(), bounds.right());
        let y = |line: usize| bounds.top() + px((line as f32 - lines.start as f32) * height);
        let first = rows.at(lines.start as f32).0;
        for (row, &id) in self.visible.iter().enumerate().skip(first) {
            let start = rows.starts[row] + GAP;
            if start >= lines.end {
                break;
            }
            let Some(index) = self.index_of(id) else {
                continue;
            };
            let cell = &self.cells[index];
            let (code, output, drawings) = self.sizes(index, cx);
            if id == self.active {
                let from = start.max(lines.start);
                let to = (start + code).min(lines.end).max(from);
                let size = size(px(2. * zoom(cx)), y(to) - y(from));
                window.paint_quad(fill(
                    Bounds::new(point(left, y(from)), size),
                    c(look.accent),
                ));
            }
            let shown = |count: usize, start: usize| {
                let from = lines.start.saturating_sub(start).min(count);
                from..lines.end.saturating_sub(start).min(count)
            };
            let range = shown(code, start);
            let texts: Vec<String> = match &cell.editor {
                Some(editor) => {
                    let text = editor.read(cx).text();
                    let line = |line| text.slice_line(line).chars().take(LONGEST).collect();
                    range.clone().map(line).collect()
                }
                None => {
                    let all = cell.text.split('\n').skip(range.start).take(range.len());
                    all.map(|line| line.chars().take(LONGEST).collect())
                        .collect()
                }
            };
            for (at, text) in range.zip(texts) {
                let corner = point(left, y(start + at));
                if cell.kind != Kind::Markdown {
                    brush.code(&text, corner, right, window);
                } else if text.starts_with('#') {
                    brush.plain(&text, look.fg, corner, right, window);
                } else {
                    brush.plain(&text, look.muted, corner, right, window);
                }
            }
            let Some(result) = &cell.output else {
                continue;
            };
            let start = start + code;
            let range = shown(output, start);
            let color = if result.error { look.bad } else { look.hint };
            let texts = result.text.lines().skip(range.start).take(range.len());
            for (at, text) in range.zip(texts) {
                let text: String = text.chars().take(LONGEST).collect();
                brush.plain(&text, color, point(left, y(start + at)), right, window);
            }
            let start = start + output;
            let range = shown(drawings, start);
            // Not up to its edges, so that it stays apart from the text around it.
            if range.len() > 1 {
                let inset = px(6. * zoom(cx));
                let place = Bounds::from_corners(
                    point(left + inset, y(start + range.start) + px(height)),
                    point(right - inset, y(start + range.end)),
                );
                window.paint_quad(fill(place, c(look.accent).opacity(0.22)));
            }
        }
    }
}

pub fn map(view: Entity<NotebookView>, scroll: Scroll, cx: &App) -> AnyElement {
    let (brush, zoom) = (Brush::new(cx), zoom(cx));
    let shade = c(look(cx).fg).opacity(0.09);
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let height = brush.height();
            let fitting = (bounds.size.height / px(height)) as usize;
            let rows = &scroll.rows;
            let (from, to) = scroll.seen();
            let part = from / scroll.last(to - from);
            let first = first_line(rows.lines(), fitting, f64::from(part));
            let lines = first..(first + fitting).min(rows.lines());
            view.read(cx)
                .paint_map(&brush, rows, lines, bounds, window, cx);
            if from > 0. || to < rows.lines() as f32 {
                let top = bounds.top() + px((from - first as f32) * height);
                let size = size(bounds.size.width, px((to - from) * height));
                let shown = Bounds::new(point(bounds.left(), top), size);
                window.paint_quad(fill(shown, shade));
            }
            on_point(hitbox, window, move |y: Pixels, cx: &mut App| {
                let line = (y - bounds.top()) / px(height) + first as f32;
                scroll.go(line - (to - from) / 2.);
                view.update(cx, |_, cx| cx.notify());
            });
        },
    )
    .w(px(WIDTH * zoom))
    .h_full()
    .flex_none()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::Rows;

    #[test]
    fn finds_rows_and_lines() {
        let rows = Rows::new([4, 10, 0]);
        assert_eq!(rows.lines(), 15);
        assert_eq!(rows.at(0.), (0, 0.));
        assert_eq!(rows.at(9.), (1, 0.5));
        assert_eq!(rows.at(14.5), (2, 0.5));
        assert_eq!(rows.at(99.), (2, 1.));
        assert_eq!(rows.at(-3.), (0, 0.));
        assert_eq!(rows.line(1, 0.5), 9.);
        assert_eq!(rows.line(7, 2.), 15.);
    }
}
