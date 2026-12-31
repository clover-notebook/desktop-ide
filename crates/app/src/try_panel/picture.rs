//! Paints a curve.

use gpui_kit::*;

use super::asking::Curve;

/// So much is free above and below the curve.
pub const SPACE: f32 = 18.;
/// Up to so many values, each has its own dot.
const MOST_DOTS: usize = 60;

pub struct Picture {
    pub curve: Curve,
    pub before: Option<Curve>,
    /// The answers at the bottom and at the top.
    pub low: f64,
    pub high: f64,
    pub now: (f64, Option<f64>),
    pub colors: [Hsla; 3],
}

impl Curve {
    /// How high an answer is. One with a name has a row.
    pub fn height(&self, answer: f64) -> f64 {
        if self.rows.is_empty() {
            return answer;
        }
        let row = self.rows.iter().position(|(value, _)| *value == answer);
        row.map_or(answer, |row| row as f64)
    }

    fn has_dots(&self) -> bool {
        (self.has_step || !self.is_real) && self.points.len() < MOST_DOTS
    }
}

struct Places {
    bounds: Bounds<Pixels>,
    space: Pixels,
    from: f64,
    to: f64,
    low: f64,
    high: f64,
}

impl Places {
    fn across(&self, value: f64) -> Pixels {
        let share = (value - self.from) / (self.to - self.from);
        self.bounds.left() + self.bounds.size.width * share as f32
    }

    fn up(&self, height: f64) -> Pixels {
        let share = (height - self.low) / (self.high - self.low);
        let inside = self.bounds.size.height - self.space * 2.;
        self.bounds.bottom() - self.space - inside * share as f32
    }
}

impl Picture {
    pub fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, zoom: f32) {
        let [accent, faint, line] = self.colors;
        let places = Places {
            bounds,
            space: px(SPACE * zoom),
            from: self.curve.low,
            to: self.curve.high,
            low: self.low,
            high: self.high,
        };
        let thin = px(zoom.max(1.));
        let across_all = |y| Bounds::new(point(bounds.left(), y), size(bounds.size.width, thin));
        let up_all = |x| Bounds::new(point(x, bounds.top()), size(thin, bounds.size.height));
        for row in 0..self.curve.rows.len() {
            window.paint_quad(fill(across_all(places.up(row as f64)), line.opacity(0.6)));
        }
        if self.curve.rows.is_empty() && self.low < 0. && self.high > 0. {
            window.paint_quad(fill(across_all(places.up(0.)), line));
        }
        if self.curve.low < 0. && self.curve.high > 0. {
            window.paint_quad(fill(up_all(places.across(0.)), line));
        }
        let draw = match self.curve.rows.is_empty() {
            true => paint_line,
            false => paint_steps,
        };
        if let Some(before) = &self.before {
            draw(
                before,
                &places,
                faint.opacity(0.4),
                1.5 * zoom,
                zoom,
                window,
            );
        }
        draw(&self.curve, &places, accent, 2. * zoom, zoom, window);
        let (value, answer) = self.now;
        if !(self.curve.low..=self.curve.high).contains(&value) {
            return;
        }
        let x = places.across(value);
        window.paint_quad(fill(up_all(x), accent.opacity(0.35)));
        if let Some(answer) = answer {
            let height = self.curve.height(answer).clamp(self.low, self.high);
            let at = point(x, places.up(height));
            dot(at, 9. * zoom, accent.opacity(0.25), window);
            dot(at, 5. * zoom, accent, window);
        }
    }
}

fn paint_line(
    curve: &Curve,
    places: &Places,
    color: Hsla,
    width: f32,
    zoom: f32,
    window: &mut Window,
) {
    // Between two whole numbers is nothing.
    let has_dots = curve.has_dots();
    let along = color.opacity(if has_dots { 0.6 } else { 1. });
    for part in pieces(&curve.points) {
        let mut path = PathBuilder::stroke(px(width));
        for (index, (value, answer)) in part.iter().enumerate() {
            let at = point(places.across(*value), places.up(*answer));
            match index {
                0 => path.move_to(at),
                _ => path.line_to(at),
            }
        }
        if part.len() > 1
            && let Ok(path) = path.build()
        {
            window.paint_path(path, along);
        }
        if part.len() == 1 || has_dots {
            for (value, answer) in &part {
                let at = point(places.across(*value), places.up(*answer));
                dot(at, 2.6 * zoom, along, window);
            }
        }
    }
}

