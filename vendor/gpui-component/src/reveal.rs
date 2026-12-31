// Added for Clover Notebook, see vendor/README.md.
use std::{cell::Cell, rc::Rc};

use gpui::{
    Bounds, ContentMask, InteractiveElement, Modifiers, ParentElement, Pixels, PlatformInput,
    ScrollDelta, ScrollEvent, ScrollSource, Styled as _, TouchPhase, Window, actions, canvas,
    point, px,
};

actions!(
    reveal,
    [
        /// Asks what has the keyboard to come into view.
        RevealFocused
    ]
);

/// So much of what follows shows too. It has to be drawn before Tab can reach it.
const BESIDE: f32 = 96.;

/// Comes into view when the keyboard is on it or on something inside of it.
pub trait Reveal: InteractiveElement + ParentElement + Sized {
    /// Scrolls whatever this is in after a [`RevealFocused`].
    fn reveal(self) -> Self {
        let place = Rc::new(Cell::new(None));
        let drawn = place.clone();
        self.child(
            canvas(
                move |bounds, window, _| drawn.set(Some((bounds, window.content_mask()))),
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_action(move |_: &RevealFocused, window, cx| {
            let Some((bounds, seen)) = place.get() else {
                return;
            };
            if let Some(event) = scroll(bounds, seen, window) {
                window.defer(cx, move |window, cx| {
                    window.dispatch_event(PlatformInput::Scroll(event), cx);
                });
            }
        })
    }
}

impl<E: InteractiveElement + ParentElement> Reveal for E {}

/// What a wheel over the visible part would have to do. Whatever scrolls there
/// understands it, so it doesn't need to know about this.
fn scroll(
    bounds: Bounds<Pixels>,
    seen: ContentMask<Pixels>,
    window: &Window,
) -> Option<ScrollEvent> {
    let seen = seen.bounds;
    let way = way(
        (bounds.top().into(), bounds.bottom().into()),
        (seen.top().into(), seen.bottom().into()),
    )?;
    let middle = bounds.center().x.clamp(seen.left(), seen.right());
    Some(ScrollEvent {
        position: point(middle, seen.center().y),
        delta: ScrollDelta::Pixels(point(px(0.), window.pixel_snap(px(way)))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::default(),
    })
}

/// How far it has to move down, or up if this is negative.
fn way((top, bottom): (f32, f32), (first, last): (f32, f32)) -> Option<f32> {
    let height = last - first;
    if height <= 0. || (top >= first && bottom <= last) {
        return None;
    }
    let beside = BESIDE.min((height - (bottom - top)).max(0.) / 2.);
    Some(if top < first {
        first + beside - top
    } else {
        // The start of something taller than what is seen is worth more.
        (last - beside - bottom).max(first - top)
    })
}

#[cfg(test)]
mod tests {
    use super::way;

    #[test]
    fn moves_only_what_is_not_seen() {
        assert_eq!(way((10., 30.), (0., 400.)), None);
        assert_eq!(way((390., 410.), (0., 400.)), Some(-106.));
        assert_eq!(way((-20., 0.), (0., 400.)), Some(116.));
        assert_eq!(way((100., 900.), (0., 400.)), Some(-100.));
        assert_eq!(way((10., 30.), (0., 0.)), None);
    }
}
