//! Where the card of the tour goes and how the light moves. It knows no window.

use gpui_kit::gpui::{Bounds, Pixels, Point, Size, point, px, size};

/// The smallest box around all of these.
fn around(boxes: &[Bounds<Pixels>]) -> Option<Bounds<Pixels>> {
    boxes.iter().copied().reduce(|all, next| all.union(&next))
}

/// Beside what the card explains, without covering it if there is room anywhere,
/// and always whole in the window.
pub fn card(
    boxes: &[Bounds<Pixels>],
    card: Size<Pixels>,
    window: Size<Pixels>,
    gap: Pixels,
    beside: bool,
) -> Point<Pixels> {
    let most = point(
        window.width - card.width - gap,
        window.height - card.height - gap,
    );
    let Some(target) = around(boxes) else {
        let middle = (window - card).map(|free| (free / 2.).max(px(0.)));
        return point(middle.width, middle.height);
    };
    let keep_in = |value: Pixels, most: Pixels| value.min(most).max(gap);
    let top = keep_in(target.top(), most.y);
    let centered = keep_in(target.center().x - card.width / 2., most.x);
    let below = point(centered, target.bottom() + gap);
    let above = point(centered, target.top() - card.height - gap);
    let right = point(target.right() + gap, top);
    let left = point(target.left() - card.width - gap, top);
    let places = if beside {
        [right, left, below, above]
    } else {
        [below, above, right, left]
    };
    let fits = |place: &Point<Pixels>| {
        place.x >= gap && place.x <= most.x && place.y >= gap && place.y <= most.y
    };
    let found = places.into_iter().find(fits);
    found.unwrap_or(point(centered, keep_in(most.y, most.y)))
}

/// Gives a part some room, but nothing outside the window. There is nothing to
/// light up when less than half of it can be seen.
pub fn lit(part: Bounds<Pixels>, room: Pixels, window: Size<Pixels>) -> Option<Bounds<Pixels>> {
    let inside = Bounds::new(point(px(2.), px(2.)), window - size(px(4.), px(4.)));
    let lit = part.dilate(room).intersect(&inside);
    let is_seen = lit.size.width * 2. > part.size.width && lit.size.height * 2. > part.size.height;
    is_seen.then_some(lit)
}

/// What is lit up and where the card is, at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub boxes: Vec<Bounds<Pixels>>,
    pub card: Point<Pixels>,
}

impl Scene {
    /// This much of the way to another one, from 0 to 1.
    pub fn towards(&self, to: &Self, part: f32) -> Self {
        // Slower at the end, as everything that arrives.
        let part = 1. - (1. - part.clamp(0., 1.)).powi(3);
        let between = |from: Pixels, to: Pixels| from + (to - from) * part;
        let move_point = |from: Point<Pixels>, to: Point<Pixels>| {
            point(between(from.x, to.x), between(from.y, to.y))
        };
        let boxes = to.boxes.iter().enumerate().map(|(index, &to)| {
            // A light without one before it comes out of the last.
            let from = self.boxes.get(index).or(self.boxes.last());
            let from = from.copied().unwrap_or(to);
            Bounds::from_corners(
                move_point(from.origin, to.origin),
                move_point(from.bottom_right(), to.bottom_right()),
            )
        });
        Self {
            boxes: apart(boxes),
            card: move_point(self.card, to.card),
        }
    }
}

/// Parts whose lights touch, such as two buttons in a row, share one.
pub fn joined(parts: impl Iterator<Item = Bounds<Pixels>>) -> Vec<Bounds<Pixels>> {
    parts.fold(Vec::new(), |mut lights, mut next| {
        while let Some(index) = lights.iter().position(|light| next.intersects(light)) {
            next = next.union(&lights.remove(index));
        }
        lights.push(next);
        lights
    })
}

/// Lights that cross each other on their way would be dark there.
fn apart(boxes: impl Iterator<Item = Bounds<Pixels>>) -> Vec<Bounds<Pixels>> {
    boxes.fold(Vec::new(), |mut kept, next| {
        if !kept.iter().any(|other: &Bounds<_>| other.intersects(&next)) {
            kept.push(next);
        }
        kept
    })
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn area(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    const WINDOW: Size<Pixels> = size(px(1000.), px(700.));
    const CARD: Size<Pixels> = size(px(300.), px(200.));

    #[test]
    fn the_card_never_covers_what_it_explains() {
        let parts = [
            (area(0., 50., 50., 40.), true),
            (area(0., 50., 300., 640.), true),
            (area(900., 8., 90., 30.), false),
            (area(300., 460., 700., 240.), false),
            (area(350., 200., 300., 250.), false),
        ];
        for (part, beside) in parts {
            let place = card(&[part], CARD, WINDOW, px(14.), beside);
            let shown = Bounds::new(place, CARD);
            assert!(!shown.intersects(&part), "{part:?} {place:?}");
            assert!(area(0., 0., 1000., 700.).contains(&shown.bottom_right()));
            assert!(place.x >= px(14.) && place.y >= px(14.));
        }
    }

    #[test]
    fn the_card_stays_in_a_small_window() {
        let small = size(px(320.), px(240.));
        let place = card(&[area(0., 0., 320., 240.)], CARD, small, px(14.), true);
        assert_eq!(place, point(px(14.), px(26.)));
        assert_eq!(
            card(&[], CARD, small, px(14.), true),
            point(px(10.), px(20.))
        );
        let tiny = size(px(200.), px(100.));
        assert_eq!(card(&[], CARD, tiny, px(14.), true), point(px(0.), px(0.)));
    }

    #[test]
    fn lights_stay_in_the_window() {
        let lit = |part| lit(part, px(4.), WINDOW);
        assert_eq!(
            lit(area(-10., 100., 30., 30.)),
            Some(area(2., 96., 22., 38.))
        );
        assert_eq!(lit(area(300., 800., 100., 50.)), None);
        assert_eq!(lit(area(300., 670., 100., 90.)), None);
    }

    #[test]
    fn parts_close_to_each_other_share_a_light() {
        let row = [
            area(0., 0., 30., 30.),
            area(56., 0., 30., 30.),
            area(28., 0., 30., 30.),
            area(300., 0., 30., 30.),
        ];
        assert_eq!(
            joined(row.into_iter()),
            [area(0., 0., 86., 30.), area(300., 0., 30., 30.)]
        );
    }

    #[test]
    fn lights_move_and_arrive() {
        let from = Scene {
            boxes: vec![area(0., 0., 10., 10.)],
            card: point(px(0.), px(0.)),
        };
        let to = Scene {
            boxes: vec![area(100., 0., 10., 10.), area(0., 100., 50., 50.)],
            card: point(px(80.), px(40.)),
        };
        assert_eq!(from.towards(&to, 1.), to);
        assert_eq!(from.towards(&to, 7.), to);
        // Both come from the same place, so only one is lit there.
        assert_eq!(from.towards(&to, 0.), from);
        assert!(from.towards(&to, 0.5).card.x > px(40.));
    }
}
