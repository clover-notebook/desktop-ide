//! Draws a chart as an SVG picture, by the rules of the web IDE
//! (`src/ui/paintChart.ts`), and tells what is under the pointer. The window and a
//! saved file show the same picture.

use clover_words::t;
use std::collections::HashSet;
use std::fmt::Write;

use crate::charts::{Chart, Data, Named};

/// For each series in turn, in every theme.
const SERIES: [u32; 8] = [
    0x5b_deb0, 0xab_94ff, 0xf9_af68, 0x66_bdfa, 0xf5_7fa2, 0xe6_d764, 0x6c_dfeb, 0xfd_886d,
];
const BELOW_ZERO: u32 = 0xfd_886d;
/// Keeps the longest bar away from the edge of the chart.
const HEADROOM: f64 = 1.06;

pub fn series_color(index: usize) -> u32 {
    SERIES[index % SERIES.len()]
}

/// Colors of the theme, as 0xRRGGBB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Colors {
    pub text: u32,
    pub soft: u32,
    pub muted: u32,
    pub line: u32,
    pub edge: u32,
    pub accent: u32,
    /// Behind it. Without one, whatever is there shows through.
    pub back: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

type Range = (f64, f64);

#[derive(Clone, Debug, PartialEq)]
pub struct Bin {
    pub from: f64,
    pub to: f64,
    /// One for each visible series.
    pub counts: Vec<usize>,
}

/// What of a chart shows, and the values that its edges stand for.
pub struct View<'a> {
    chart: &'a Chart,
    /// Visible series, by their place in the chart, so that colors never move.
    active: Vec<usize>,
    x: Range,
    y: Range,
    bins: Vec<Bin>,
}

fn range_of(values: impl IntoIterator<Item = f64>) -> Range {
    let start = (f64::INFINITY, f64::NEG_INFINITY);
    // Beyond this, the difference of two numbers can be too large for a number.
    let values = values.into_iter().map(|value| value.clamp(-1e300, 1e300));
    let range = values.fold(start, |(low, high), value| {
        (low.min(value), high.max(value))
    });
    match range {
        (low, high) if low > high => (0., 1.),
        #[allow(clippy::float_cmp)] // One value has no range.
        (low, high) if low == high => {
            // A large number stays the same when 1 is added.
            let room = (low.abs() * 1e-6).max(1.);
            (low - room, high + room)
        }
        range => range,
    }
}

fn ticks((from, to): Range, count: f64) -> Vec<f64> {
    let raw = (to - from) / count;
    let unit = 10f64.powf(raw.log10().floor());
    let step = [1., 2., 2.5, 5., 10.]
        .into_iter()
        .find(|step| step * unit >= raw)
        .unwrap_or(10.)
        * unit;
    let first = (from / step - 0.002).ceil();
    (0..60)
        .map(|index| (first + f64::from(index)) * step)
        .take_while(|&value| value <= to + step * 0.002)
        .collect()
}

/// A number with up to so many digits, as JavaScript shows it.
fn digits(value: f64, count: usize) -> String {
    let short: f64 = format!("{value:.*e}", count - 1).parse().unwrap_or(value);
    match short.abs() {
        0. => "0".to_owned(),
        size if (1e-6..1e15).contains(&size) => short.to_string(),
        _ => format!("{short:e}"),
    }
}

pub fn pretty(value: f64) -> String {
    digits(value, 4)
}

/// Bins that all series share, so that their counts can be compared. Without a
/// chosen count, they have round limits, about the square root of the number of
/// values.
fn histogram(series: &[&Named<f64>], count: Option<usize>) -> Vec<Bin> {
    if series.iter().all(|one| one.values.is_empty()) {
        return Vec::new();
    }
    let range = range_of(series.iter().flat_map(|one| one.values.iter().copied()));
    let edges: Vec<f64> = if let Some(count) = count {
        let width = (range.1 - range.0) / count as f64;
        (0..=count)
            .map(|index| range.0 + index as f64 * width)
            .collect()
    } else {
        let longest = series.iter().map(|one| one.values.len()).max();
        let wanted = (longest.unwrap_or(0) as f64).sqrt().clamp(5., 40.);
        let mut edges = ticks(range, wanted);
        let [first, second, ..] = edges[..] else {
            return Vec::new();
        };
        let step = second - first;
        if first > range.0 {
            edges.insert(0, first - step);
        }
        let last = edges[edges.len() - 1];
        if last < range.1 {
            edges.push(last + step);
        }
        edges
    };
    let mut bins: Vec<Bin> = edges
        .windows(2)
        .map(|pair| Bin {
            from: pair[0],
            to: pair[1],
            counts: vec![0; series.len()],
        })
        .collect();
    let width = (edges[edges.len() - 1] - edges[0]) / bins.len() as f64;
    for (index, one) in series.iter().enumerate() {
        for value in &one.values {
            let bin = whole((value - edges[0]) / width).min(bins.len() - 1);
            bins[bin].counts[index] += 1;
        }
    }
    bins
}

