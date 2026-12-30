//! A picture of how a structure or class lies in the memory: where each field is, what
//! stays empty and which order would need less. What starts it is in
//! `workbench/type_layout.rs`.

use std::ops::Range;
use std::path::PathBuf;

use clover_language::layout::{LINE, Layout, Line, Owner, Piece};
use clover_language::lsp_types::Position;
use clover_settings::themes::Color;
use clover_words::{plural, t};
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u};
use crate::widgets::{column, hint, icon, paragraph, row, text};

const LINE_HEIGHT: f32 = 25.;
/// The numbers in front of a line.
const NUMBERS: f32 = 48.;

pub enum TypeLayoutEvent {
    Open(PathBuf, Position),
}

struct Shown {
    layout: Layout,
    /// Where each part is in the code.
    places: Vec<Option<(PathBuf, Position)>>,
    lines: Vec<Line>,
    /// The parts in the order of the code, and the gaps between them.
    rows: Vec<Piece>,
    advice: Option<String>,
}

#[derive(Default)]
pub struct TypeLayout {
    shown: Option<Shown>,
    /// Why the code of now has no answer. The picture is the one from before.
    problem: Option<String>,
    /// What the pointer is on.
    pointed: Option<Owner>,
    lines: UniformListScrollHandle,
    rows: UniformListScrollHandle,
}

impl EventEmitter<TypeLayoutEvent> for TypeLayout {}

impl TypeLayout {
    pub fn layout(&self) -> Option<&Layout> {
        self.shown.as_ref().map(|shown| &shown.layout)
    }

    pub fn show(
        &mut self,
        layout: Layout,
        places: Vec<Option<(PathBuf, Position)>>,
        cx: &mut Context<Self>,
    ) {
        self.shown = Some(Shown {
            lines: layout.lines(),
            rows: rows(&layout),
            advice: advice(&layout),
            layout,
            places,
        });
        self.problem = None;
        self.pointed = None;
        cx.notify();
    }

    pub fn fail(&mut self, problem: String, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        *self = Self::default();
        cx.notify();
    }

    fn point(&mut self, owner: Owner, is_inside: bool, cx: &mut Context<Self>) {
        if is_inside {
            self.pointed = Some(owner);
        } else if self.pointed == Some(owner) {
            self.pointed = None;
        }
        cx.notify();
    }

    fn open(&self, owner: Owner, cx: &mut Context<Self>) {
        let Owner::Part(index) = owner else {
            return;
        };
        let place = self.shown.as_ref().and_then(|it| it.places.get(index));
        if let Some((path, place)) = place.cloned().flatten() {
            cx.emit(TypeLayoutEvent::Open(path, place));
        }
    }

