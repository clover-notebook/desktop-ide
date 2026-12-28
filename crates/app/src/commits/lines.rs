//! Draws the lines between the commits of a list.

use clover_git::graph::{Line, Row};
use gpui_kit::*;

use crate::look::{Look, c, zoom};

/// How far the columns are apart.
const COLUMN: f32 = 14.;
/// Lines further to the right than this are cut off, so that the words keep room.
const MOST: usize = 12;

/// How much room the lines of these rows need.
pub fn width(rows: impl Iterator<Item = usize>) -> f32 {
    let columns = rows.max().unwrap_or(1).min(MOST);
    columns as f32 * COLUMN + 8.
}

fn color(number: usize, look: &Look) -> Hsla {
    let colors = [
        look.accent,
        look.func,
        look.number,
        look.keyword,
        look.string,
        look.meta,
    ];
    c(colors[number % colors.len()])
}

/// The part of the picture in one row. The commit that is checked out has a ring.
pub fn lines(drawn: Row, is_current: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let look = crate::look::look(cx).clone();
            let zoom = zoom(cx);
            let x = |column: usize| {
                let middle = column as f32 * COLUMN + COLUMN / 2. + 4.;
                bounds.left() + px(middle * zoom)
            };
            let middle = bounds.center().y;
            let mut stroke = |line: &Line, top: Pixels, bottom: Pixels| {
                let (from, to) = (point(x(line.from), top), point(x(line.to), bottom));
                let mut path = PathBuilder::stroke(px(1.75 * zoom));
                path.move_to(from);
                if line.from == line.to {
                    path.line_to(to);
                } else {
                    let half = (top + bottom) / 2.;
                    path.cubic_bezier_to(to, point(from.x, half), point(to.x, half));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color(line.color, &look));
                }
            };
            for line in &drawn.upper {
                stroke(line, bounds.top(), middle);
            }
            for line in &drawn.lower {
                stroke(line, middle, bounds.bottom());
            }
            let mut dot = |radius: f32, color: Hsla| {
                let radius = px(radius * zoom);
                let place = Bounds::centered_at(
                    point(x(drawn.column), middle),
                    size(radius * 2., radius * 2.),
                );
                window.paint_quad(fill(place, color).corner_radii(radius));
            };
            let color = color(drawn.color, &look);
            if is_current {
                dot(6.5, color);
                dot(4.5, c(look.bg));
                dot(2.5, color);
            } else {
                dot(4.5, color);
            }
        },
    )
    .size_full()
}