/// The whole number below, or 0.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(value: f64) -> usize {
    value.max(0.) as usize
}

fn blend(from: u32, to: u32, share: f64) -> u32 {
    let part = |shift: u32| {
        let of = |color: u32| f64::from(color >> shift & 255);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Below 256.
        let mixed = (of(from) + (of(to) - of(from)) * share.clamp(0., 1.)).round() as u32;
        mixed << shift
    };
    part(16) | part(8) | part(0)
}

/// Negative values get a second color, with the background at zero.
struct HeatScale {
    range: Range,
    is_split: bool,
    edge: u32,
    accent: u32,
}

impl HeatScale {
    fn new(values: &[Option<f64>], colors: &Colors) -> Self {
        let (low, high) = range_of(values.iter().filter_map(|value| *value));
        let is_split = low < 0. && high > 0.;
        let most = high.max(-low);
        Self {
            range: if is_split { (-most, most) } else { (low, high) },
            is_split,
            edge: colors.edge,
            accent: colors.accent,
        }
    }

    fn color(&self, value: f64) -> u32 {
        let (low, high) = self.range;
        if !self.is_split {
            return blend(self.edge, self.accent, (value - low) / (high - low));
        }
        let strong = if value < 0. { BELOW_ZERO } else { self.accent };
        blend(self.edge, strong, value.abs() / high)
    }
}

/// Where the values are in the picture.
struct Frame {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    x: Range,
    /// From the top to the bottom.
    down: Range,
}

impl Frame {
    fn to_x(&self, value: f64) -> f64 {
        self.left + (value - self.x.0) / (self.x.1 - self.x.0) * (self.right - self.left)
    }

    fn to_y(&self, value: f64) -> f64 {
        let (from, to) = self.down;
        self.top + (value - from) / (to - from) * (self.bottom - self.top)
    }

    fn value_of_x(&self, x: f64) -> f64 {
        self.x.0 + (x - self.left) / (self.right - self.left) * (self.x.1 - self.x.0)
    }

    fn value_of_y(&self, y: f64) -> f64 {
        let (from, to) = self.down;
        from + (y - self.top) / (self.bottom - self.top) * (to - from)
    }
}

/// What is under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub title: String,
    /// The number of the series, its name and its value.
    pub rows: Vec<(usize, String, String)>,
    /// Points on lines, with the number of their series.
    pub marks: Vec<(usize, f64, f64)>,
    /// The bar, bin or value: left, top, width, height.
    pub area: Option<(f64, f64, f64, f64)>,
}

impl<'a> View<'a> {
    pub fn new(chart: &'a Chart, hidden: &HashSet<usize>) -> Self {
        let active: Vec<usize> = (0..chart.names().len())
            .filter(|index| !hidden.contains(index))
            .collect();
        let mut view = Self {
            chart,
            active,
            x: (0., 1.),
            y: (0., 1.),
            bins: Vec::new(),
        };
        match &chart.data {
            Data::Lines(series) => {
                let shown = view.active.iter();
                let points = shown.flat_map(|&index| &series[index].values);
                view.x = range_of(points.clone().map(|point| point.0));
                view.y = range_of(points.map(|point| point.1));
                view.active
                    .retain(|&index| !series[index].values.is_empty());
            }
            Data::Bars { labels, series } => {
                let shown = view.active.iter();
                let heights = shown.flat_map(|&index| series[index].values.iter().flatten());
                // Bars compare lengths, so they always start at zero.
                let (low, high) = range_of(heights.copied().chain([0.]));
                let is_flat = low == -1. && high == 1. && {
                    let mut all = series.iter().flat_map(|one| one.values.iter().flatten());
                    all.all(|&height| height == 0.)
                };
                view.x = (0., labels.len() as f64);
                view.y = (if is_flat { 0. } else { low * HEADROOM }, high * HEADROOM);
            }
            Data::Histogram { bins, series } => {
                let shown: Vec<_> = view.active.iter().map(|&index| &series[index]).collect();
                view.bins = histogram(&shown, *bins);
                if let [first, .., last] | [first @ last] = &view.bins[..] {
                    view.x = (first.from, last.to);
                }
                let counts = view.bins.iter().flat_map(|bin| &bin.counts);
                let most = counts.copied().max().unwrap_or(1).max(1);
                view.y = (0., most as f64 * HEADROOM);
            }
            Data::Heatmap {
                columns, values, ..
            } => {
                view.x = (0., *columns as f64);
                view.y = (0., (values.len() / columns) as f64);
            }
        }
        view
    }

