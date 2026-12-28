//! Words after the code of a line, which don't belong to the text.

use std::ops::Range;

use gpui_kit::component::input::{EditorState, RopeExt};
use gpui_kit::{prelude::*, *};

use crate::look::{look, zoom};
use crate::preferences::settings;

/// The space between the code and the words.
const GAP: f32 = 28.;

/// Where the code of a line ends, if the line is on the screen.
pub fn end_of(editor: &EditorState, row: usize) -> Option<Bounds<Pixels>> {
    let text = editor.text();
    if row >= text.lines_len() {
        return None;
    }
    let end = text.line_start_offset(row) + text.line_len(row);
    editor.range_to_bounds(&(end..end))
}

/// Writes words after the code that ends here, and only inside `frame`. Returns the
/// place that they take.
pub fn write(
    words: String,
    end: Bounds<Pixels>,
    color: Hsla,
    frame: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Bounds<Pixels> {
    let font = Font {
        style: FontStyle::Italic,
        ..look(cx).code_font.clone()
    };
    let run = TextRun {
        len: words.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let size = px(f32::from(settings(cx).editor.font_size) * 0.92 * zoom(cx));
    let origin = point(end.left() + px(GAP * zoom(cx)), end.top());
    let system = window.text_system().clone();
    let shaped = system.shape_line(words.into(), size, &[run], None);
    let place = Bounds::new(origin, gpui_kit::size(shaped.width, end.size.height));
    window.with_content_mask(Some(ContentMask { bounds: frame }), |window| {
        let _ = shaped.paint(origin, end.size.height, TextAlign::Left, None, window, cx);
    });
    place.intersect(&frame)
}

/// Puts an editor into this, which writes words after its rows, those that `words` has for
/// the visible ones. It draws once the editor has, so that they never lag behind while the
/// code scrolls.
pub fn around(
    view: AnyElement,
    editor: &Entity<EditorState>,
    words: impl Fn(Range<usize>, &App) -> Vec<(usize, String, Hsla)> + 'static,
) -> AnyElement {
    let editor = editor.clone();
    let draw = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        let read = editor.read(cx);
        let rows = read.visible_row_range().unwrap_or(0..0);
        let words = words(rows, cx).into_iter();
        let words =
            words.filter_map(|(row, words, color)| Some((end_of(read, row)?, words, color)));
        for (end, words, color) in words.collect::<Vec<_>>() {
            write(words, end, color, bounds, window, cx);
        }
    };
    div()
        .relative()
        .size_full()
        .child(view)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| draw(bounds, window, cx),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}
