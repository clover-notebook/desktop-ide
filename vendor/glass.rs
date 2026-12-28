//! Glass: quads that bend and soften what is behind them. This file is ours, not GPUI's.
//!
//! A quad is glass if the hue of its color is 2 or more, which no real color has. Its whole part
//! is 2 plus the amount of tint in percent, and the rest is the hue of the tint. So glass needs no
//! change in GPUI itself, and works everywhere a color does.
//!
//! All three renderers use this file. Their shaders have the same glass in their own languages.

use std::{borrow::Cow, ops::Range};

use gpui::{Bounds, Corners, DevicePixels, Quad, ScaledPixels, Shadow, Size};

pub(crate) fn is_glass(quad: &Quad) -> bool {
    quad.background
        .as_solid()
        .is_some_and(|color| color.h >= 2.0)
}

/// The quads of a frame, where every piece of glass knows its whole shape.
///
/// GPUI divides a quad with round corners into its interior, which it gives square corners, and
/// strips around it. All pieces keep the bounds of the whole and only show a part of it.
pub(crate) fn quads(quads: &[Quad]) -> Cow<'_, [Quad]> {
    if !quads.iter().any(is_glass) {
        return Cow::Borrowed(quads);
    }
    let square = |quad: &Quad| quad.corner_radii == Corners::default();
    let edges: Vec<&Quad> = quads
        .iter()
        .filter(|quad| is_glass(quad) && !square(quad))
        .collect();
    let with_shape = |quad: &Quad| {
        let edge = edges
            .iter()
            .filter(|_| is_glass(quad) && square(quad))
            .find(|edge| edge.bounds == quad.bounds);
        edge.map_or(*quad, |edge| Quad {
            corner_radii: edge.corner_radii,
            border_widths: edge.border_widths,
            ..*quad
        })
    };
    Cow::Owned(quads.iter().map(with_shape).collect())
}

/// A piece of a batch of quads, in the order in which they are drawn.
#[derive(Debug, PartialEq)]
pub(crate) enum Part {
    Plain(Range<usize>),
    Glass(usize),
}

/// Divides a batch at its glass. Without `has_glass` nothing is looked at.
pub(crate) fn parts(
    quads: &[Quad],
    range: Range<usize>,
    has_glass: bool,
) -> impl Iterator<Item = Part> {
    let mut next = range.start;
    std::iter::from_fn(move || {
        if next >= range.end {
            return None;
        }
        let start = next;
        if !has_glass {
            next = range.end;
        } else if is_glass(&quads[start]) {
            next += 1;
            return Some(Part::Glass(start));
        } else {
            while next < range.end && !is_glass(&quads[next]) {
                next += 1;
            }
        }
        Some(Part::Plain(start..next))
    })
}

/// The quads from `start` up to the next glass.
///
/// Renderers draw solid rectangles before everything else, which is fast. But glass must not show
/// the ones above it, so these wait until the glass is there.
pub(crate) fn until_glass(quads: &[Quad], start: usize, has_glass: bool) -> Range<usize> {
    let next = quads[start..]
        .iter()
        .position(|quad| has_glass && is_glass(quad));
    start..next.map_or(quads.len(), |next| start + next)
}

/// A part of the window in its pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// How far around a quad its glass reads: the shader spreads at most 28 pixels.
const REACH: f32 = 30.0;

/// What glass with these bounds shows, or nothing if it is outside the window.
pub(crate) fn behind(bounds: Bounds<ScaledPixels>, window: Size<DevicePixels>) -> Option<Area> {
    let side = |start: f32, length: f32, end: i32| {
        let end = end.max(0) as f32;
        let from = (start - REACH).floor().clamp(0.0, end);
        let to = (start + length + REACH).ceil().clamp(0.0, end);
        (from as u32, (to - from) as u32)
    };
    let (x, width) = side(
        bounds.origin.x.as_f32(),
        bounds.size.width.as_f32(),
        window.width.0,
    );
    let (y, height) = side(
        bounds.origin.y.as_f32(),
        bounds.size.height.as_f32(),
        window.height.0,
    );
    (width > 0 && height > 0).then_some(Area {
        x,
        y,
        width,
        height,
    })
}

/// The shadows of a frame, with holes where they would darken the glass that they belong to.
/// GPUI draws them below the whole element, which is only right under one that isn't clear.
///
/// A shadow with a hole has the place of the hole in `corner_radii`, which only shadows inside an
/// element use otherwise, and the bits of its radius in `pad`.
pub(crate) fn shadows<'a>(shadows: &'a [Shadow], quads: &[Quad]) -> Cow<'a, [Shadow]> {
    let glass: Vec<&Quad> = quads.iter().filter(|quad| is_glass(quad)).collect();
    if glass.is_empty() {
        return Cow::Borrowed(shadows);
    }
    let with_hole = |shadow: &Shadow| {
        let mut shadow = *shadow;
        let owner = glass.iter().find(|quad| belongs_to(&shadow, quad));
        if let Some(quad) = owner.filter(|_| shadow.inset == false.into()) {
            let Bounds { origin, size } = quad.bounds;
            shadow.corner_radii = Corners {
                top_left: origin.x,
                top_right: origin.y,
                bottom_right: size.width,
                bottom_left: size.height,
            };
            let radius = quad.corner_radii.top_left.as_f32();
            shadow.pad = radius
                .min(size.width.as_f32() / 2.0)
                .min(size.height.as_f32() / 2.0)
                .max(0.01)
                .to_bits();
        }
        shadow
    };
    Cow::Owned(shadows.iter().map(with_hole).collect())
}

/// Whether a shadow has the shape of a quad, a little larger or smaller on all sides and maybe
/// lower. A scene doesn't say which element a shadow came from.
fn belongs_to(shadow: &Shadow, quad: &Quad) -> bool {
    let (shape, element) = (shadow.shape_bounds, quad.bounds);
    let near = |left: ScaledPixels, right: ScaledPixels, most: f32| {
        (left.as_f32() - right.as_f32()).abs() <= most
    };
    let wider = shape.size.width - element.size.width;
    let higher = shape.size.height - element.size.height;
    shadow.order <= quad.order
        && near(shape.center().x, element.center().x, 2.0)
        && near(shape.center().y, element.center().y, 80.0)
        && near(wider, higher, 3.0)
        && near(wider, ScaledPixels::default(), 80.0)
}
