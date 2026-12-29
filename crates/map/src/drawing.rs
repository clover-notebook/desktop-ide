//! The map as an SVG picture.

use clover_words::t;
use std::fmt::Write as _;

use crate::layout::{Card, EdgeKind, HEAD, Layout, ROW, RowKind, WIDTH};
use crate::{Kind, Map};

/// As CSS writes them.
#[derive(Clone, Debug)]
pub struct Colors {
    pub background: String,
    pub card: String,
    pub border: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub function: String,
    pub variable: String,
    pub value: String,
}

const MARGIN: f32 = 40.;
const TITLE: f32 = 64.;

/// The short word above the name.
pub fn label(kind: Kind) -> &'static str {
    match kind {
        Kind::Function => t("Function"),
        Kind::Lambda => "Lambda",
        Kind::Prototype => t("Code not here"),
        Kind::Cell => t("Cell"),
        Kind::Global => t("Global variable"),
        Kind::Parameter => t("Parameter"),
        Kind::Local => t("Variable"),
        Kind::Macro => t("Macro"),
        Kind::External => t("Library"),
        Kind::Unclear => t("Several have this name"),
        Kind::Pointer => t("Through a pointer"),
    }
}

pub fn row_label(kind: RowKind) -> &'static str {
    match kind {
        RowKind::In => "IN",
        RowKind::Variable => "VAR",
        RowKind::Out => "OUT",
    }
}

/// The file and line of a block.
pub fn origin(map: &Map, symbol: usize) -> Option<String> {
    let place = map.symbols[symbol].place?;
    let source = map.sources.get(place.source)?;
    let name = match &source.cell {
        // Its own name says the number.
        Some(cell) => cell.notebook.file_name(),
        None => source.path.file_name(),
    };
    let name = name.unwrap_or_default().to_string_lossy();
    Some(match map.symbols[symbol].kind {
        Kind::Cell => name.into_owned(),
        _ => format!("{name}:{}", place.line),
    })
}

fn safe(text: &str) -> String {
    let mut safe = String::new();
    for letter in text.chars() {
        match letter {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            // Not allowed in XML at all.
            letter if letter.is_control() => {}
            letter => safe.push(letter),
        }
    }
    safe
}

/// Letters of one width, so counting is enough.
pub fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let start: String = text.chars().take(most.saturating_sub(1)).collect();
    start + "…"
}

pub fn svg(map: &Map, layout: &Layout, title: &str, colors: &Colors) -> String {
    let (left, top, right, bottom) = layout.bounds();
    let width = (right - left).max(520.) + 2. * MARGIN;
    let height = bottom - top + 2. * MARGIN + TITLE + 24.;
    let mut svg = String::new();
    let mut write = |line: std::fmt::Arguments| {
        // Writing to a text can't fail.
        let _ = writeln!(svg, "{line}");
    };
    write(format_args!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" \
         viewBox=\"0 0 {width:.0} {height:.0}\">"
    ));
    write(format_args!(
        "<style>text{{font:12px 'JetBrains Mono',Consolas,Menlo,monospace;fill:{}}}.m{{fill:{}}}</style>",
        colors.text, colors.muted
    ));
    write(format_args!(
        "<rect width=\"100%\" height=\"100%\" fill=\"{}\"/>",
        colors.background
    ));
    write(format_args!(
        "<text x=\"{MARGIN}\" y=\"52\" style=\"font-size:20px;font-weight:600\">{}</text>",
        safe(title)
    ));
    write(format_args!(
        "<g transform=\"translate({:.1} {:.1})\">",
        MARGIN - left,
        MARGIN + TITLE - top
    ));
    for edge in &layout.edges {
        let route = layout.route(edge);
        let (color, dashes) = look(edge.kind, colors);
        let mut path = format!("M{:.1} {:.1}", route.start.0, route.start.1);
        for [(ax, ay), (bx, by), (x, y)] in &route.curves {
            let _ = write!(path, "C{ax:.1} {ay:.1} {bx:.1} {by:.1} {x:.1} {y:.1}");
        }
        write(format_args!(
            "<path d=\"{path}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.6\"{dashes}/>"
        ));
        let (x, y) = route.end();
        let back = x - route.direction * 9.;
        write(format_args!(
            "<path d=\"M{x:.1} {y:.1}L{back:.1} {:.1}V{:.1}Z\" fill=\"{color}\"/>",
            y - 4.5,
            y + 4.5
        ));
        if edge.count > 1 {
            let (x, y) = layout.number_spot(edge);
            write(format_args!(
                "<text x=\"{x:.1}\" y=\"{:.1}\" class=\"m\" text-anchor=\"middle\">×{}</text>",
                y, edge.count
            ));
        }
    }
    for card in &layout.cards {
        svg.push_str(&draw_card(map, card, colors));
    }
    svg.push_str("</g>\n");
    let _ = writeln!(
        svg,
        "<text x=\"{MARGIN}\" y=\"{:.1}\" class=\"m\">{}</text>\n</svg>",
        height - 28.,
        t("Solid arrows are calls, dashed ones uses. Made with Clover Notebook")
    );
    svg
}

