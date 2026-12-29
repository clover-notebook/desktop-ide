//! The drawing of the memory as an SVG picture, as the window shows it.

use std::fmt::Write as _;

use super::layout::{Arrow, Card, CardKind, Drawing, Item, Look, SIZE, SMALL, SMALL_LETTER};

/// As CSS writes them.
#[derive(Clone, Debug)]
pub struct Colors {
    pub background: String,
    pub card: String,
    pub field: String,
    pub line: String,
    pub text: String,
    pub soft: String,
    pub muted: String,
    pub accent: String,
    pub pointer: String,
    pub value: String,
    pub string: String,
    pub warning: String,
    pub bad: String,
}

const MARGIN: f32 = 32.;
const TITLE: f32 = 56.;
/// Where the title of a card is.
const PAD: f32 = 12.;

/// `title` is the program, and `about` the step and its line.
pub fn svg(drawing: &Drawing, title: &str, about: &str, colors: &Colors) -> String {
    let title_width = title.chars().count() as f32 * 18. * 0.62;
    let width = drawing.width.max(title_width) + 2. * MARGIN;
    let height = drawing.height + 2. * MARGIN + TITLE;
    let mut svg = String::new();
    // Writing to a text can't fail.
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" \
         viewBox=\"0 0 {width:.0} {height:.0}\">\n\
         <style>text{{font-family:'JetBrains Mono',Consolas,Menlo,monospace;white-space:pre}}</style>\n\
         <rect width=\"100%\" height=\"100%\" fill=\"{}\"/>\n",
        colors.background
    );
    write_text(&mut svg, title, (MARGIN, 24.), 18., &colors.text, true);
    write_text(&mut svg, about, (MARGIN, 52.), 12., &colors.muted, false);
    let _ = writeln!(
        svg,
        "<g transform=\"translate({MARGIN} {})\">",
        MARGIN + TITLE
    );
    for card in &drawing.cards {
        draw_card(&mut svg, card, colors);
    }
    for it in &drawing.frames {
        let _ = writeln!(
            svg,
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"6\" \
             fill=\"none\" stroke=\"{}\"/>",
            it.x, it.y, it.width, it.height, colors.line
        );
    }
    // Words stay readable where an arrow crosses them.
    for arrow in &drawing.arrows {
        draw_arrow(&mut svg, arrow, colors);
    }
    for card in &drawing.cards {
        let color = match card.kind {
            CardKind::Waiting => &colors.muted,
            _ => &colors.text,
        };
        let at = (card.x + PAD, card.y + 8.);
        write_text(&mut svg, &card.title, at, SIZE, color, true);
        let long = card.about.chars().count() as f32 * SMALL_LETTER;
        let at = (card.x + card.width - PAD - long, card.y + 10.);
        write_text(&mut svg, &card.about, at, SMALL, &colors.muted, false);
    }
    for item in &drawing.items {
        draw_item(&mut svg, item, colors);
    }
    svg.push_str("</g>\n</svg>\n");
    svg
}

fn safe(text: &str) -> String {
    let mut safe = String::new();
    for letter in text.chars() {
        match letter {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            // Not allowed in XML at all, and values of a program can have them.
            '\u{fffe}' | '\u{ffff}' => {}
            letter if letter.is_control() => {}
            letter => safe.push(letter),
        }
    }
    safe
}

/// `at` is the upper left corner.
fn write_text(svg: &mut String, text: &str, at: (f32, f32), size: f32, color: &str, is_bold: bool) {
    let weight = match is_bold {
        true => " font-weight=\"600\"",
        false => "",
    };
    let _ = writeln!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{size}\" fill=\"{color}\"{weight}>{}</text>",
        at.0,
        at.1 + size * 1.03,
        safe(text)
    );
}

fn draw_card(svg: &mut String, card: &Card, colors: &Colors) {
    let color = match card.kind {
        CardKind::Running => &colors.accent,
        CardKind::Waiting => &colors.pointer,
        CardKind::Globals => &colors.value,
        CardKind::Memory => &colors.string,
        CardKind::Lost => &colors.warning,
    };
    let line = match card.kind {
        CardKind::Running | CardKind::Lost => color,
        _ => &colors.line,
    };
    let _ = writeln!(
        svg,
        "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"9\" fill=\"{}\" \
         stroke=\"{line}\"/><rect x=\"{:.1}\" y=\"{:.1}\" width=\"3\" height=\"16\" rx=\"1.5\" \
         fill=\"{color}\"/>",
        card.x,
        card.y,
        card.width,
        card.height,
        colors.card,
        card.x + 5.,
        card.y + 9.
    );
}

fn draw_item(svg: &mut String, item: &Item, colors: &Colors) {
    let (x, y) = (item.x, item.y);
    if !matches!(item.look, Look::Name | Look::Index | Look::Note) {
        let line = match item.look {
            _ if item.is_new => &colors.accent,
            Look::Freed => &colors.bad,
            Look::Unknown => &colors.warning,
            _ => &colors.line,
        };
        let back = match item.is_new {
            true => format!("fill=\"{}\" fill-opacity=\"0.16\"", colors.accent),
            false => format!("fill=\"{}\"", colors.field),
        };
        let dashes = match item.look {
            Look::Freed | Look::Unknown => " stroke-dasharray=\"4 3\"",
            _ => "",
        };
        let _ = writeln!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"4\" {back} \
             stroke=\"{line}\"{dashes}/>",
            item.width, item.height
        );
    }
    let middle = (item.height - SIZE * 1.35) / 2.;
    let (color, size, indent, top) = match item.look {
        Look::Pointer => {
            // The dot from which the arrow starts.
            let color = match item.is_new {
                true => &colors.accent,
                false => &colors.pointer,
            };
            let (x, y) = (x + item.width / 2., y + item.height / 2.);
            let _ = writeln!(
                svg,
                "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"3.5\" fill=\"{color}\"/>"
            );
            return;
        }
        Look::Index => {
            let long = item.text.chars().count() as f32 * SMALL_LETTER;
            (&colors.muted, SMALL, (item.width - long) / 2., 0.)
        }
        Look::Note => (&colors.muted, SMALL, 0., 0.),
        Look::Name => (&colors.soft, SIZE, 0., middle),
        Look::Nowhere => (&colors.muted, SIZE, 7., middle),
        Look::Value => (&colors.value, SIZE, 7., middle),
        Look::Text => (&colors.string, SIZE, 7., middle),
        Look::Freed => (&colors.bad, SIZE, 7., middle),
        Look::Unknown => (&colors.warning, SIZE, 7., middle),
    };
    write_text(svg, &item.text, (x + indent, y + top), size, color, false);
}

fn draw_arrow(svg: &mut String, arrow: &Arrow, colors: &Colors) {
    let color = match arrow.is_new {
        true => &colors.accent,
        false => &colors.pointer,
    };
    let (x, y) = arrow.end;
    let [first, second] = arrow.bends;
    let _ = writeln!(
        svg,
        "<path d=\"M{:.1} {:.1}C{:.1} {:.1} {:.1} {:.1} {:.1} {y:.1}\" fill=\"none\" \
         stroke=\"{color}\" stroke-width=\"1.6\"/>\
         <path d=\"M{x:.1} {y:.1}L{:.1} {:.1}V{:.1}Z\" fill=\"{color}\"/>",
        arrow.start.0,
        arrow.start.1,
        first.0,
        first.1,
        second.0,
        second.1,
        // The line ends inside of its arrow.
        x - arrow.direction * 6.,
        x - arrow.direction * 10.,
        y - 5.,
        y + 5.
    );
}
