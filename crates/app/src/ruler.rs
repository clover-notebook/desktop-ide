//! A thin line behind the column where the lines of a project should end.

use gpui_kit::component::input::EditorState;
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, zoom};
use crate::preferences::settings;

/// Puts an editor into this, which has the line after `column`, or none for 0.
pub fn around(view: AnyElement, editor: &Entity<EditorState>, column: u16) -> AnyElement {
    if column == 0 {
        return view;
    }
    let editor = editor.clone();
    let draw = move |frame: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        let read = editor.read(cx);
        let Some(text) = read.text_bounds() else {
            return;
        };
        let size = px(f32::from(settings(cx).editor.font_size) * zoom(cx));
        let system = window.text_system();
        let letter = system.ch_advance(system.resolve_font(&look(cx).code_font), size);
        let Ok(letter) = letter else { return };
        let start = text.left() + read.line_number_width();
        let x = start + read.scroll_offset().x + letter * f32::from(column);
        if x <= start || x >= frame.right() {
            return;
        }
        let line = Bounds::new(
            point(x, frame.top()),
            gpui_kit::size(px(1.), frame.size.height),
        );
        window.paint_quad(fill(line, c(look(cx).line)));
    };
    div()
        .relative()
        .size_full()
        .child(view)
        .child(
            canvas(
                |_, _, _| {},
                move |frame, (), window, cx| draw(frame, window, cx),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}
