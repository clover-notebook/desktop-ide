use std::time::{Duration, Instant};

use gpui_kit::{prelude::*, *};

use super::{Grid, Picture, SceneKind};
use crate::look::{Look, c, look, zoom};

const FRAME: Duration = Duration::from_millis(80);
pub const LINE_HEIGHT: f32 = 1.9;
/// Letters are 0.6 times as wide as their size in every code font we include.
const LETTER: f32 = 0.6;

/// Shows a scene in the space it gets, behind everything else there.
pub struct ArtView {
    kind: SceneKind,
    picture: Option<Picture>,
    start: Instant,
    ticking: bool,
    seed: u32,
}

impl ArtView {
    pub fn new(kind: SceneKind) -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |time| time.subsec_nanos());
        Self {
            kind,
            picture: None,
            start: Instant::now(),
            ticking: false,
            seed,
        }
    }

    /// Draws the next moment soon, as long as someone draws this one.
    fn tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.ticking || cx.reduce_motion() || !window.is_window_active() {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FRAME).await;
            let _ = this.update(cx, |this, cx| {
                this.ticking = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let look = look(cx).clone();
        // Large pictures use larger letters, so that they never have too many.
        let wide = match self.kind {
            SceneKind::Clovers => px(7.1 * zoom(cx)),
            SceneKind::Hills => (bounds.size.width / 230.).clamp(px(6.), px(14.)),
        };
        let tall = wide * LINE_HEIGHT;
        let columns = (bounds.size.width / wide) as usize;
        let rows = (bounds.size.height / tall).ceil() as usize;
        let fits = |picture: &Picture| (picture.grid.columns, picture.grid.rows) == (columns, rows);
        if !self.picture.as_ref().is_some_and(fits) {
            self.picture = Some(Picture::new(
                self.kind,
                columns,
                rows,
                LINE_HEIGHT,
                self.seed,
            ));
        }
        let Some(picture) = &mut self.picture else {
            return;
        };
        let moving = !cx.reduce_motion();
        picture.draw(moving.then(|| self.start.elapsed().as_secs_f32() / look.motion));

        paint_grid(&picture.grid, bounds, wide, &look, window);
    }
}

/// Paints the characters of a grid from the bottom of a place upwards.
pub fn paint_grid(
    grid: &Grid,
    bounds: Bounds<Pixels>,
    wide: Pixels,
    look: &Look,
    window: &mut Window,
) {
    let tall = wide * LINE_HEIGHT;
    let mut font = look.code_font.clone();
    font.weight = FontWeight::SEMIBOLD;
    let size = wide / LETTER;
    // Every letter is shaped once, since shaping whole lines that change all
    // the time would be the slow part.
    let letters: SharedString = (32u8..127).map(char::from).collect::<String>().into();
    let run = TextRun {
        len: letters.len(),
        font,
        color: c(look.accent),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(letters, size, &[run], Some(wide));
    let mut glyphs = [None; 95];
    for run in &shaped.runs {
        for glyph in run.glyphs.iter() {
            if let Some(place) = glyphs.get_mut(glyph.index) {
                *place = Some((run.font_id, glyph.id));
            }
        }
    }
    let colors = [
        look.accent,
        look.func,
        look.keyword,
        look.number,
        look.bad,
        look.muted,
    ]
    .map(c);
    let bottom = bounds.bottom() - tall * grid.rows as f32;
    for row in 0..grid.rows {
        let y = bottom + tall * row as f32 + (tall + size * 0.7) / 2.;
        for (column, (char, light, ink)) in grid.row(row).enumerate() {
            if char == ' ' {
                continue;
            }
            let Some(Some((font, glyph))) = glyphs.get(char as usize - 32) else {
                continue;
            };
            let mut color = colors[ink as usize];
            if light > 0.62 && look.dark {
                color.l += (0.95 - color.l) * (light - 0.62) / 0.38 * 0.8;
            }
            color.a = (0.12 + light * 1.3).min(1.);
            let origin = point(bounds.left() + wide * column as f32, y);
            let _ = window.paint_glyph(origin, *font, *glyph, size, color);
        }
    }
}

impl Render for ArtView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tick(window, cx);
        let this = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    this.update(cx, |this, cx| this.paint(bounds, window, cx));
                });
            },
        )
        .size_full()
    }
}