/// Each answer goes halfway to its neighbors, and what is above the lowest row is filled.
fn paint_steps(
    curve: &Curve,
    places: &Places,
    color: Hsla,
    width: f32,
    _: f32,
    window: &mut Window,
) {
    let bottom = places.up(0.);
    for (from, to, answer) in steps(&curve.points) {
        let height = places.up(curve.height(answer));
        let (left, right) = (places.across(from), places.across(to));
        if height < bottom {
            let below = Bounds::new(point(left, height), size(right - left, bottom - height));
            window.paint_quad(fill(below, color.opacity(color.a * 0.16)));
        }
        let top = Bounds::new(
            point(left, height - px(width / 2.)),
            size(right - left, px(width)),
        );
        window.paint_quad(fill(top, color));
    }
}

/// From where to where the answer stays the same.
fn steps(points: &[(f64, Option<f64>)]) -> Vec<(f64, f64, f64)> {
    let mut steps: Vec<(f64, f64, f64)> = Vec::new();
    for (index, (value, answer)) in points.iter().enumerate() {
        let Some(answer) = answer else { continue };
        let middle = |other: Option<&(f64, Option<f64>)>| {
            other.map_or(*value, |(other, _)| (value + other) / 2.)
        };
        let from = middle(index.checked_sub(1).and_then(|it| points.get(it)));
        let to = middle(points.get(index + 1));
        match steps.last_mut() {
            Some(last) if last.1 == from && last.2 == *answer => last.1 = to,
            _ => steps.push((from, to, *answer)),
        }
    }
    steps
}

fn dot(at: Point<Pixels>, radius: f32, color: Hsla, window: &mut Window) {
    let radius = px(radius);
    let place = Bounds::new(
        point(at.x - radius, at.y - radius),
        size(radius * 2., radius * 2.),
    );
    window.paint_quad(fill(place, color).corner_radii(radius));
}

/// The parts of a curve between its gaps.
fn pieces(points: &[(f64, Option<f64>)]) -> Vec<Vec<(f64, f64)>> {
    let is_there = |answer: Option<f64>| answer.filter(|it| it.is_finite());
    let parts = points.split(|(_, answer)| is_there(*answer).is_none());
    let parts = parts.filter(|part| !part.is_empty());
    let whole = |part: &[(f64, Option<f64>)]| {
        let points = part.iter();
        points
            .filter_map(|(value, answer)| Some((*value, (*answer)?)))
            .collect()
    };
    parts.map(whole).collect()
}

/// The least and the greatest answer that the picture has room for. Where a function grows
/// without end far away, such as `exp`, everything else would be one flat line, so what is
/// near the value counts then and the rest leaves the picture.
pub fn heights(answers: &[(f64, f64)], now: f64, width: f64) -> Option<(f64, f64)> {
    let within = |distance: f64| {
        let near = answers.iter().filter(|it| (it.0 - now).abs() <= distance);
        near.fold(None, |range: Option<(f64, f64)>, it| {
            let (low, high) = range.unwrap_or((it.1, it.1));
            Some((low.min(it.1), high.max(it.1)))
        })
    };
    let mut range = within(width)?;
    for part in [4., 8.] {
        match within(width / part) {
            Some((low, high)) if high > low && range.1 - range.0 > 8. * (high - low) => {
                range = (low, high);
            }
            _ => break,
        }
    }
    Some(range)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn what_grows_without_end_leaves_the_picture() {
        let of = |answer: fn(f64) -> f64, now| {
            let steps = (-100..=100).map(|it| f64::from(it) / 10.);
            let answers: Vec<_> = steps.map(|it| (it, answer(it))).collect();
            heights(&answers, now, 20.).expect("there are answers")
        };
        assert!(of(|x| (-1.5 * x).exp(), 1.5).1 < 100.);
        assert_eq!(of(|x| x * x, 0.), (0., 100.));
        assert!(of(|x| (-1.5 * x).exp() * (1.5 * x).cos(), 1.5).1 > 0.5);
        assert_eq!(of(|x| x.max(0.), -5.), (0., 10.));
        assert_eq!(of(|_| 4., 1.), (4., 4.));
        assert_eq!(heights(&[], 0., 1.), None);
    }

    #[test]
    fn gaps_divide_a_curve() {
        let points = [
            (0., Some(1.)),
            (1., Some(2.)),
            (2., None),
            (3., Some(f64::NAN)),
            (4., Some(5.)),
        ];
        assert_eq!(pieces(&points), [vec![(0., 1.), (1., 2.)], vec![(4., 5.)]]);
    }

    #[test]
    fn true_and_false_have_no_slope() {
        let points = [
            (0., Some(0.)),
            (1., Some(0.)),
            (2., Some(1.)),
            (3., None),
            (4., Some(1.)),
        ];
        assert_eq!(
            steps(&points),
            [(0., 1.5, 0.), (1.5, 2.5, 1.), (3.5, 4., 1.)]
        );
    }
}