    fn is_heatmap(&self) -> bool {
        matches!(self.chart.data, Data::Heatmap { .. })
    }

    fn frame(&self, size: Size) -> Frame {
        let titles = &self.chart.titles;
        let room = |text: &Option<String>, room: f64| if text.is_some() { room } else { 0. };
        let is_heatmap = self.is_heatmap();
        Frame {
            left: 44. + room(&titles.y, 20.),
            right: size.width - if is_heatmap { 66. } else { 22. },
            top: 14. + room(&titles.title, 22.),
            bottom: size.height - 29. - room(&titles.x, 18.),
            x: self.x,
            // The first row of a heatmap is at the top, like in a table.
            down: if is_heatmap {
                self.y
            } else {
                (self.y.1, self.y.0)
            },
        }
    }

    pub fn read_at(&self, size: Size, x: f64, y: f64) -> Option<Reading> {
        let at = self.frame(size);
        if !(at.left..=at.right).contains(&x) || !(0.0..=size.height).contains(&y) {
            return None;
        }
        let value = at.value_of_x(x);
        let slice = |from: f64, to: f64| {
            let (from, to) = (at.to_x(from), at.to_x(to));
            Some((from, at.top, to - from, at.bottom - at.top))
        };
        let shown = |value: Option<f64>| value.map_or(t("no value").to_owned(), pretty);
        let reading = match &self.chart.data {
            Data::Heatmap {
                name,
                columns,
                values,
            } => {
                let rows = values.len() / columns;
                let column = whole(value).min(columns - 1);
                let row = whole(at.value_of_y(y)).min(rows - 1);
                let (width, height) = self.heat_size(&at);
                Reading {
                    title: t!("row {row}, column {column}", row, column),
                    rows: vec![(0, name.clone(), shown(values[row * columns + column]))],
                    marks: Vec::new(),
                    area: Some((
                        at.left + column as f64 * width,
                        at.top + row as f64 * height,
                        width,
                        height,
                    )),
                }
            }
            _ if self.active.is_empty() => return None,
            Data::Lines(series) => {
                let near = |&index: &usize| {
                    let points = series[index].values.iter();
                    let far = |point: &(f64, f64)| (point.0 - value).abs();
                    let point = points.min_by(|a, b| far(a).total_cmp(&far(b)))?;
                    Some((index, *point))
                };
                let marks: Vec<_> = self.active.iter().filter_map(near).collect();
                Reading {
                    title: format!("x = {}", pretty(marks.first()?.1.0)),
                    rows: marks
                        .iter()
                        .map(|&(index, (_, y))| (index, series[index].name.clone(), pretty(y)))
                        .collect(),
                    marks: marks
                        .iter()
                        .map(|&(index, (x, y))| (index, at.to_x(x), at.to_y(y)))
                        .collect(),
                    area: None,
                }
            }
            Data::Bars { labels, series } => {
                let slot = whole(value).min(labels.len().checked_sub(1)?);
                let row = |&index: &usize| {
                    let one = &series[index];
                    (index, one.name.clone(), shown(one.values[slot]))
                };
                Reading {
                    title: labels[slot].clone(),
                    rows: self.active.iter().map(row).collect(),
                    marks: Vec::new(),
                    area: slice(slot as f64, slot as f64 + 1.),
                }
            }
            Data::Histogram { series, .. } => {
                let first = self.bins.first()?;
                let slot = whole((value - first.from) / (first.to - first.from));
                let bin = &self.bins[slot.min(self.bins.len() - 1)];
                let rows = self.active.iter().zip(&bin.counts);
                Reading {
                    title: t!(
                        "{from} to {to}",
                        from = pretty(bin.from),
                        to = pretty(bin.to)
                    ),
                    rows: rows
                        .map(|(&index, count)| {
                            (index, series[index].name.clone(), count.to_string())
                        })
                        .collect(),
                    marks: Vec::new(),
                    area: slice(bin.from, bin.to),
                }
            }
        };
        Some(reading)
    }

