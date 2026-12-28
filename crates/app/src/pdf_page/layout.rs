//! Where the pages of a PDF are, one below the other, in pixels of the screen. Whole
//! pixels keep the text of the pages sharp.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sheet {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub sheets: Vec<Sheet>,
    pub width: f64,
    pub height: f64,
    /// How many pixels a point has.
    pub scale: f64,
}

/// How large someone wants the pages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    /// As wide as there is room, but not larger than is good to read.
    Auto,
    Width,
    /// 1 is the size on paper.
    Exact(f64),
}

pub const SMALLEST: f64 = 0.1;
pub const LARGEST: f64 = 8.;
const STEPS: [f64; 18] = [
    0.1, 0.25, 0.33, 0.5, 0.67, 0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2., 2.5, 3., 4., 6., 8.,
];
const GOOD_TO_READ: f64 = 1.25;

/// The next step, larger or smaller. A step always changes something.
pub fn step(zoom: f64, is_larger: bool) -> f64 {
    let next = if is_larger {
        STEPS.iter().find(|step| **step > zoom * 1.01)
    } else {
        STEPS.iter().rfind(|step| **step < zoom * 0.99)
    };
    let end = if is_larger { LARGEST } else { SMALLEST };
    next.copied().unwrap_or(end)
}

impl Zoom {
    /// `whole` is how many pixels a point has at the size of the paper.
    pub fn scale(self, sizes: &[(f32, f32)], room: f64, gap: f64, whole: f64) -> f64 {
        let widest = sizes
            .iter()
            .fold(1., |most: f64, size| most.max(size.0.into()));
        let fit = (room - 2. * gap) / widest / whole;
        let zoom = match self {
            Self::Auto => fit.min(GOOD_TO_READ),
            Self::Width => fit,
            Self::Exact(zoom) => zoom,
        };
        zoom.clamp(SMALLEST, LARGEST) * whole
    }
}

impl Layout {
    pub fn new(sizes: &[(f32, f32)], scale: f64, gap: f64, room: f64) -> Self {
        let long = |points: f32| (f64::from(points) * scale).round().max(1.);
        let widest = sizes
            .iter()
            .fold(0., |most: f64, size| most.max(long(size.0)));
        let width = (widest + 2. * gap).max(room);
        let mut top = gap;
        let sheets = sizes.iter().map(|size| {
            let sheet = Sheet {
                left: ((width - long(size.0)) / 2.).floor(),
                top,
                width: long(size.0),
                height: long(size.1),
            };
            top += sheet.height + gap;
            sheet
        });
        Self {
            sheets: sheets.collect(),
            width,
            height: top,
            scale,
        }
    }

    /// The last page that begins above a place, or the first one.
    pub fn page_at(&self, down: f64) -> usize {
        let after = self.sheets.partition_point(|sheet| sheet.top <= down);
        after.saturating_sub(1)
    }

    /// The page to name as the current one.
    pub fn current(&self, top: f64, seen: f64) -> usize {
        // The last pages can be too short to ever reach the upper part.
        if top > 0. && top + seen >= self.height - 1. {
            return self.sheets.len().saturating_sub(1);
        }
        if top <= 0. {
            return 0;
        }
        self.page_at(top + seen / 3.)
    }

    /// A page and a point on it, from 0 to 1 while it is inside.
    pub fn point_at(&self, across: f64, down: f64) -> (usize, f64, f64) {
        let page = self.page_at(down);
        let Some(sheet) = self.sheets.get(page) else {
            return (0, 0., 0.);
        };
        (
            page,
            (across - sheet.left) / sheet.width,
            (down - sheet.top) / sheet.height,
        )
    }

    /// Where such a point is now.
    pub fn place_of(&self, (page, across, down): (usize, f64, f64)) -> (f64, f64) {
        let last = self.sheets.len().saturating_sub(1);
        let sheet = self.sheets.get(page.min(last)).copied().unwrap_or_default();
        (
            sheet.left + across * sheet.width,
            sheet.top + down * sheet.height,
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn puts_pages_below_each_other() {
        let sizes = [(100., 200.), (50., 50.2), (100., 200.)];
        let layout = Layout::new(&sizes, 2., 10., 300.);
        assert_eq!((layout.width, layout.height), (300., 940.));
        assert_eq!(layout.sheets[1].left, 100.);
        assert_eq!(
            (layout.sheets[1].top, layout.sheets[1].height),
            (420., 100.)
        );
        assert_eq!((layout.page_at(0.), layout.page_at(425.)), (0, 1));
        assert_eq!(
            (layout.current(0., 500.), layout.current(440., 500.)),
            (0, 2)
        );
        assert_eq!(layout.current(300., 400.), 1);
        let point = layout.point_at(150., 470.);
        assert_eq!(point, (1, 0.5, 0.5));
        let larger = Layout::new(&sizes, 4., 10., 300.);
        assert_eq!(larger.place_of(point), (210., 920.5));
        assert_eq!(Layout::default().point_at(1., 1.), (0, 0., 0.));
    }

    #[test]
    fn finds_the_size() {
        let sizes = [(100., 200.), (400., 100.)];
        let scale = |zoom: Zoom, room| zoom.scale(&sizes, room, 10., 2.);
        assert_eq!(scale(Zoom::Width, 420.), 1.);
        assert_eq!(scale(Zoom::Width, 4020.), 10.);
        assert_eq!(scale(Zoom::Auto, 4020.), 2.5);
        assert_eq!(scale(Zoom::Exact(1.5), 1.), 3.);
        assert_eq!(scale(Zoom::Auto, 0.), 0.2);
        assert_eq!((step(1., true), step(1., false)), (1.1, 0.9));
        assert_eq!((step(8., true), step(0.1, false)), (8., 0.1));
        assert_eq!(step(0.95, true), 1.);
    }
}
