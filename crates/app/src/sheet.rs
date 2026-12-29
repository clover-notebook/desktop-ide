//! A picture that is larger than its place: where it is, how large it is drawn, and
//! words in it. The code map and the drawing of the memory are such pictures.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use clover_words::t;
use gpui_kit::*;

use crate::look::{c, look, u, zoom};
use crate::widgets::{icon_button, row, text};

/// How large a picture can be drawn, compared with its natural size.
const SCALES: Range<f32> = 0.08..2.5;
/// Fit never makes it larger than this.
const NATURAL: f32 = 1.;
/// Around the whole picture.
const MARGIN: f32 = 28.;
/// Smaller letters than this are only gray noise.
const SMALLEST: f32 = 3.5;

pub struct Sheet {
    /// The point of the picture in the left upper corner, and how large it is drawn.
    pub corner: (f32, f32),
    pub scale: f32,
    pub needs_fit: bool,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Default for Sheet {
    fn default() -> Self {
        Self {
            corner: (0., 0.),
            scale: 1.,
            needs_fit: true,
            bounds: Rc::default(),
        }
    }
}

impl Sheet {
    /// Pixels of the window for one unit of the picture.
    fn factor(&self, cx: &App) -> f32 {
        self.scale * zoom(cx)
    }

    /// How much of the picture fits in its place.
    pub fn view_size(&self, cx: &App) -> (f32, f32) {
        let size = self.bounds.get().size;
        let factor = self.factor(cx);
        (
            f32::from(size.width) / factor,
            f32::from(size.height) / factor,
        )
    }

    /// The place in the picture under the pointer.
    pub fn inside(&self, position: Point<Pixels>, cx: &App) -> (f32, f32) {
        let from = position - self.bounds.get().origin;
        let factor = self.factor(cx);
        (
            self.corner.0 + f32::from(from.x) / factor,
            self.corner.1 + f32::from(from.y) / factor,
        )
    }

    pub fn zoom_at(&mut self, position: Point<Pixels>, change: f32, cx: &App) {
        let (x, y) = self.inside(position, cx);
        self.scale = (self.scale * change).clamp(SCALES.start, SCALES.end);
        let now = self.inside(position, cx);
        self.corner.0 += x - now.0;
        self.corner.1 += y - now.1;
    }

    pub fn zoom_by(&mut self, change: f32, cx: &App) {
        self.zoom_at(self.bounds.get().center(), change, cx);
    }

    /// Shows everything: left, top, right and bottom.
    pub fn fit(&mut self, (left, top, right, bottom): (f32, f32, f32, f32), cx: &App) {
        let size = self.bounds.get().size;
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        if width < 1. || height < 1. {
            return;
        }
        self.needs_fit = false;
        let scale = (width / zoom(cx) / (right - left + 2. * MARGIN))
            .min(height / zoom(cx) / (bottom - top + 2. * MARGIN));
        self.scale = scale.clamp(SCALES.start, NATURAL);
        let (width, height) = self.view_size(cx);
        self.corner = ((left + right - width) / 2., (top + bottom - height) / 2.);
    }

    /// The pointer pulls the picture along.
    pub fn pull(&mut self, by: Point<Pixels>, cx: &App) {
        let factor = self.factor(cx);
        self.corner.0 -= f32::from(by.x) / factor;
        self.corner.1 -= f32::from(by.y) / factor;
    }

    pub fn scroll(&mut self, event: &ScrollEvent, cx: &App) {
        match event.delta {
            // Two fingers on a touchpad move the picture, and a wheel makes it larger.
            ScrollDelta::Pixels(by) if !event.modifiers.secondary(cx) => self.pull(by, cx),
            ScrollDelta::Pixels(by) => {
                self.zoom_at(event.position, (f32::from(by.y) / 200.).exp(), cx);
            }
            ScrollDelta::Lines(by) => {
                self.zoom_at(event.position, 1.12_f32.powf(by.y.clamp(-4., 4.)), cx);
            }
        }
    }

    /// Whether this key moves the picture or changes its size.
    pub fn on_key(&mut self, key: &str, cx: &App) -> bool {
        let step = 80. / self.scale;
        match key {
            "left" => self.corner.0 -= step,
            "right" => self.corner.0 += step,
            "up" => self.corner.1 -= step,
            "down" => self.corner.1 += step,
            "+" | "=" => self.zoom_by(1.2, cx),
            "-" => self.zoom_by(1. / 1.2, cx),
            "0" => self.needs_fit = true,
            _ => return false,
        }
        true
    }