    fn heat_size(&self, at: &Frame) -> (f64, f64) {
        (
            (at.right - at.left) / self.x.1,
            (at.bottom - at.top) / self.y.1,
        )
    }

    pub fn svg(&self, size: Size, colors: &Colors) -> String {
        let Size { width, height } = size;
        let mut svg = Svg(format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
             viewBox=\"0 0 {width} {height}\" font-family=\"JetBrains Mono, monospace\" \
             font-size=\"11\">"
        ));
        if let Some(back) = colors.back {
            svg.rectangle(0., 0., width, height, back);
        }
        let at = self.frame(size);
        self.titles(&mut svg, size, &at, colors);
        if self.is_heatmap() || !self.active.is_empty() {
            self.axes(&mut svg, size, &at, colors);
            self.data(&mut svg, &at, colors);
        }
        svg.0.push_str("</svg>");
        svg.0
    }

    fn titles(&self, svg: &mut Svg, size: Size, at: &Frame, colors: &Colors) {
        let titles = &self.chart.titles;
        let middle = f64::midpoint(at.left, at.right);
        let room = at.right - at.left;
        if let Some(title) = &titles.title {
            let more = "font-family=\"Inter, sans-serif\" font-size=\"13\" font-weight=\"600\"";
            svg.words(title, middle, 14., "middle", room / 7.2, colors.text, more);
        }
        if let Some(name) = &titles.x {
            svg.words(
                name,
                middle,
                size.height - 9.,
                "middle",
                room / 6.6,
                colors.soft,
                "",
            );
        }
        if let Some(name) = &titles.y {
            let y = f64::midpoint(at.top, at.bottom);
            let more = format!("transform=\"rotate(-90 10 {y})\"");
            let room = (at.bottom - at.top) / 6.6;
            svg.words(name, 10., y, "middle", room, colors.soft, &more);
        }
    }

    fn axes(&self, svg: &mut Svg, size: Size, at: &Frame, colors: &Colors) {
        let is_heatmap = self.is_heatmap();
        let mut below = |text: &str, x: f64, room: f64| {
            svg.words(
                text,
                x,
                at.bottom + 19.,
                "middle",
                room / 6.6,
                colors.muted,
                "",
            );
        };
        let mut lines = Vec::new();
        if let Data::Bars { labels, .. } = &self.chart.data {
            let room = (at.right - at.left) / labels.len().max(1) as f64;
            // Rather leave labels out than cut them until nobody can read them.
            let longest = labels.iter().map(|label| label.chars().count()).max();
            let wanted = (longest.unwrap_or(0).min(8) as f64 * 6.6 + 6.).max(26.);
            let step = whole((wanted / room).ceil()).max(1);
            for (index, label) in labels.iter().enumerate().step_by(step) {
                below(label, at.to_x(index as f64 + 0.5), room * step as f64 - 6.);
            }
        } else {
            for value in ticks(self.x, (size.width / 82.).floor().clamp(2., 10.)) {
                if !is_heatmap {
                    let x = at.to_x(value).round() + 0.5;
                    lines.push(((x, at.top), (x, at.bottom), colors.edge));
                    below(&pretty(value), x, 60.);
                } else if value.fract() == 0. && value < self.x.1 {
                    below(&pretty(value), at.to_x(value + 0.5), 60.);
                }
            }
        }
        let only_whole = is_heatmap || matches!(self.chart.data, Data::Histogram { .. });
        for value in ticks(self.y, (size.height / 42.).floor().max(4.)) {
            if (only_whole && value.fract() != 0.) || (is_heatmap && value >= self.y.1) {
                continue;
            }
            let y = at
                .to_y(if is_heatmap { value + 0.5 } else { value })
                .round()
                + 0.5;
            if !is_heatmap {
                let color = if value == 0. {
                    blend(colors.line, colors.muted, 0.3)
                } else {
                    colors.edge
                };
                lines.push(((at.left, y), (at.right, y), color));
            }
            let words = pretty(value);
            svg.words(&words, at.left - 9., y, "end", 8., colors.muted, "");
        }
        for (from, to, color) in lines {
            svg.line(from, to, color);
        }
    }

    fn data(&self, svg: &mut Svg, at: &Frame, colors: &Colors) {
        match &self.chart.data {
            Data::Lines(series) => {
                for &index in &self.active {
                    let points = series[index].values.iter();
                    let points = points.map(|&(x, y)| (at.to_x(x), at.to_y(y)));
                    svg.curve(&thinned(&points.collect::<Vec<_>>()), series_color(index));
                }
            }
            Data::Bars { labels, series } => {
                for (slot, _) in labels.iter().enumerate() {
                    let shown = self.active.iter();
                    let heights = shown.map(|&index| series[index].values[slot]);
                    // Labels are separate things. Bins touch each other.
                    let (from, to) = (slot as f64 + 0.14, slot as f64 + 0.86);
                    self.bars(svg, at, (at.to_x(from), at.to_x(to)), heights);
                }
            }
            Data::Histogram { .. } => {
                for bin in &self.bins {
                    let heights = bin.counts.iter().map(|&count| Some(count as f64));
                    self.bars(svg, at, (at.to_x(bin.from), at.to_x(bin.to)), heights);
                }
            }
            Data::Heatmap {
                columns, values, ..
            } => self.heat(svg, at, *columns, values, colors),
        }
    }

    /// The bars of one label or bin, with a small gap between neighbors.
    fn bars(
        &self,
        svg: &mut Svg,
        at: &Frame,
        (from, to): Range,
        heights: impl Iterator<Item = Option<f64>>,
    ) {
        let width = (to - from) / self.active.len() as f64;
        let gap = match width {
            6.0.. => 2.,
            3.0.. => 1.,
            _ => 0.,
        };
        let zero = at.to_y(0.);
        for (place, (height, &index)) in heights.zip(&self.active).enumerate() {
            let Some(height) = height.filter(|&height| height != 0.) else {
                continue;
            };
            let end = at.to_y(height);
            svg.bar(
                from + place as f64 * width + gap / 2.,
                (width - gap).max(0.5),
                zero,
                end,
                series_color(index),
            );
        }
    }

    fn heat(
        &self,
        svg: &mut Svg,
        at: &Frame,
        columns: usize,
        values: &[Option<f64>],
        colors: &Colors,
    ) {
        let scale = HeatScale::new(values, colors);
        let (width, height) = self.heat_size(at);
        // Small ones overlap a little, or thin lines would show between them.
        let gap = if width.min(height) > 12. { 1. } else { -0.6 };
        for (row, values) in values.chunks(columns).enumerate() {
            let top = at.top + row as f64 * height;
            for (column, value) in values.iter().enumerate() {
                let Some(value) = *value else { continue };
                let left = at.left + column as f64 * width;
                let (width, height) = (width - gap, height - gap);
                svg.rectangle(left, top, width, height, scale.color(value));
            }
        }
        let (low, high) = scale.range;
        const STEPS: u32 = 32;
        let step = (at.bottom - at.top) / f64::from(STEPS);
        for index in 0..STEPS {
            let share = (f64::from(index) + 0.5) / f64::from(STEPS);
            let color = scale.color(high - share * (high - low));
            let y = at.top + f64::from(index) * step;
            svg.rectangle(at.right + 12., y, 8., step + 0.4, color);
        }
        let mut limit = |value: f64, y: f64| {
            let words = digits(value, 3);
            svg.words(&words, at.right + 24., y, "start", 6., colors.muted, "");
        };
        limit(high, at.top + 5.);
        limit(low, at.bottom - 5.);
    }
}

