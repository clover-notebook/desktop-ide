//! Draws the functions, values and arrows that are in view.

use clover_debug::drawn::layout::{
    Arrow, Card, CardKind, Item, Look as Kind, SIZE, SMALL, SMALL_LETTER,
};
use clover_settings::themes::Color;
use gpui_kit::*;

use super::DrawingPage;
use crate::look::{Look, c, look};
use crate::sheet::{View, Words, write};

/// Where the title of a card is.
const PAD: f32 = 12.;

impl DrawingPage {
    pub(super) fn draw(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let look = look(cx).clone();
        let view = self.sheet.view(bounds, cx);
        let drawing = self.drawing.clone();
        let is_seen = |x: f32, y: f32, width: f32, height: f32| {
            view.area((x, y), width, height).intersects(&bounds)
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for card in &drawing.cards {
                if is_seen(card.x, card.y, card.width, card.height) {
                    draw_card(card, &look, &view, window);
                }
            }
            for it in &drawing.frames {
                let place = view.area((it.x, it.y), it.width, it.height);
                if place.intersects(&bounds) {
                    let radius = view.long(6.);
                    window.paint_quad(
                        outline(place, c(look.line), BorderStyle::Solid).corner_radii(radius),
                    );
                }
            }
            // Words stay readable where an arrow crosses them.
            for arrow in &drawing.arrows {
                draw_arrow(arrow, &look, &view, window);
            }
            for card in &drawing.cards {
                if is_seen(card.x, card.y, card.width, card.height) {
                    draw_title(card, &look, &view, window, cx);
                }
            }
            for (index, item) in drawing.items.iter().enumerate() {
                if is_seen(item.x, item.y, item.width, item.height) {
                    draw_item(item, self.hovered == Some(index), &look, &view, window, cx);
                }
            }
        });
    }
}

fn color_of(card: &Card, look: &Look) -> Color {
    match card.kind {
        CardKind::Running => look.accent,
        CardKind::Waiting => look.func,
        CardKind::Globals => look.number,
        CardKind::Memory => look.string,
        CardKind::Lost => look.warn,
    }
}

fn draw_card(card: &Card, look: &Look, view: &View, window: &mut Window) {
    let color = color_of(card, look);
    let is_strong = matches!(card.kind, CardKind::Running | CardKind::Lost);
    let line = match is_strong {
        true => color,
        false => look.line,
    };
    let place = view.area((card.x, card.y), card.width, card.height);
    window.paint_quad(quad(
        place,
        view.long(9.).min(px(12.)),
        c(look.panel),
        px(1.),
        c(line),
        BorderStyle::Solid,
    ));
    let stripe = view.area((card.x + 5., card.y + 9.), 3., 16.);
    window.paint_quad(fill(stripe, c(color)).corner_radii(view.long(1.5)));
}

fn draw_title(card: &Card, look: &Look, view: &View, window: &mut Window, cx: &mut App) {
    let words = |size: f32, color: Color, weight: FontWeight| Words {
        size,
        font: Font {
            weight,
            ..look.code_font.clone()
        },
        color: c(color),
    };
    let title = match card.kind {
        CardKind::Waiting => look.muted,
        _ => look.fg,
    };
    let bold = words(SIZE, title, FontWeight::SEMIBOLD);
    let room = card.width - PAD;
    let at = (card.x + PAD, card.y + 8.);
    write(card.title.clone(), at, room, &bold, view, window, cx);
    let small = words(SMALL, look.muted, FontWeight::NORMAL);
    // The size that the arrangement also counted with.
    let long = card.about.chars().count() as f32 * SMALL_LETTER;
    let at = (card.x + card.width - PAD - long, card.y + 10.);
    write(card.about.clone(), at, long + 6., &small, view, window, cx);
}

fn draw_item(
    item: &Item,
    is_hovered: bool,
    look: &Look,
    view: &View,
    window: &mut Window,
    cx: &mut App,
) {
    let is_box = !matches!(item.look, Kind::Name | Kind::Index | Kind::Note);
    if is_box {
        let line = match item.look {
            _ if item.is_new || is_hovered => look.accent,
            Kind::Freed => look.bad,
            Kind::Unknown => look.warn,
            _ => look.line,
        };
        let back = match item.is_new {
            true => c(look.accent).opacity(0.16),
            false => c(look.field),
        };
        let style = match item.look {
            Kind::Freed | Kind::Unknown => BorderStyle::Dashed,
            _ => BorderStyle::Solid,
        };
        let place = view.area((item.x, item.y), item.width, item.height);
        window.paint_quad(quad(place, view.long(4.), back, px(1.), c(line), style));
    }
    let color = match item.look {
        Kind::Name => look.soft,
        Kind::Index | Kind::Note | Kind::Nowhere => look.muted,
        Kind::Value => look.number,
        Kind::Text => look.string,
        Kind::Freed => look.bad,
        Kind::Unknown => look.warn,
        Kind::Pointer => {
            // The dot from which the arrow starts.
            let middle = (
                item.x + item.width / 2. - 3.5,
                item.y + item.height / 2. - 3.5,
            );
            let color = if item.is_new { look.accent } else { look.func };
            window
                .paint_quad(fill(view.area(middle, 7., 7.), c(color)).corner_radii(view.long(3.5)));
            return;
        }
    };
    let size = match item.look {
        Kind::Index | Kind::Note => SMALL,
        _ => SIZE,
    };
    let words = Words {
        size,
        font: look.code_font.clone(),
        color: c(color),
    };
    let (indent, top) = match item.look {
        Kind::Index => {
            let long = item.text.chars().count() as f32 * SMALL_LETTER;
            ((item.width - long) / 2., 0.)
        }
        Kind::Name => (0., (item.height - SIZE * 1.35) / 2.),
        Kind::Note => (0., 0.),
        _ => (7., (item.height - SIZE * 1.35) / 2.),
    };
    let at = (item.x + indent, item.y + top);
    let room = item.width - indent + 6.;
    write(item.text.clone(), at, room, &words, view, window, cx);
}

fn draw_arrow(arrow: &Arrow, look: &Look, view: &View, window: &mut Window) {
    let color = c(if arrow.is_new { look.accent } else { look.func });
    let mut path = PathBuilder::stroke(view.long(1.6).max(px(1.)));
    path.move_to(view.at(arrow.start));
    // The line ends inside of its arrow.
    let end = (arrow.end.0 - arrow.direction * 6., arrow.end.1);
    let [first, second] = arrow.bends;
    path.cubic_bezier_to(view.at(end), view.at(first), view.at(second));
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
    view.tip(arrow.end, arrow.direction, color, window);
}
