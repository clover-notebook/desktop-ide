//! How much memory a program had from its start to its end.

use std::time::Duration;

use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::view::{duration, size};
use crate::look::{c, look, u, zoom};
use crate::widgets::{column, row, text};

const HEIGHT: f32 = 46.;

pub struct Curve {
    pub parts: Vec<u64>,
    pub most: u64,
    pub lasted: Duration,
}

impl Curve {
    pub fn render(&self, cx: &App) -> Div {
        let look = look(cx).clone();
        let shape = shape(&self.parts, self.most);
        let color = c(look.accent);
        let line = (1.5 * zoom(cx)).max(1.);
        let drawing = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let at = |(across, up): (f32, f32)| {
                    let x = bounds.left() + bounds.size.width * across;
                    point(x, bounds.bottom() - (bounds.size.height - px(line)) * up)
                };
                let mut area = PathBuilder::fill();
                let mut edge = PathBuilder::stroke(px(line));
                area.move_to(at((0., 0.)));
                for (index, place) in shape.iter().enumerate() {
                    area.line_to(at(*place));
                    match index {
                        0 => edge.move_to(at(*place)),
                        _ => edge.line_to(at(*place)),
                    }
                }
                area.line_to(at((1., 0.)));
                area.close();
                if let Ok(area) = area.build() {
                    window.paint_path(area, color.opacity(0.16));
                }
                if let Ok(edge) = edge.build() {
                    window.paint_path(edge, color.opacity(0.8));
                }
            },
        );
        let label = t!(
            "At most {size} at the same time, in {duration}",
            size = size(self.most),
            duration = duration(self.lasted)
        );
        row()
            .flex_none()
            .px(u(16.))
            .pb(u(10.))
            .gap(u(12.))
            .child(
                div()
                    .id("memory-curve")
                    .role(Role::Image)
                    .aria_label(label)
                    .flex_1()
                    .min_w_0()
                    .h(u(HEIGHT))
                    .border_b_1()
                    .border_color(c(look.line))
                    .child(drawing.size_full()),
            )
            .child(
                column()
                    .flex_none()
                    .h(u(HEIGHT))
                    .justify_between()
                    .child(text(size(self.most), 12., look.soft))
                    .child(text(duration(self.lasted), 12., look.hint)),
            )
    }
}

/// The corners of the line, from 0 to 1 both ways. Memory stays the same until it changes,
/// so the line has steps.
fn shape(parts: &[u64], most: u64) -> Vec<(f32, f32)> {
    let mut places: Vec<(f32, f32)> = Vec::new();
    let height = |part: u64| part as f32 / most.max(1) as f32;
    for (index, &part) in parts.iter().enumerate() {
        let across = |index: usize| index as f32 / parts.len() as f32;
        let up = height(part);
        if let Some(last) = places.last_mut()
            && last.1 == up
        {
            last.0 = across(index + 1);
            continue;
        }
        places.extend([(across(index), up), (across(index + 1), up)]);
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_line_has_steps() {
        assert_eq!(
            shape(&[5, 10, 10, 0], 10),
            [
                (0., 0.5),
                (0.25, 0.5),
                (0.25, 1.),
                (0.75, 1.),
                (0.75, 0.),
                (1., 0.)
            ]
        );
        assert!(shape(&[], 0).is_empty());
    }
}
