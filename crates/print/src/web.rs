//! Writes the pages as one web page with the fonts inside. Every page is an SVG
//! picture whose text can be searched and copied.

use std::fmt::Write;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use clover_page::escape;
use clover_settings::settings::{Inks, Paper};
use clover_words::t;

use crate::drawing::{Color, Drawer, Item, Text};
use crate::fonts::{Cut, Fonts};
use crate::text::columns;

const STYLE: &str = include_str!("web.css");

fn css(color: Color) -> String {
    format!("#{color:06x}")
}

/// Two digits after the point are finer than any printer.
fn short(number: f32) -> String {
    let text = format!("{number:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn write(page: &mut String, text: &Text, fonts: &mut Fonts) {
    let letter = text.size * fonts.letter;
    let _ = write!(
        page,
        "<text{} y=\"{}\" font-size=\"{}\">",
        if text.is_decoration {
            " class=\"n\""
        } else {
            ""
        },
        short(text.base),
        short(text.size),
    );
    let mut left = text.left;
    for part in &text.parts {
        let class = match part.cut {
            Cut::Bold => " class=\"b\"",
            Cut::Italic => " class=\"i\"",
            Cut::Regular => "",
        };
        let color = css(part.color);
        // A browser takes another font for the letters that ours lacks, so each run
        // starts at its column.
        for run in fonts.runs(&part.text, part.cut) {
            let left = short(left + run.column as f32 * letter);
            let words = escape(&part.text[run.part]);
            let _ = write!(
                page,
                "<tspan{class} x=\"{left}\" fill=\"{color}\">{words}</tspan>"
            );
        }
        left += columns(&part.text) as f32 * letter;
    }
    page.push_str("</text>\n");
}

pub fn make(drawer: &Drawer, fonts: &mut Fonts, name: &str, prints: bool) -> String {
    let plan = drawer.plan;
    let options = drawer.options;
    let mut pages = String::new();
    let mut cuts = vec![Cut::Regular];
    for (number, page) in plan.pages.iter().enumerate() {
        let (width, height) = (short(plan.width), short(page.height));
        let _ = writeln!(
            pages,
            "<svg id=\"page-{}\" viewBox=\"0 0 {width} {height}\" role=\"document\" \
             aria-label=\"{}\">",
            number + 1,
            t!("Page {page}", page = number + 1)
        );
        for item in drawer.page(number) {
            match item {
                Item::Shape { path, fill, line } => {
                    let fill = fill.map_or("none".to_owned(), css);
                    let _ = write!(pages, "<path d=\"{}\" fill=\"{fill}\"", outline(&path));
                    if let Some(line) = line {
                        let (color, width) = (css(line.color), line.width);
                        let _ = write!(pages, " stroke=\"{color}\" stroke-width=\"{width}\"");
                        if let Some((dash, gap)) = line.dash {
                            let _ = write!(pages, " stroke-dasharray=\"{dash} {gap}\"");
                        }
                    }
                    pages.push_str("/>\n");
                }
                Item::Text(text) => {
                    for part in &text.parts {
                        if !cuts.contains(&part.cut) {
                            cuts.push(part.cut);
                        }
                    }
                    write(&mut pages, &text, fonts);
                }
                Item::Link { place, page } => {
                    let _ = writeln!(
                        pages,
                        "<a href=\"#page-{}\" aria-label=\"{}\"><rect x=\"{}\" y=\"{}\" \
                         width=\"{}\" height=\"{}\" fill=\"#000\" fill-opacity=\"0\"/></a>",
                        page + 1,
                        t!("Page {page}", page = page + 1),
                        place.x0,
                        place.y0,
                        place.width(),
                        place.height()
                    );
                }
            }
        }
        pages.push_str("</svg>\n");
    }

    let mut style = String::new();
    for cut in cuts {
        let Some(file) = fonts.file(cut) else {
            continue;
        };
        let (weight, slant) = match cut {
            Cut::Regular => (400, "normal"),
            Cut::Bold => (700, "normal"),
            Cut::Italic => (400, "italic"),
        };
        let _ = writeln!(
            style,
            "@font-face {{ font-family: \"Code\"; font-weight: {weight}; font-style: {slant}; \
             src: url(data:font/ttf;base64,{}); }}",
            BASE64_STANDARD.encode(file)
        );
    }
    let paper = match (options.paper, options.landscape) {
        (Paper::A4, false) => "210mm 297mm",
        (Paper::A4, true) => "297mm 210mm",
        (Paper::Letter, false) => "8.5in 11in",
        (Paper::Letter, true) => "11in 8.5in",
    };
    let is_dark = options.colors == Inks::Dark;
    let (scheme, desk) = match is_dark {
        true => ("dark", "#05070c"),
        false => ("light", "#e6eaf0"),
    };
    // The name of a font of the system is someone's text too, but never one with these.
    let name: String = name
        .chars()
        .filter(|letter| !matches!(letter, '"' | '\\' | '<' | '>') && !letter.is_control())
        .collect();
    let ligatures = if fonts.has_ligatures {
        "normal"
    } else {
        "none"
    };
    let _ = writeln!(
        style,
        "@page {{ size: {paper}; margin: 0; }}\n:root {{ color-scheme: {scheme}; \
         --desk: {desk}; --width: {}pt; --ligatures: {ligatures}; --font: \"Code\", \
         \"{name}\", monospace; }}",
        short(plan.width)
    );
    // Nothing is loaded from anywhere, and only our own line may run.
    let (allowed, script) = if prints {
        (
            " script-src 'unsafe-inline';",
            "<script>addEventListener(\"load\", () => document.fonts.ready.then(() => \
             print()));</script>\n",
        )
    } else {
        ("", "")
    };
    let title = escape(&drawer.titles.title);
    format!(
        "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         font-src data:; style-src 'unsafe-inline';{allowed}\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"generator\" content=\"Clover Notebook\">\n\
         <title>{title}</title>\n<style>\n{style}{STYLE}</style>\n{script}</head>\n\
         <body>\n{pages}</body>\n</html>\n"
    )
}

/// The outline with short numbers. A page can have hundreds.
fn outline(path: &kurbo::BezPath) -> String {
    use kurbo::PathEl;
    let mut text = String::new();
    let point =
        |point: kurbo::Point| format!("{} {}", short(point.x as f32), short(point.y as f32));
    for part in path {
        let _ = match part {
            PathEl::MoveTo(to) => write!(text, "M{}", point(to)),
            PathEl::LineTo(to) => write!(text, "L{}", point(to)),
            PathEl::QuadTo(over, to) => write!(text, "Q{} {}", point(over), point(to)),
            PathEl::CurveTo(over, then, to) => {
                write!(text, "C{} {} {}", point(over), point(then), point(to))
            }
            PathEl::ClosePath => write!(text, "Z"),
        };
    }
    text
}
