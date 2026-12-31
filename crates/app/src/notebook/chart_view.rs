//! A chart in the output of a cell. `clover_cells::drawing` draws it as an SVG
//! picture, which is turned into pixels in the background. Only what follows the
//! pointer is drawn here.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_cells::charts::{Chart, Data};
use clover_cells::drawing::{Colors, Reading, Size, View, series_color};
use clover_cells::media::encode_png;
use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u, zoom};
use crate::save_file::save_file;
use crate::widgets::{Reachable, column, icon, icon_button, row, text};

const HEIGHT: f32 = 230.;
const LARGE_HEIGHT: f32 = 520.;
/// A saved picture is as sharp as on a screen with twice the pixels.
const SAVED_SCALE: f64 = 2.;

/// What a picture was made for.
#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    size: Size,
    /// Pixels of the screen for each of its units.
    scale: f64,
    colors: Colors,
    hidden: HashSet<usize>,
}

pub struct ChartView {
    chart: Arc<Chart>,
    /// Where a saved picture goes first.
    folder: PathBuf,
    is_large: bool,
    /// Series that a click on their name took away.
    hidden: HashSet<usize>,
    /// In the units of the drawing.
    pointer: Option<(f64, f64)>,
    place: Bounds<Pixels>,
    drawn: Option<Wanted>,
    /// The picture lacks what came since.
    is_outdated: bool,
    is_drawing: bool,
    picture: Option<Arc<RenderImage>>,
    _drawing: Task<()>,
}

fn colors(look: &Look, back: Option<Color>) -> Colors {
    let rgb = |color: Color| color.0 >> 8;
    Colors {
        text: rgb(look.fg),
        soft: rgb(look.soft),
        muted: rgb(look.muted),
        line: rgb(look.line),
        edge: rgb(look.edge),
        accent: rgb(look.accent),
        back: back.map(rgb),
    }
}

/// A number of the drawing as one of the window.
#[allow(clippy::cast_possible_truncation)]
fn small(value: f64) -> f32 {
    value as f32
}

fn draw(
    chart: &Chart,
    wanted: &Wanted,
    renderer: &SvgRenderer,
) -> Result<Arc<RenderImage>, String> {
    let svg = View::new(chart, &wanted.hidden).svg(wanted.size, &wanted.colors);
    let parsed = renderer.parse_svg(svg.as_bytes());
    let pixels = |length: f64| DevicePixels::from(small(length * wanted.scale).round() as i32);
    let size = size(pixels(wanted.size.width), pixels(wanted.size.height));
    let picture = parsed.and_then(|svg| renderer.render_parsed(&svg, SvgSize::ExactSize(size)));
    picture.map_err(|error| t!("The chart can't be drawn: {error}.", error))
}

/// What a saved file has inside. Its name decides between a drawing and pixels.
fn file_of(
    chart: &Chart,
    wanted: &Wanted,
    renderer: &SvgRenderer,
    path: &Path,
) -> Result<Vec<u8>, String> {
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
    {
        let view = View::new(chart, &wanted.hidden);
        return Ok(view.svg(wanted.size, &wanted.colors).into_bytes());
    }
    let picture = draw(chart, wanted, renderer)?;
    let size = picture.size(0);
    let mut pixels = picture.as_bytes(0).unwrap_or_default().to_vec();
    // The window has blue first.
    pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|pixel| pixel.swap(0, 2));
    let side = |side: DevicePixels| u32::try_from(i32::from(side)).unwrap_or(0);
    encode_png(&pixels, side(size.width), side(size.height), 4)
}

impl ChartView {
    pub fn new(chart: Arc<Chart>, folder: &Path, is_large: bool, cx: &mut Context<Self>) -> Self {
        // The window keeps pixels until it is told that nobody needs them.
        cx.on_release(|this, cx| {
            if let Some(picture) = this.picture.take() {
                cx.drop_image(picture, None);
            }
        })
        .detach();
        Self {
            chart,
            folder: folder.to_owned(),
            is_large,
            hidden: HashSet::new(),
            pointer: None,
            place: Bounds::default(),
            drawn: None,
            is_outdated: false,
            is_drawing: false,
            picture: None,
            _drawing: Task::ready(()),
        }
    }

    /// Shows more of it. What someone hid stays hidden.
    pub fn change(&mut self, chart: Chart, cx: &mut Context<Self>) {
        if *self.chart != chart {
            self.chart = Arc::new(chart);
            self.is_outdated = true;
            cx.notify();
        }
    }

    fn size(&self, cx: &App) -> Size {
        let zoom = f64::from(zoom(cx));
        Size {
            width: f64::from(f32::from(self.place.size.width)) / zoom,
            height: f64::from(f32::from(self.place.size.height)) / zoom,
        }
    }