    pub fn view(&self, bounds: Bounds<Pixels>, cx: &App) -> View {
        View {
            origin: bounds.origin,
            corner: self.corner,
            factor: self.factor(cx),
        }
    }

    /// The buttons in the corner of the picture. `of` finds it again.
    pub fn controls<T: 'static>(
        &self,
        of: impl Fn(&mut T) -> &mut Self + Copy + 'static,
        cx: &mut Context<T>,
    ) -> Div {
        let look = look(cx).clone();
        let percent = format!("{:.0} %", self.scale * 100.);
        let button = |id: &'static str, sign: &'static str, about: &'static str| {
            icon_button(id, sign, about, cx)
        };
        let smaller = button("sheet-smaller", "minus", t("Smaller"));
        let larger = button("sheet-larger", "plus", t("Larger"));
        let whole = button("sheet-fit", "maximize-2", t("Show everything"));
        let change = |by: f32| {
            cx.listener(move |this: &mut T, _: &ClickEvent, _, cx| {
                of(this).zoom_by(by, cx);
                cx.notify();
            })
        };
        row()
            .absolute()
            .left(u(12.))
            .bottom(u(12.))
            .p(u(3.))
            .gap(u(1.))
            .rounded(u(9.))
            .bg(c(look.panel))
            .border_1()
            .border_color(c(look.line))
            .occlude()
            .child(smaller.on_click(change(1. / 1.2)))
            .child(text(percent, 12., look.muted).w(u(44.)).text_center())
            .child(larger.on_click(change(1.2)))
            .child(whole.on_click(cx.listener(move |this, _, _, cx| {
                of(this).needs_fit = true;
                cx.notify();
            })))
    }
}

/// How the picture lies in the window.
#[derive(Clone, Copy)]
pub struct View {
    origin: Point<Pixels>,
    corner: (f32, f32),
    factor: f32,
}

impl View {
    pub fn at(&self, (x, y): (f32, f32)) -> Point<Pixels> {
        self.origin
            + point(
                px((x - self.corner.0) * self.factor),
                px((y - self.corner.1) * self.factor),
            )
    }

    pub fn long(&self, length: f32) -> Pixels {
        px(length * self.factor)
    }

    pub fn area(&self, place: (f32, f32), width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(self.at(place), size(self.long(width), self.long(height)))
    }

    /// The triangle at the end of an arrow. `direction` is 1 to the right and -1 to the
    /// left.
    pub fn tip(&self, end: (f32, f32), direction: f32, color: Hsla, window: &mut Window) {
        let back = end.0 - direction * 10.;
        let mut head = PathBuilder::fill();
        head.move_to(self.at(end));
        head.line_to(self.at((back, end.1 - 5.)));
        head.line_to(self.at((back, end.1 + 5.)));
        head.close();
        if let Ok(head) = head.build() {
            window.paint_path(head, color);
        }
    }
}

pub struct Words {
    pub size: f32,
    pub font: Font,
    pub color: Hsla,
}

/// Writes one line, and cuts it where its room ends.
pub fn write(
    text: impl Into<SharedString>,
    at: (f32, f32),
    width: f32,
    words: &Words,
    view: &View,
    window: &mut Window,
    cx: &mut App,
) {
    let font_size = words.size * view.factor;
    if font_size < SMALLEST {
        return;
    }
    let text: SharedString = text.into();
    let system = window.text_system().clone();
    // Its letters have one width, so the text is cut before it is shaped.
    let id = system.resolve_font(&words.font);
    let letter = system.advance(id, px(font_size), 'm').map(|it| it.width);
    let letter = letter.unwrap_or(px(font_size * 0.6));
    let most = (f32::from(view.long(width)) / f32::from(letter)).max(1.) as usize;
    let shown: SharedString = clover_map::drawing::shorten(&text, most).into();
    let run = TextRun {
        len: shown.len(),
        font: words.font.clone(),
        color: words.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = system.shape_line(shown, px(font_size), &[run], None);
    let height = px(font_size * 1.35);
    let _ = shaped.paint(view.at(at), height, TextAlign::Left, None, window, cx);
}
