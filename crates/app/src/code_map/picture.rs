//! Draws the blocks and arrows that are in view.

use std::collections::HashSet;

use clover_map::Kind;
use clover_map::drawing::{label, origin, row_label};
use clover_map::layout::{Card, EdgeKind, HEAD, ROW, Route, RowKind};
use clover_settings::themes::Color;
use gpui_kit::*;

use super::CodeMap;
use crate::look::{Look, c, look};

/// Smaller letters than this are only gray noise.
const SMALLEST: f32 = 3.5;
/// Below this size, a block only has its name, in letters that stay readable.
const OVERVIEW: f32 = 0.55;
/// The space before the words of a block.
const INDENT: f32 = 16.;

/// How the picture lies in the window.
#[derive(Clone, Copy)]
struct View {
    origin: Point<Pixels>,
    corner: (f32, f32),
    factor: f32,
}

impl View {
    fn at(&self, (x, y): (f32, f32)) -> Point<Pixels> {
        self.origin
            + point(
                px((x - self.corner.0) * self.factor),
                px((y - self.corner.1) * self.factor),
            )
    }

    fn long(&self, length: f32) -> Pixels {
        px(length * self.factor)
    }
}

struct Words {
    size: f32,
    font: Font,
    color: Hsla,
}

pub fn color_of(kind: Kind, look: &Look) -> Color {
    match kind {
        Kind::Function | Kind::Lambda | Kind::Cell => look.func,
        Kind::Global | Kind::Local | Kind::Parameter => look.number,
        Kind::Macro => look.meta,
        Kind::Unclear => look.warn,
        Kind::External | Kind::Pointer | Kind::Prototype => look.muted,
    }
}

impl CodeMap {
    pub(super) fn draw(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let Some(map) = &self.map else { return };
        let look = look(cx).clone();
        let view = View {
            origin: bounds.origin,
            corner: self.corner,
            factor: self.factor(cx),
        };
        let selected = self.selected.map(|symbol| map.card_of(symbol));
        let selected = selected.and_then(|symbol| self.layout.card_of(symbol));
        let center = selected.or(self.hovered);
        let near: HashSet<usize> = self
            .layout
            .edges
            .iter()
            .filter(|edge| Some(edge.from) == center || Some(edge.to) == center)
            .flat_map(|edge| [edge.from, edge.to])
            .chain(center)
            .collect();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // Those of the selected block are drawn over the others.
            let is_near = |edge: &&clover_map::layout::Edge| {
                Some(edge.from) == center || Some(edge.to) == center
            };
            let far = self.layout.edges.iter().filter(|edge| !is_near(edge));
            for edge in far.chain(self.layout.edges.iter().filter(is_near)) {
                let route = self.layout.route(edge);
                if !is_visible(&route, &view, bounds) {
                    continue;
                }
                let strength = match center {
                    Some(_) if !is_near(&edge) => 0.22,
                    None => 0.75,
                    _ => 1.,
                };
                let color = match edge.kind {
                    EdgeKind::Call | EdgeKind::PointerCall => look.accent,
                    EdgeKind::Use => look.muted,
                };
                let color = c(color).opacity(strength);
                draw_arrow(&route, edge.kind, color, &view, window);
                if edge.count > 1 {
                    let words = Words {
                        size: 11.5,
                        font: look.code_font.clone(),
                        color: c(look.muted).opacity(strength),
                    };
                    let (x, y) = self.layout.number_spot(edge);
                    write(
                        format!("×{}", edge.count),
                        (x - 6., y - 13.),
                        60.,
                        &words,
                        &view,
                        window,
                        cx,
                    );
                }
            }
            for (index, card) in self.layout.cards.iter().enumerate() {
                let place = Bounds::new(
                    view.at((card.x, card.y)),
                    size(view.long(clover_map::layout::WIDTH), view.long(card.height)),
                );
                if !place.intersects(&bounds) {
                    continue;
                }
                let is_apart = center.is_some() && !near.contains(&index);
                let is_selected = selected == Some(index);
                let is_hovered = self.hovered == Some(index);
                let line = match (is_selected, is_hovered) {
                    (true, _) => look.accent,
                    (_, true) => look.muted,
                    _ => look.line,
                };
                let radius = view.long(9.).min(px(12.));
                window.paint_quad(quad(
                    place,
                    radius,
                    c(look.panel),
                    if is_selected { px(2.) } else { px(1.) },
                    c(line),
                    BorderStyle::Solid,
                ));
                self.draw_card(
                    card,
                    if is_apart { 0.5 } else { 1. },
                    &look,
                    &view,
                    window,
                    cx,
                );
            }
        });
    }

    fn draw_card(
        &self,
        card: &Card,
        strength: f32,
        look: &Look,
        view: &View,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(map) = &self.map else { return };
        let symbol = &map.symbols[card.symbol];
        let color = c(color_of(symbol.kind, look)).opacity(strength);
        let is_overview = self.scale < OVERVIEW;
        let length = if is_overview { card.height } else { HEAD };
        let stripe = Bounds::new(
            view.at((card.x + 6., card.y + 13.)),
            size(view.long(3.), view.long(length - 26.)),
        );
        window.paint_quad(fill(stripe, color).corner_radii(view.long(1.5)));
        let width = clover_map::layout::WIDTH - INDENT - 12.;
        let x = card.x + INDENT;
        let words = |size: f32, color: Color, weight: FontWeight| Words {
            size,
            font: Font {
                weight,
                ..look.code_font.clone()
            },
            color: c(color).opacity(strength),
        };
        if is_overview {
            let size = (11. / self.scale).min(34.);
            let height = size * 1.3;
            let lines = ((card.height - 12.) / height).max(1.) as usize;
            let large = words(size, look.fg, FontWeight::SEMIBOLD);
            // Without a namespace there is more room for what tells blocks apart.
            let name = symbol.name.rsplit("::").next().unwrap_or(&symbol.name);
            let letters: Vec<char> = name.chars().collect();
            let most = (width / (size * 0.62)).max(1.) as usize;
            let parts: Vec<String> = letters.chunks(most).map(|it| it.iter().collect()).collect();
            let lines = lines.min(parts.len());
            let top = card.y + (card.height - lines as f32 * height) / 2.;
            for (index, part) in parts.into_iter().take(lines).enumerate() {
                let y = top + index as f32 * height;
                write(part, (x, y), width + 10., &large, view, window, cx);
            }
            return;
        }
        let mut about = label(symbol.kind).to_owned();
        if let Some(origin) = origin(map, card.symbol) {
            about = format!("{about}  ·  {origin}");
        }
        let small = words(11., look.muted, FontWeight::NORMAL);
        write(about, (x, card.y + 9.), width, &small, view, window, cx);
        let large = words(14., look.fg, FontWeight::SEMIBOLD);
        write(
            symbol.name.clone(),
            (x, card.y + 29.),
            width,
            &large,
            view,
            window,
            cx,
        );
        for (index, row) in card.rows.iter().enumerate() {
            let y = card.y + HEAD + index as f32 * ROW;
            if row.symbol.is_some() && row.symbol == self.selected {
                let place = Bounds::new(
                    view.at((card.x + 5., y)),
                    size(view.long(clover_map::layout::WIDTH - 10.), view.long(ROW)),
                );
                window.paint_quad(fill(place, c(look.pick)).corner_radii(view.long(5.)));
            }
            let color = match row.kind {
                RowKind::In => look.number,
                RowKind::Variable => look.hint,
                RowKind::Out => look.string,
            };
            let sign = words(9.5, color, FontWeight::SEMIBOLD);
            write(
                row_label(row.kind),
                (x, y + 6.),
                30.,
                &sign,
                view,
                window,
                cx,
            );
            let normal = words(12., look.soft, FontWeight::NORMAL);
            let text = row.text.clone();
            write(
                text,
                (x + 32., y + 4.),
                width - 32.,
                &normal,
                view,
                window,
                cx,
            );
        }
        if card.others > 0 {
            let y = card.y + HEAD + card.rows.len() as f32 * ROW;
            let rest = words(11.5, look.muted, FontWeight::NORMAL);
            let text = format!("{} more variables", card.others);
            write(text, (x, y + 4.), width, &rest, view, window, cx);
        }
    }
}