    /// Makes a new picture if the last one doesn't fit anymore. Until it is ready,
    /// the last one stays.
    fn refresh(&mut self, window: &Window, cx: &mut Context<Self>) {
        let wanted = Wanted {
            size: self.size(cx),
            scale: f64::from(window.scale_factor() * zoom(cx)),
            colors: colors(look(cx), None),
            hidden: self.hidden.clone(),
        };
        let has_room = wanted.size.width > 120. && wanted.size.height > 80.;
        let is_same = self.drawn.as_ref() == Some(&wanted);
        // A chart that grows all the time would never be finished if each change began
        // a new picture.
        if !has_room || is_same && (!self.is_outdated || self.is_drawing) {
            return;
        }
        self.is_outdated = false;
        self.is_drawing = true;
        self.drawn = Some(wanted.clone());
        let (chart, renderer) = (self.chart.clone(), cx.svg_renderer());
        let work = cx
            .background_executor()
            .spawn(async move { draw(&chart, &wanted, &renderer) });
        self._drawing = cx.spawn(async move |this, cx| {
            let picture = work.await;
            let _ = this.update(cx, |this, cx| {
                this.is_drawing = false;
                if let Ok(picture) = picture
                    && let Some(last) = this.picture.replace(picture)
                {
                    cx.drop_image(last, None);
                }
                cx.notify();
            });
        });
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = Wanted {
            size: self.size(cx),
            scale: SAVED_SCALE,
            colors: colors(look(cx), Some(look(cx).cell)),
            hidden: self.hidden.clone(),
        };
        let (chart, renderer) = (self.chart.clone(), cx.svg_renderer());
        let title = self.chart.titles.title.clone().unwrap_or_default();
        let make = move |path: &Path| file_of(&chart, &wanted, &renderer, path);
        save_file(&title, "chart", "png", &self.folder, make, window, cx);
    }

    fn expand(&self, window: &mut Window, cx: &mut Context<Self>) {
        let large = cx.new(|cx| {
            let mut large = Self::new(self.chart.clone(), &self.folder, true, cx);
            large.hidden.clone_from(&self.hidden);
            large
        });
        let title: SharedString = match &self.chart.titles.title {
            Some(title) => title.clone().into(),
            None => t("Chart").into(),
        };
        let wide = f32::from(window.viewport_size().width) - 80.;
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .w(px(wide.min(1240. * zoom(cx))))
                .title(title.clone())
                .child(large.clone())
        });
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let is_heatmap = matches!(self.chart.data, Data::Heatmap { .. });
        let names = self.chart.names().into_iter().enumerate();
        let names = names.map(|(index, name)| {
            let words = text(name.to_owned(), 12., look.soft).truncate();
            if is_heatmap {
                return words.into_any_element();
            }
            let is_hidden = self.hidden.contains(&index);
            let hover = c(look.hover);
            row()
                .id(("series", index))
                .role(Role::Button)
                .reachable(cx)
                .aria_label(if is_hidden {
                    t!("Show {name}", name)
                } else {
                    t!("Hide {name}", name)
                })
                .h(u(24.))
                .max_w(u(260.))
                .px(u(7.))
                .gap(u(7.))
                .rounded(u(6.))
                .hover(move |style| style.bg(hover))
                .when(is_hidden, |name| name.opacity(0.4))
                .child(dot(index))
                .child(words)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.hidden.remove(&index) {
                        this.hidden.insert(index);
                    }
                    cx.notify();
                }))
                .into_any_element()
        });
        let names = row()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .gap(u(4.))
            .children(names);
        let save = icon_button("save-chart", "download", t("Save as a picture"), cx)
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        let expand = (!self.is_large).then(|| {
            icon_button("expand-chart", "maximize-2", t("Show it larger"), cx)
                .on_click(cx.listener(|this, _, window, cx| this.expand(window, cx)))
        });
        row()
            .items_start()
            .gap(u(4.))
            .child(names)
            .child(save)
            .children(expand)
            .into_any_element()
    }
}

fn dot(series: usize) -> Div {
    let color = rgb(series_color(series));
    div().flex_none().size(u(8.)).rounded_full().bg(color)
}

