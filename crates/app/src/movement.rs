//! How parts of the window move when they appear, leave or change.
//!
//! The state always changes at once and only the picture follows, so nothing has to
//! wait for a movement. `Look::motion` has the speed that people chose, which is
//! already in the times of the theme. Without motion, or if the system asks for less
//! of it, everything here gives the end of the movement at once.

use std::time::Duration;

use gpui_kit::base::motion::{Transition, transition};
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::look::u;

/// How far something moves while it appears.
const TRAVEL: f32 = 8.;

fn ease(part: f32) -> f32 {
    1. - (1. - part).powi(3)
}

/// 1 while something is there and 0 while it isn't, with everything between on the way.
pub fn share(id: impl Into<ElementId>, is_there: bool, window: &mut Window, cx: &mut App) -> f32 {
    let motion = &cx.theme().motion;
    let (time, to) = match is_there {
        true => (motion.duration_normal, 1.),
        // What was closed isn't interesting anymore.
        false => (motion.duration_fast, 0.),
    };
    toward(id, to, time, window, cx)
}

/// Follows a number that jumps.
pub fn glide(id: impl Into<ElementId>, to: f32, window: &mut Window, cx: &mut App) -> f32 {
    let time = cx.theme().motion.duration_normal;
    toward(id, to, time, window, cx)
}

fn toward(
    id: impl Into<ElementId>,
    to: f32,
    time: Duration,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let policy = Transition::new(time).ease(ease);
    transition(id.into(), to, policy, window, cx)
}

fn once<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    time: Duration,
    draw: impl Fn(E, f32) -> E + 'static,
) -> AnimationElement<E> {
    element.with_animation(id, Animation::new(time).with_easing(ease), draw)
}

/// Lets something appear that wasn't there in the picture before.
pub fn fade_in<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnimationElement<E> {
    let time = cx.theme().motion.duration_normal;
    once(element, id, time, |element, part| element.opacity(part))
}

/// For what was closed and is only still seen.
pub fn fade_out<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnimationElement<E> {
    let time = cx.theme().motion.duration_fast;
    once(element, id, time, |element, part| {
        element.opacity(1. - part)
    })
}

/// Like `fade_in`, for what floats, which also comes down a little.
pub fn come_down<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnimationElement<E> {
    let time = cx.theme().motion.duration_normal;
    once(element, id, time, |element, part| {
        element.top(u(-TRAVEL * (1. - part))).opacity(part)
    })
}

/// A line that grows from its middle, for what was just chosen.
pub fn grow<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnimationElement<E> {
    let time = cx.theme().motion.duration_normal;
    once(element, id, time, |element, part| {
        let missing = relative(0.35 * (1. - part));
        element.left(missing).right(missing).opacity(part)
    })
}

/// How the rows of a list make room for others, or close their gap.
pub struct Rearrangement {
    /// The first row that is new.
    at: usize,
    came: usize,
    went: usize,
    since: std::time::Instant,
}

impl Rearrangement {
    /// Nothing if the lists are too different to follow with the eyes.
    pub fn new<T, K: PartialEq>(before: &[T], after: &[T], key: impl Fn(&T) -> &K) -> Option<Self> {
        let is_same = |(one, other): &(&T, &T)| key(one) == key(other);
        let at = before.iter().zip(after).take_while(is_same).count();
        let (before, after) = (&before[at..], &after[at..]);
        let rest = before.iter().rev().zip(after.iter().rev());
        let rest = rest.take_while(is_same).count();
        let (went, came) = (before.len() - rest, after.len() - rest);
        let is_one_change = (went == 0) != (came == 0);
        (is_one_change && at + rest > 0).then(|| Self {
            at,
            came,
            went,
            since: std::time::Instant::now(),
        })
    }

    /// How much of the movement is done, or nothing once it is over.
    pub fn part(&self, cx: &App) -> Option<f32> {
        let time = cx.theme().motion.duration_normal;
        if cx.reduce_motion() || time.is_zero() {
            return None;
        }
        let part = self.since.elapsed().as_secs_f32() / time.as_secs_f32();
        (part < 1.).then(|| ease(part))
    }

    /// How many rows below its place a row is still drawn, and how visible it is.
    pub fn place(&self, row: usize, part: f32) -> (f32, f32) {
        let missing = 1. - part;
        if row < self.at {
            (0., 1.)
        } else if row < self.at + self.came {
            // New rows come out of the one above them.
            (-((row - self.at + 1) as f32) * missing, part)
        } else {
            ((self.went as f32 - self.came as f32) * missing, 1.)
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn change(before: &[&str], after: &[&str]) -> Option<(usize, usize, usize)> {
        Rearrangement::new(before, after, |row| row).map(|it| (it.at, it.came, it.went))
    }

    #[test]
    fn finds_the_rows_that_came_or_went() {
        assert_eq!(change(&["a", "b"], &["a", "x", "y", "b"]), Some((1, 2, 0)));
        assert_eq!(change(&["a", "x", "y", "b"], &["a", "b"]), Some((1, 0, 2)));
        assert_eq!(change(&["a"], &["a", "b"]), Some((1, 1, 0)));
        // Another folder, or nothing at all.
        assert_eq!(change(&["a", "b"], &["c"]), None);
        assert_eq!(change(&[], &["a"]), None);
        assert_eq!(change(&["a"], &["a"]), None);
    }

    #[test]
    fn rows_end_at_their_places() {
        let opened = Rearrangement::new(&["a", "b"], &["a", "x", "b"], |row| row).unwrap();
        assert_eq!(opened.place(0, 0.), (0., 1.));
        assert_eq!(opened.place(1, 0.), (-1., 0.));
        assert_eq!(opened.place(2, 0.), (-1., 1.));
        assert_eq!(opened.place(2, 1.).0.abs(), 0.);
        let closed = Rearrangement::new(&["a", "x", "b"], &["a", "b"], |row| row).unwrap();
        assert_eq!(closed.place(1, 0.), (1., 1.));
    }
}