/// Thousands of points in one column of pixels look like four of them.
fn thinned(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let is_sorted = points.is_sorted_by(|a, b| a.0 <= b.0);
    if points.len() < 2000 || !is_sorted {
        return points.to_vec();
    }
    let column = |point: &(f64, f64)| (point.0 * 2.).floor();
    #[allow(clippy::float_cmp)] // Both are whole numbers.
    let columns = points.chunk_by(|a, b| column(a) == column(b));
    let mut kept = Vec::new();
    for points in columns {
        let by_height = |a: &&(f64, f64), b: &&(f64, f64)| a.1.total_cmp(&b.1);
        let ends = [points.first(), points.last()];
        let extremes = [
            points.iter().min_by(by_height),
            points.iter().max_by(by_height),
        ];
        kept.extend(ends[0]);
        kept.extend(extremes.into_iter().flatten());
        kept.extend(ends[1]);
    }
    kept
}

struct Svg(String);

impl Svg {
    fn rectangle(&mut self, x: f64, y: f64, width: f64, height: f64, color: u32) {
        let _ = write!(
            self.0,
            "<rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{width:.2}\" height=\"{height:.2}\" \
             fill=\"#{color:06x}\"/>"
        );
    }

    fn line(&mut self, from: (f64, f64), to: (f64, f64), color: u32) {
        let _ = write!(
            self.0,
            "<path d=\"M{} {}L{} {}\" stroke=\"#{color:06x}\"/>",
            from.0, from.1, to.0, to.1
        );
    }