/// What the pointer is on, drawn over the picture.
fn render_reading(
    reading: &Reading,
    has_colors: bool,
    pointer: (f64, f64),
    size: Size,
    look: &Look,
) -> Vec<Div> {
    let at = |value: f64| u(small(value));
    let mut parts = Vec::new();
    if let Some((left, top, width, height)) = reading.area {
        let area = div().absolute().left(at(left)).top(at(top));
        let area = area.w(at(width)).h(at(height));
        parts.push(area.bg(c(look.fg).opacity(0.12)));
    }
    if !reading.marks.is_empty() {
        let line = div().absolute().left(at(pointer.0)).top_0().bottom_0();
        parts.push(line.w(px(1.)).bg(c(look.muted).opacity(0.6)));
    }
    for &(series, x, y) in &reading.marks {
        let mark = div()
            .absolute()
            .left(at(x - 5.))
            .top(at(y - 5.))
            .size(u(10.));
        let color = rgb(series_color(series));
        let mark = mark.rounded_full().bg(color).border_2();
        parts.push(mark.border_color(c(look.cell)));
    }
    const MOST_ROWS: usize = 8;
    let rows = reading.rows.iter().take(MOST_ROWS);
    let rows = rows.map(|(series, name, value)| {
        row()
            .gap(u(7.))
            .when(has_colors, |row| row.child(dot(*series)))
            .child(
                text(name.clone(), 11.5, look.soft)
                    .max_w(u(180.))
                    .truncate(),
            )
            .child(text(value.clone(), 11.5, look.fg).font(look.code_font.clone()))
    });
    let more = reading.rows.len().saturating_sub(MOST_ROWS);
    let probe = column()
        .absolute()
        .top(u(10.))
        .px(u(10.))
        .py(u(7.))
        .gap(u(3.))
        .rounded(u(8.))
        .border_1()
        .border_color(c(look.line))
        .bg(look.floating())
        .child(text(reading.title.clone(), 11.5, look.fg).font_weight(FontWeight::SEMIBOLD))
        .children(rows)
        .when(more > 0, |probe| {
            probe.child(text(t!("and {more} more", more), 11.5, look.muted))
        });
    // On the side with more room.
    parts.push(if pointer.0 > size.width / 2. {
        probe.right(at(size.width - pointer.0 + 14.))
    } else {
        probe.left(at(pointer.0 + 14.))
    });
    parts
}

impl Render for ChartView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(window, cx);
        let look = look(cx).clone();
        let size = self.size(cx);
        let reading = self.pointer.and_then(|(x, y)| {
            let view = View::new(&self.chart, &self.hidden);
            Some((view.read_at(size, x, y)?, (x, y)))
        });
        let has_colors = !matches!(self.chart.data, Data::Heatmap { .. });
        let over =
            reading.map(|(reading, at)| render_reading(&reading, has_colors, at, size, &look));
        let this = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let last = this.update(cx, |this, _| std::mem::replace(&mut this.place, bounds));
                if last.size != bounds.size {
                    // The window ignores such a wish while it draws.
                    let this = this.clone();
                    cx.defer(move |cx| this.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, (), _, _| {},
        );
        let is_waiting = self.picture.is_none();
        let picture = self.picture.clone().map(|picture| {
            img(picture)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Fill)
        });
        let height = if self.is_large { LARGE_HEIGHT } else { HEIGHT };
        let chart = div()
            .id("chart")
            .role(Role::Image)
            .aria_label(self.chart.description())
            .relative()
            .w_full()
            .h(u(height))
            .child(measure.absolute().size_full())
            .children(picture)
            .children(over.into_iter().flatten())
            .when(is_waiting, |chart| {
                let sign = row().size_full().justify_center();
                chart.child(sign.child(icon("chart-line", 22., look.hint)))
            })
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let zoom = zoom(cx);
                let from = event.position - this.place.origin;
                let unit = |length: Pixels| f64::from(f32::from(length) / zoom);
                this.pointer = Some((unit(from.x), unit(from.y)));
                cx.notify();
            }))
            .on_hover(cx.listener(|this, is_over: &bool, _, cx| {
                if !is_over {
                    this.pointer = None;
                    cx.notify();
                }
            }));
        column()
            .w_full()
            .gap(u(4.))
            .child(self.render_bar(cx))
            .child(chart)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use clover_cells::charts::Titles;

    use super::*;
    use crate::assets::Assets;

    /// The fonts of charts come from the app, whatever the computer has.
    #[test]
    fn draws_words_and_bars() {
        let chart = |title: Option<&str>| Chart {
            titles: Titles {
                title: title.map(str::to_owned),
                ..Titles::default()
            },
            data: Data::Lines(Vec::new()),
        };
        let wanted = Wanted {
            size: Size {
                width: 300.,
                height: 200.,
            },
            scale: 2.,
            colors: Colors {
                text: 0xff_ffff,
                back: Some(0),
                ..Colors::default()
            },
            hidden: HashSet::new(),
        };
        let renderer = SvgRenderer::new(Arc::new(Assets));
        let light = |chart: &Chart| {
            let picture = draw(chart, &wanted, &renderer).unwrap();
            assert_eq!(picture.size(0).width, DevicePixels(600));
            let pixels = picture.as_bytes(0).unwrap().as_chunks::<4>().0;
            pixels.iter().filter(|pixel| pixel[0] > 200).count()
        };
        assert_eq!(light(&chart(None)), 0);
        assert!(light(&chart(Some("Title"))) > 50);

        let saved = |name: &str| {
            let mut wanted = wanted.clone();
            wanted.colors.back = Some(0x12_34_56);
            file_of(&chart(None), &wanted, &renderer, Path::new(name)).unwrap()
        };
        assert!(saved("chart.svg").starts_with(b"<svg"));
        let plain = [0x12, 0x34, 0x56, 0xff].repeat(600 * 400);
        assert_eq!(saved("chart.png"), encode_png(&plain, 600, 400, 4).unwrap());
    }
}