    fn render_line(&self, shown: &Shown, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let line = &shown.lines[at];
        let length = LINE * 8;
        let start = match line {
            Line::Pieces(pieces) => pieces.first().map_or(0, |piece| piece.bits.start),
            Line::Same(_, bits) => bits.start,
        };
        let number = text((start / 8).to_string(), 11.5, look.hint)
            .font(look.code_font.clone())
            .w(u(NUMBERS))
            .flex_none()
            .pr(u(10.))
            .text_right();
        let whole;
        let (pieces, is_same) = match line {
            Line::Pieces(pieces) => (pieces.as_slice(), false),
            Line::Same(owner, bits) => {
                whole = [Piece {
                    owner: *owner,
                    bits: bits.clone(),
                }];
                (whole.as_slice(), true)
            }
        };
        let pieces = pieces.iter().enumerate().map(|(index, piece)| {
            let owner = piece.owner;
            let bits = &piece.bits;
            let (from, width) = match is_same {
                true => (0., 1.),
                false => (
                    (bits.start % length) as f32 / length as f32,
                    (bits.end - bits.start) as f32 / length as f32,
                ),
            };
            let color = color_of(owner, &look);
            let is_first = match owner {
                Owner::Part(part) => shown.layout.parts[part].bits.start == bits.start,
                _ => bits.start == 0,
            };
            let name = name_of(owner, &shown.layout);
            let label = match is_same {
                true if is_first => format!("{name}  ·  {}", amount(bits.end - bits.start)),
                true => t!(
                    "{name}  ·  {amount} more",
                    name,
                    amount = amount(bits.end - bits.start)
                ),
                // There is no room for a letter.
                false if bits.end - bits.start < 6 => String::new(),
                false if is_first && owner != Owner::Nobody => name.clone(),
                false => String::new(),
            };
            let is_pointed = self.pointed == Some(owner) && owner != Owner::Nobody;
            let is_apart = self.pointed.is_some() && !is_pointed;
            let words = format!("{name}, {}", place_of(owner, bits, &shown.layout));
            div()
                .id(("piece", at * LINE as usize * 8 + index))
                .absolute()
                .top(u(1.5))
                .bottom(u(1.5))
                .left(relative(from))
                .w(relative(width))
                .px(u(1.))
                .tooltip(hint(words))
                .on_hover(cx.listener(move |this, is_inside: &bool, _, cx| {
                    this.point(owner, *is_inside, cx);
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.open(owner, cx)))
                .child(
                    row()
                        .size_full()
                        .px(u(6.))
                        .overflow_hidden()
                        .rounded(u(4.))
                        .border_1()
                        .map(|block| match owner {
                            Owner::Nobody => block
                                .border_color(c(look.hint).opacity(0.35))
                                .bg(pattern_slash(c(look.hint).opacity(0.45), 1., 5.)),
                            _ => block
                                .border_color(c(color).opacity(0.55))
                                .bg(c(color).opacity(if is_pointed { 0.42 } else { 0.2 })),
                        })
                        .when(is_apart, |block| block.opacity(0.45))
                        .child(
                            text(label, 12., look.fg)
                                .font(look.code_font.clone())
                                .truncate(),
                        ),
                )
        });
        row()
            .h(u(LINE_HEIGHT))
            .w_full()
            .child(number)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .children(pieces.collect::<Vec<_>>()),
            )
            .into_any_element()
    }