fn is_visible(route: &Route, view: &View, bounds: Bounds<Pixels>) -> bool {
    // A curve never leaves the box around its points.
    let start = view.at(route.start);
    let points = route.curves.iter().flatten().map(|&it| view.at(it));
    let (start, end) = points.fold((start, start), |(start, end), it| {
        (start.min(&it), end.max(&it))
    });
    let margin = px(10.);
    let around = point(margin, margin);
    Bounds::from_corners(start - around, end + around).intersects(&bounds)
}

fn draw_arrow(route: &Route, kind: EdgeKind, color: Hsla, view: &View, window: &mut Window) {
    let width = view.long(1.7).max(px(1.));
    let mut path = PathBuilder::stroke(width);
    path = match kind {
        EdgeKind::Call => path,
        EdgeKind::PointerCall => path.dash_array(&[view.long(2.), view.long(4.)]),
        EdgeKind::Use => path.dash_array(&[view.long(7.), view.long(5.)]),
    };
    path.move_to(view.at(route.start));
    for (index, &[first, second, mut end]) in route.curves.iter().enumerate() {
        if index + 1 == route.curves.len() {
            // The line ends inside of its arrow.
            end.0 -= route.direction * 6.;
        }
        path.cubic_bezier_to(view.at(end), view.at(first), view.at(second));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
    let end = route.end();
    let back = end.0 - route.direction * 10.;
    let mut head = PathBuilder::fill();
    head.move_to(view.at(end));
    head.line_to(view.at((back, end.1 - 5.)));
    head.line_to(view.at((back, end.1 + 5.)));
    head.close();
    if let Ok(head) = head.build() {
        window.paint_path(head, color);
    }
}

/// Writes one line, and cuts it where its room ends.
fn write(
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
    let run = TextRun {
        len: text.len(),
        font: words.font.clone(),
        color: words.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let system = window.text_system().clone();
    // Its letters have one width, so the text is cut before it is shaped.
    let id = system.resolve_font(&words.font);
    let letter = system.advance(id, px(font_size), 'm').map(|it| it.width);
    let letter = letter.unwrap_or(px(font_size * 0.6));
    let most = (f32::from(view.long(width)) / f32::from(letter)).max(1.) as usize;
    let shown: SharedString = clover_map::drawing::shorten(&text, most).into();
    let run = TextRun {
        len: shown.len(),
        ..run
    };
    let shaped = system.shape_line(shown, px(font_size), &[run], None);
    let height = px(font_size * 1.35);
    let _ = shaped.paint(view.at(at), height, TextAlign::Left, None, window, cx);
}