fn look(kind: EdgeKind, colors: &Colors) -> (&str, &'static str) {
    match kind {
        EdgeKind::Call => (&colors.accent, ""),
        EdgeKind::PointerCall => (&colors.accent, " stroke-dasharray=\"2 4\""),
        EdgeKind::Use => (&colors.muted, " stroke-dasharray=\"6 5\""),
    }
}

fn draw_card(map: &Map, card: &Card, colors: &Colors) -> String {
    let symbol = &map.symbols[card.symbol];
    let color = match symbol.kind {
        Kind::Function | Kind::Lambda | Kind::Cell => &colors.function,
        Kind::Global => &colors.variable,
        _ => &colors.muted,
    };
    let (x, y) = (card.x, card.y);
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{WIDTH}\" height=\"{:.1}\" rx=\"8\" fill=\"{}\" stroke=\"{}\"/>",
        card.height, colors.card, colors.border
    );
    let _ = writeln!(
        svg,
        "<rect x=\"{x:.1}\" y=\"{:.1}\" width=\"3\" height=\"{:.1}\" rx=\"1.5\" fill=\"{color}\"/>",
        y + 12.,
        HEAD - 24.
    );
    let text = x + 16.;
    let mut about = label(symbol.kind).to_owned();
    if let Some(origin) = origin(map, card.symbol) {
        about = format!("{about}, {origin}");
    }
    let _ = writeln!(
        svg,
        "<text x=\"{text:.1}\" y=\"{:.1}\" class=\"m\" style=\"font-size:11px\">{}</text>\
         <text x=\"{text:.1}\" y=\"{:.1}\" style=\"font-size:14px;font-weight:600\">{}</text>",
        y + 24.,
        safe(&shorten(&about, 35)),
        y + 45.,
        safe(&shorten(&symbol.name, 27))
    );
    let mut line = y + HEAD + ROW / 2. + 4.;
    for row in &card.rows {
        let color = match row.kind {
            RowKind::In => &colors.variable,
            RowKind::Variable => &colors.muted,
            RowKind::Out => &colors.value,
        };
        let _ = writeln!(
            svg,
            "<text x=\"{text:.1}\" y=\"{line:.1}\" style=\"font-size:10px;fill:{color}\">{}</text>\
             <text x=\"{:.1}\" y=\"{line:.1}\">{}</text>",
            row_label(row.kind),
            text + 32.,
            safe(&shorten(&row.text, 27))
        );
        line += ROW;
    }
    if card.others > 0 {
        let _ = writeln!(
            svg,
            "<text x=\"{text:.1}\" y=\"{line:.1}\" class=\"m\">{} more</text>",
            card.others
        );
    }
    svg
}