    fn render_row(&self, shown: &Shown, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let Piece { owner, bits } = shown.rows[at].clone();
        let name = name_of(owner, &shown.layout);
        let part = match owner {
            Owner::Part(index) => Some(&shown.layout.parts[index]),
            _ => None,
        };
        let hover = c(look.hover);
        let is_pointed = self.pointed == Some(owner) && owner != Owner::Nobody;
        let color = match owner {
            Owner::Nobody => look.hint,
            _ => look.fg,
        };
        let sign = div()
            .size(u(9.))
            .flex_none()
            .rounded(u(2.5))
            .map(|sign| match owner {
                Owner::Nobody => sign.border_1().border_color(c(look.hint)),
                _ => sign.bg(c(color_of(owner, &look))),
            });
        let cell = |words: String, width: f32| {
            text(words, 12.5, color)
                .font(look.code_font.clone())
                .w(u(width))
                .flex_none()
                .text_right()
        };
        let kind = part.map(|part| part.kind.clone()).unwrap_or_default();
        row()
            .id(("part", at))
            .role(Role::Button)
            .aria_label(format!("{name}, {}", place_of(owner, &bits, &shown.layout)))
            .h(u(LINE_HEIGHT))
            .w_full()
            .px(u(10.))
            .gap(u(8.))
            .rounded(u(5.))
            .overflow_hidden()
            .when(is_pointed, |line| line.bg(c(look.pick)))
            .when(!is_pointed && part.is_some(), |line| {
                line.hover(move |style| style.bg(hover))
            })
            .child(sign)
            .child(
                text(name, 12.5, color)
                    .font(look.code_font.clone())
                    .flex_none()
                    .max_w(relative(0.5))
                    .truncate(),
            )
            .child(
                text(kind, 12.5, look.muted)
                    .font(look.code_font.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(cell(offset(bits.start), 70.))
            .child(cell(amount(bits.end - bits.start), 120.))
            .on_hover(cx.listener(move |this, is_inside: &bool, _, cx| {
                this.point(owner, *is_inside, cx);
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.open(owner, cx)))
            .into_any_element()
    }
}

fn color_of(owner: Owner, look: &Look) -> Color {
    let colors = [
        look.func,
        look.number,
        look.string,
        look.keyword,
        look.type_,
        look.accent,
    ];
    match owner {
        // Neighbors never look the same.
        Owner::Part(index) => colors[index % colors.len()],
        Owner::Parents => look.muted,
        Owner::Nobody => look.hint,
    }
}

fn name_of(owner: Owner, layout: &Layout) -> String {
    match owner {
        Owner::Part(index) => layout.parts[index].name.clone(),
        Owner::Parents => t("from its parents").to_owned(),
        Owner::Nobody => t("Empty").to_owned(),
    }
}

/// Such as `4 bytes from 12`.
fn place_of(owner: Owner, bits: &Range<u64>, layout: &Layout) -> String {
    let bits = match owner {
        Owner::Part(index) => &layout.parts[index].bits,
        _ => bits,
    };
    t!(
        "{amount} from {offset}",
        amount = amount(bits.end - bits.start),
        offset = offset(bits.start)
    )
}

fn amount(bits: u64) -> String {
    let bytes_of = |number: u64| plural(number as usize, "{count} byte", "{count} bytes", &[]);
    let bits_of = |number: u64| plural(number as usize, "{count} bit", "{count} bits", &[]);
    match (bits / 8, bits % 8) {
        (bytes, 0) => bytes_of(bytes),
        (0, bits) => bits_of(bits),
        (bytes, bits) => format!("{} {}", bytes_of(bytes), bits_of(bits)),
    }
}

/// In bytes, with the bit after a point for a field that starts inside of a byte.
fn offset(bits: u64) -> String {
    match bits % 8 {
        0 => (bits / 8).to_string(),
        rest => format!("{}.{rest}", bits / 8),
    }
}

fn rows(layout: &Layout) -> Vec<Piece> {
    let pieces = layout.pieces();
    let mut rows: Vec<Piece> = Vec::new();
    rows.extend(
        pieces
            .first()
            .filter(|it| it.owner == Owner::Parents)
            .cloned(),
    );
    let mut gaps: Vec<_> = pieces
        .into_iter()
        .filter(|piece| piece.owner == Owner::Nobody)
        .collect();
    for (index, part) in layout.parts.iter().enumerate() {
        rows.push(Piece {
            owner: Owner::Part(index),
            bits: part.bits.clone(),
        });
        let next = gaps.iter().position(|gap| gap.bits.start == part.bits.end);
        rows.extend(next.map(|next| gaps.remove(next)));
    }
    rows.extend(gaps);
    rows
}

fn advice(layout: &Layout) -> Option<String> {
    let (order, size) = layout.better_order()?;
    let names: Vec<_> = order
        .into_iter()
        .map(|index| layout.parts[index].name.as_str())
        .collect();
    Some(t!(
        "In another order it needs {size} instead of {amount}: {names}. Places that list the values without names, such as {1, 2}, would have to change too.",
        size = size / 8,
        amount = amount(layout.size),
        names = names.join(", ")
    ))
}

impl Render for TypeLayout {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let page = row().size_full().items_start();
        let Some(shown) = &self.shown else {
            return page;
        };
        let layout = &shown.layout;
        let empty = layout.empty();
        let mut facts = vec![amount(layout.size)];
        if let Some(alignment) = layout.alignment {
            facts.push(t!(
                "starts at a multiple of {alignment}",
                alignment = alignment / 8
            ));
        }
        facts.push(match empty {
            0 => t("nothing stays empty").to_owned(),
            _ => t!("{amount} empty", amount = amount(empty)),
        });
        let title = row()
            .flex_none()
            .h(u(32.))
            .px(u(10.))
            .gap(u(10.))
            .overflow_hidden()
            .child(
                text(format!("{} {}", layout.kind, layout.name), 13., look.fg)
                    .font(look.code_font.clone())
                    .flex_none(),
            )
            .child(text(facts.join("  ·  "), 12.5, look.muted).truncate());
        let numbers = (0..LINE).map(|byte| {
            text(byte.to_string(), 11., look.hint)
                .font(look.code_font.clone())
                .flex_1()
                .text_center()
        });
        let lines = uniform_list(
            "type-lines",
            shown.lines.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let Some(shown) = &this.shown else {
                    return Vec::new();
                };
                range.map(|at| this.render_line(shown, at, cx)).collect()
            }),
        );
        let rows = uniform_list(
            "type-parts",
            shown.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let Some(shown) = &this.shown else {
                    return Vec::new();
                };
                range.map(|at| this.render_row(shown, at, cx)).collect()
            }),
        );
        let note = |sign: &str, color, words: &str| {
            row()
                .flex_none()
                .items_start()
                .mx(u(10.))
                .mb(u(6.))
                .gap(u(8.))
                .child(div().pt(u(2.)).child(icon(sign, 13., color)))
                .child(
                    paragraph(words.to_owned(), 12.5, look.soft)
                        .flex_1()
                        .min_w_0(),
                )
        };
        let advice = shown.advice.as_deref();
        let problem = self
            .problem
            .as_ref()
            .map(|why| t!("This is how it was before the last change. {why}", why));
        let head = |words: &'static str, width: f32| {
            text(words, 11.5, look.hint)
                .w(u(width))
                .flex_none()
                .text_right()
        };
        page.child(
            column()
                .h_full()
                .w(relative(0.46))
                .max_w(u(620.))
                .flex_none()
                .py(u(8.))
                .pl(u(6.))
                .pr(u(14.))
                .child(row().flex_none().h(u(24.)).pl(u(NUMBERS)).children(numbers))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(lines.track_scroll(&self.lines).size_full()),
                ),
        )
        .child(
            column()
                .h_full()
                .flex_1()
                .min_w_0()
                .max_w(u(760.))
                .py(u(4.))
                .pr(u(10.))
                .child(title)
                .children(problem.map(|words| note("triangle-alert", look.warn, &words)))
                .children(advice.map(|words| note("lightbulb", look.accent, words)))
                .child(
                    row()
                        .flex_none()
                        .h(u(20.))
                        .px(u(10.))
                        .gap(u(8.))
                        .child(div().flex_1())
                        .child(head(t("Starts at"), 70.))
                        .child(head(t("Size"), 120.)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(rows.track_scroll(&self.rows).size_full()),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use clover_language::layout::Part;
    use clover_language::lsp_types::Location;

    use super::*;

    fn layout() -> Layout {
        let part = |name: &str, start: u64, size: u64| Part {
            name: name.to_owned(),
            kind: String::new(),
            bits: start * 8..(start + size) * 8,
            alignment: Some(size * 8),
            place: Default::default(),
        };
        Layout {
            name: "Boat".to_owned(),
            kind: "struct".to_owned(),
            place: Location::new("file:///a.c".parse().unwrap(), Default::default()),
            parts: vec![
                part("kind", 8, 1),
                part("speed", 16, 8),
                part("docked", 24, 1),
            ],
            size: 32 * 8,
            alignment: Some(64),
        }
    }

    #[test]
    fn lists_gaps_where_they_are() {
        let owners: Vec<_> = rows(&layout()).iter().map(|row| row.owner).collect();
        use Owner::{Nobody, Parents};
        let expected = [
            Parents,
            Owner::Part(0),
            Nobody,
            Owner::Part(1),
            Owner::Part(2),
            Nobody,
        ];
        assert_eq!(owners, expected);
        let words = advice(&layout()).unwrap();
        assert!(
            words.starts_with(
                "In another order it needs 24 instead of 32 bytes: speed, kind, docked."
            )
        );
    }

    #[test]
    fn writes_amounts() {
        assert_eq!((amount(8), amount(24)), ("1 byte".into(), "3 bytes".into()));
        assert_eq!((amount(3), amount(1)), ("3 bits".into(), "1 bit".into()));
        assert_eq!(amount(54), "6 bytes 6 bits");
        assert_eq!((offset(96), offset(515)), ("12".into(), "64.3".into()));
    }
}