    /// Round where it ends, flat on the zero line.
    fn bar(&mut self, x: f64, width: f64, zero: f64, end: f64, color: u32) {
        let radius = 4f64.min(width / 2.).min((end - zero).abs());
        let turn = if end < zero { radius } else { -radius };
        let right = x + width;
        let (near, inner) = (end + turn, right - radius);
        let _ = write!(
            self.0,
            "<path d=\"M{x:.2} {zero:.2}V{near:.2}Q{x:.2} {end:.2} {:.2} {end:.2}H{inner:.2}\
             Q{right:.2} {end:.2} {right:.2} {near:.2}V{zero:.2}Z\" fill=\"#{color:06x}\"/>",
            x + radius
        );
    }

    fn curve(&mut self, points: &[(f64, f64)], color: u32) {
        if let [(x, y)] = points {
            let _ = write!(
                self.0,
                "<circle cx=\"{x:.2}\" cy=\"{y:.2}\" r=\"4\" fill=\"#{color:06x}\"/>"
            );
            return;
        }
        let _ = write!(
            self.0,
            "<polyline fill=\"none\" stroke=\"#{color:06x}\" stroke-width=\"2.35\" \
             stroke-linejoin=\"round\" stroke-linecap=\"round\" points=\""
        );
        for (x, y) in points {
            let _ = write!(self.0, "{x:.2},{y:.2} ");
        }
        self.0.push_str("\"/>");
    }

