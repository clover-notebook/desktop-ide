//! Writes the pages as a PDF. Its text can be searched and copied, and only the letters
//! that it needs of the fonts are inside.

use clover_words::t;
use krilla::annotation::{LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::destination::XyzDestination;
use krilla::geom::{Path, PathBuilder, Point, Rect};
use krilla::metadata::Metadata;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke, StrokeDash};
use krilla::surface::Surface;
use krilla::tagging::{ContentTag, SpanTag};
use kurbo::{BezPath, PathEl};

use crate::drawing::{Color, Drawer, Item, Text};
use crate::fonts::Fonts;
use crate::text::columns;

fn paint(color: Color) -> rgb::Color {
    let [_, red, green, blue] = color.to_be_bytes();
    rgb::Color::new(red, green, blue)
}

fn path(shape: &BezPath) -> Option<Path> {
    let mut path = PathBuilder::new();
    let point = |point: kurbo::Point| (point.x as f32, point.y as f32);
    for part in shape {
        match part {
            PathEl::MoveTo(to) => {
                let (x, y) = point(to);
                path.move_to(x, y);
            }
            PathEl::LineTo(to) => {
                let (x, y) = point(to);
                path.line_to(x, y);
            }
            PathEl::QuadTo(over, to) => {
                let ((a, b), (x, y)) = (point(over), point(to));
                path.quad_to(a, b, x, y);
            }
            PathEl::CurveTo(over, then, to) => {
                let ((a, b), (c, d), (x, y)) = (point(over), point(then), point(to));
                path.cubic_to(a, b, c, d, x, y);
            }
            PathEl::ClosePath => path.close(),
        }
    }
    path.finish()
}

fn write(surface: &mut Surface, text: &Text, fonts: &mut Fonts) {
    let letter = text.size * fonts.letter;
    let mut left = text.left;
    surface.set_stroke(None);
    if text.is_decoration {
        // Programs that read the PDF are told that nothing is written here.
        let nothing = SpanTag::empty().with_actual_text(Some(""));
        surface.start_tagged(ContentTag::Span(nothing));
    }
    for part in &text.parts {
        surface.set_fill(Some(Fill {
            paint: paint(part.color).into(),
            ..Fill::default()
        }));
        for run in fonts.runs(&part.text, part.cut) {
            let start = Point::from_xy(left + run.column as f32 * letter, text.base);
            surface.draw_glyphs(start, &run.glyphs, run.font, &part.text, text.size, false);
        }
        left += columns(&part.text) as f32 * letter;
    }
    if text.is_decoration {
        surface.end_tagged();
    }
}

/// `None` if someone doesn't want it anymore.
pub fn make(
    drawer: &Drawer,
    fonts: &mut Fonts,
    goes_on: &dyn Fn() -> bool,
) -> Option<Result<Vec<u8>, String>> {
    let plan = drawer.plan;
    let mut document = krilla::Document::new();
    for (number, page) in plan.pages.iter().enumerate() {
        if !goes_on() {
            return None;
        }
        let settings = PageSettings::from_wh(plan.width, page.height)?;
        let mut sheet = document.start_page_with(settings);
        let mut surface = sheet.surface();
        let mut links = Vec::new();
        for item in drawer.page(number) {
            match item {
                Item::Shape {
                    path: shape,
                    fill,
                    line,
                } => {
                    let Some(shape) = path(&shape) else { continue };
                    surface.set_fill(fill.map(|color| Fill {
                        paint: paint(color).into(),
                        // Letters of the logo have holes.
                        rule: krilla::paint::FillRule::EvenOdd,
                        ..Fill::default()
                    }));
                    surface.set_stroke(line.map(|line| Stroke {
                        paint: paint(line.color).into(),
                        width: line.width as f32,
                        dash: line.dash.map(|(dash, gap)| StrokeDash {
                            array: vec![dash as f32, gap as f32],
                            offset: 0.,
                        }),
                        ..Stroke::default()
                    }));
                    surface.draw_path(&shape);
                }
                Item::Text(text) => write(&mut surface, &text, fonts),
                Item::Link { place, page } => links.push((place, page)),
            }
        }
        surface.finish();
        for (place, page) in links {
            let sides = (
                place.x0 as f32,
                place.y0 as f32,
                place.x1 as f32,
                place.y1 as f32,
            );
            let Some(place) = Rect::from_ltrb(sides.0, sides.1, sides.2, sides.3) else {
                continue;
            };
            let goal = XyzDestination::new(page, Point::from_xy(0., 0.));
            let link = LinkAnnotation::new(place, Target::Destination(goal.into()));
            sheet.add_annotation(link.into());
        }
        sheet.finish();
    }
    if drawer.sections.len() > 1 {
        let mut outline = Outline::new();
        for (section, page) in drawer.sections.iter().zip(&plan.starts) {
            let goal = XyzDestination::new(*page, Point::from_xy(0., 0.));
            outline.push_child(OutlineNode::new(section.name.clone(), goal));
        }
        document.set_outline(outline);
    }
    let mut about = Metadata::new()
        .title(drawer.titles.title.clone())
        .creator("Clover Notebook".into());
    let author = drawer.options.author.trim();
    if drawer.options.title_page && !author.is_empty() {
        about = about.authors(vec![author.to_owned()]);
    }
    document.set_metadata(about);
    let written = document.finish();
    Some(written.map_err(|_| t("The PDF can’t be made with this font. Choose another one.").into()))
}