    /// `y` is the middle of the letters, and `room` how many of them fit.
    #[allow(clippy::too_many_arguments)] // Each one is a property of the text.
    fn words(
        &mut self,
        text: &str,
        x: f64,
        y: f64,
        anchor: &str,
        room: f64,
        color: u32,
        more: &str,
    ) {
        let room = whole(room).max(1);
        let is_long = text.chars().count() > room;
        let shown = if is_long { room - 1 } else { room };
        let _ = write!(
            self.0,
            "<text x=\"{x:.2}\" y=\"{y:.2}\" dy=\"0.35em\" text-anchor=\"{anchor}\" \
             fill=\"#{color:06x}\" {more}>"
        );
        for letter in text.chars().take(shown) {
            match letter {
                '&' => self.0.push_str("&amp;"),
                '<' => self.0.push_str("&lt;"),
                letter if letter.is_control() => self.0.push(' '),
                // XML knows no such letters.
                '\u{fffe}' | '\u{ffff}' => self.0.push('\u{fffd}'),
                letter => self.0.push(letter),
            }
        }
        self.0
            .push_str(if is_long { "…</text>" } else { "</text>" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::Titles;

    const SIZE: Size = Size {
        width: 800.,
        height: 210.,
    };

    fn chart(data: Data) -> Chart {
        let titles = Titles::default();
        Chart { titles, data }
    }

    fn named<T>(name: &str, values: Vec<T>) -> Named<T> {
        let name = name.to_owned();
        Named { name, values }
    }

    fn view(chart: &Chart) -> View<'_> {
        View::new(chart, &HashSet::new())
    }

    #[test]
    fn ticks_are_round() {
        let shown = |range, count| -> Vec<_> {
            let ticks = ticks(range, count);
            ticks.into_iter().map(pretty).collect()
        };
        assert_eq!(shown((0., 1.), 4.), ["0", "0.25", "0.5", "0.75", "1"]);
        assert_eq!(shown((-3., 12.), 4.), ["0", "5", "10"]);
        assert_eq!(pretty(1_234_567.), "1235000");
        assert_eq!(pretty(-1.23456e-9), "-1.235e-9");
        assert_eq!(pretty(0.1 + 0.2), "0.3");
    }

    #[test]
    fn bins_have_every_value() {
        let one = named("a", (0..100).map(f64::from).collect());
        let bins = histogram(&[&one], None);
        assert_eq!(bins.iter().map(|bin| bin.counts[0]).sum::<usize>(), 100);
        assert!((bins[0].from, bins[0].to) == (0., 10.), "{bins:?}");
        assert_eq!(histogram(&[&one], Some(3)).len(), 3);
        assert!(histogram(&[&named("a", vec![])], None).is_empty());
        assert_eq!(histogram(&[&named("a", vec![5.; 9])], None).len(), 4);
    }

    #[test]
    fn finds_what_is_under_the_pointer() {
        let lines = chart(Data::Lines(vec![
            named("a", vec![(0., 0.), (10., 4.)]),
            named("b", vec![(9., 1.)]),
        ]));
        let reading = view(&lines).read_at(SIZE, 770., 100.).unwrap();
        assert_eq!(reading.title, "x = 10");
        assert_eq!(reading.rows[1], (1, "b".into(), "1".into()));
        assert!((reading.marks[0].1 - 778.).abs() < 1e-9);
        assert_eq!(view(&lines).read_at(SIZE, 10., 100.), None);
        let hidden = View::new(&lines, &HashSet::from([0, 1]));
        assert_eq!(hidden.read_at(SIZE, 400., 100.), None);

        let bars = chart(Data::Bars {
            labels: vec!["x".into(), "y".into()],
            series: vec![named("s", vec![Some(2.), None])],
        });
        let reading = view(&bars).read_at(SIZE, 700., 100.).unwrap();
        assert_eq!(reading.title, "y");
        assert_eq!(reading.rows, [(0, "s".into(), "no value".into())]);

        let heat = chart(Data::Heatmap {
            name: "h".into(),
            columns: 2,
            values: vec![Some(1.), Some(2.), None, Some(4.)],
        });
        let reading = view(&heat).read_at(SIZE, 700., 170.).unwrap();
        assert_eq!(reading.title, "row 1, column 1");
        assert_eq!(reading.rows[0].2, "4");
    }

    #[test]
    fn draws_every_kind_with_any_numbers() {
        let odd = [0., -0., 5e-324, 1e15, f64::MAX, f64::MIN];
        for value in odd {
            let titles = Titles {
                title: Some("a < b & \u{1}".into()),
                x: Some("x".into()),
                y: Some("y".repeat(300)),
            };
            for data in [
                Data::Lines(vec![named("a", vec![(value, value), (1., value)])]),
                Data::Lines(vec![named("a", vec![(value, value)])]),
                Data::Lines(Vec::new()),
                Data::Bars {
                    labels: vec!["a".into()],
                    series: vec![named("a", vec![Some(value)])],
                },
                Data::Histogram {
                    bins: None,
                    series: vec![named("a", vec![value])],
                },
                Data::Heatmap {
                    name: "a".into(),
                    columns: 1,
                    values: vec![Some(value), None],
                },
            ] {
                let titles = titles.clone();
                let chart = Chart { titles, data };
                let svg = view(&chart).svg(SIZE, &Colors::default());
                assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
                assert!(svg.contains("a &lt; b &amp;  "));
                view(&chart).read_at(SIZE, 300., 100.);
            }
        }
    }

    #[test]
    fn long_lines_keep_their_shape() {
        let points: Vec<_> = (0..20_000)
            .map(|index| (f64::from(index) / 100., f64::from(index % 7)))
            .collect();
        let kept = thinned(&points);
        assert!(kept.len() < 2000);
        assert_eq!((kept[0], kept[kept.len() - 1]), (points[0], points[19_999]));
        assert!(kept.iter().any(|point| point.1 == 6.));
    }
}
