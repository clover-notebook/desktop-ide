//! Makes one web page of a notebook, a Markdown file or code. Everything is inside of
//! it: styles, charts, pictures, formulas and diagrams. So it can be sent to anyone,
//! and a browser makes a PDF of it.
//!
//! The texts can come from anyone too. No script and no address that runs one gets into
//! the page.

mod html;
mod write;

use std::fmt::Write;
use std::ops::Range;
use std::path::Path;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use clover_cells::charts::{self, Chart, Data};
use clover_cells::drawing::{Colors, Size, View, series_color};
use clover_cells::file::Output;
use clover_cells::media::{self, Picture};
use clover_cells::shown::shown;
use clover_markdown::Ink;
use clover_settings::themes::{Color, Palette};

use write::Note;
pub use write::escape;

const STYLE: &str = include_str!("page.css");
/// As in the window.
const CHART: Size = Size {
    width: 720.,
    height: 260.,
};
/// Smaller pictures, such as pixel art, are shown larger, with sharp pixels.
const SMALL: u32 = 128;
const ENLARGED: u32 = 192;

pub enum Part {
    Note(String),
    Code {
        text: String,
        /// As Tree-sitter calls it.
        language: String,
        /// Such as "Declarations, outside of main".
        label: Option<String>,
    },
    Output(Output),
}

/// The look of a piece of code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// As 0xRRGGBB.
    pub color: u32,
    pub is_italic: bool,
    pub is_bold: bool,
}

/// Which parts of a text have a look of their own, from the first to the last.
pub type Styles = Vec<(Range<usize>, Style)>;

pub struct Page<'a> {
    /// For the tab of the browser, and the name of its PDF.
    pub title: &'a str,
    pub palette: &'a Palette,
    pub is_dark: bool,
    pub code_font: &'a str,
    pub has_ligatures: bool,
    /// Where the pictures of the notes are.
    pub folder: Option<&'a Path>,
    /// Opens the window for printing at once.
    pub prints: bool,
    /// Finds the colors of a text in a language.
    pub color: &'a dyn Fn(&str, &str) -> Styles,
}

impl Page<'_> {
    pub fn write(&self, parts: &[Part]) -> String {
        let mut body = String::new();
        let mut note = Note::new(self);
        for part in parts {
            match part {
                Part::Note(text) => {
                    let _ = write!(
                        body,
                        "<section class=\"note\">\n{}</section>\n",
                        note.html(text)
                    );
                }
                Part::Code {
                    text,
                    language,
                    label,
                } => {
                    body.push_str("<section class=\"code\">\n");
                    if let Some(label) = label {
                        let _ = writeln!(body, "<p class=\"label\">{}</p>", escape(label));
                    }
                    body.push_str(&self.code(text, language, true));
                    body.push_str("</section>\n");
                }
                Part::Output(output) => body.push_str(&self.output(output)),
            }
        }
        let title = escape(self.title);
        // Pictures of notes can be on other pages. Nothing else is loaded, and only our
        // own line may run.
        let (allowed, script) = if self.prints {
            (
                " script-src 'unsafe-inline';",
                "<script>addEventListener(\"load\", () => print());</script>\n",
            )
        } else {
            ("", "")
        };
        format!(
            "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
             <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
             img-src data: https: http:; style-src 'unsafe-inline';{allowed}\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <meta name=\"generator\" content=\"Clover Notebook\">\n\
             <title>{title}</title>\n<style>\n{}{STYLE}</style>\n{script}</head>\n\
             <body>\n<main>\n{body}</main>\n</body>\n</html>\n",
            self.colors()
        )
    }

    fn colors(&self) -> String {
        let p = self.palette;
        let mut style = format!(
            ":root {{\n  color-scheme: {};\n",
            if self.is_dark { "dark" } else { "light" }
        );
        for (name, color) in [
            ("back", p.bg),
            ("cell", p.cell),
            ("panel", p.panel),
            ("edge", p.edge),
            ("line", p.line),
            ("text", p.fg),
            ("soft", p.soft),
            ("muted", p.muted),
            ("hint", p.hint),
            ("code", p.code),
            ("accent", p.accent),
            ("bad", p.bad),
            ("warn", p.warn),
            ("note", p.type_),
            ("important", p.keyword),
        ] {
            let _ = writeln!(style, "  --{name}: {};", color.text());
        }
        // Only what a name of a font can have.
        let font = self.code_font.chars();
        let font: String = font
            .filter(|letter| letter.is_alphanumeric() || " -_".contains(*letter))
            .collect();
        let _ = writeln!(style, "  --code-font: \"{font}\";");
        let ligatures = if self.has_ligatures { "normal" } else { "none" };
        let _ = writeln!(style, "  --ligatures: {ligatures};\n}}");
        style
    }

    /// The colors for formulas and diagrams.
    fn ink(&self) -> Ink {
        let p = self.palette;
        let mixed = |color: Color, part| rgb(p.bg.mix(color, part));
        Ink {
            text: rgb(p.fg),
            muted: rgb(p.muted),
            fill: mixed(p.accent, 0.1),
            soft_fill: mixed(p.fg, 0.05),
            back: rgb(p.bg),
            accent: mixed(p.accent, 0.8),
            is_dark: self.is_dark,
        }
    }

    /// Each line is an element, so that it can have its number.
    fn code(&self, text: &str, language: &str, has_numbers: bool) -> String {
        let styles = (self.color)(language, text);
        let class = if has_numbers {
            " class=\"numbers\""
        } else {
            ""
        };
        let mut html = format!("<pre{class}><code>");
        let mut start = 0;
        let mut first = 0;
        for line in text.trim_end_matches('\n').split('\n') {
            let end = start + line.len();
            html.push_str("<span class=\"line\">");
            while styles
                .get(first)
                .is_some_and(|(range, _)| range.end <= start)
            {
                first += 1;
            }
            let mut at = start;
            for (range, style) in &styles[first..] {
                if range.start >= end {
                    break;
                }
                let (from, to) = (range.start.max(at), range.end.min(end));
                let (Some(before), Some(inside)) = (text.get(at..from), text.get(from..to)) else {
                    continue;
                };
                html.push_str(&escape(before));
                let _ = write!(html, "<span style=\"color:#{:06x}", style.color);
                html.push_str(if style.is_italic {
                    ";font-style:italic"
                } else {
                    ""
                });
                html.push_str(if style.is_bold {
                    ";font-weight:700"
                } else {
                    ""
                });
                let _ = write!(html, "\">{}</span>", escape(inside));
                at = to;
            }
            html.push_str(&escape(text.get(at..end).unwrap_or_default()));
            // The end of the line belongs to what is copied.
            html.push_str("\n</span>");
            start = end + 1;
        }
        html.push_str("</code></pre>\n");
        html
    }

    fn output(&self, output: &Output) -> String {
        let mut html = String::new();
        let text = shown(&output.text);
        let text = text.trim_end();
        if !text.is_empty() {
            let class = if output.error { " class=\"bad\"" } else { "" };
            let _ = writeln!(html, "<pre{class}>{}</pre>", escape(text));
        }
        for chart in charts::read(output) {
            html.push_str(&self.chart(&chart));
        }
        for picture in media::read(output) {
            html.push_str(&show_picture(&picture));
        }
        if html.is_empty() {
            return html;
        }
        format!("<section class=\"output\">\n{html}</section>\n")
    }

    fn chart(&self, chart: &Chart) -> String {
        let p = self.palette;
        let colors = Colors {
            text: rgb(p.fg),
            soft: rgb(p.soft),
            muted: rgb(p.muted),
            line: rgb(p.line),
            edge: rgb(p.edge),
            accent: rgb(p.accent),
            back: None,
        };
        let svg = View::new(chart, &std::collections::HashSet::new()).svg(CHART, &colors);
        let mut html = String::from("<figure>\n");
        let is_heatmap = matches!(chart.data, Data::Heatmap { .. });
        let names = chart.names();
        if !names.is_empty() {
            html.push_str("<figcaption>");
            for (index, name) in names.iter().enumerate() {
                let name = escape(name);
                if is_heatmap {
                    let _ = write!(html, "<span>{name}</span>");
                } else {
                    let _ = write!(
                        html,
                        "<span><i style=\"background:#{:06x}\"></i>{name}</span>",
                        series_color(index)
                    );
                }
            }
            html.push_str("</figcaption>\n");
        }
        let Size { width, height } = CHART;
        let _ = writeln!(
            html,
            "<img src=\"{}\" width=\"{width}\" height=\"{height}\" alt=\"{}\">\n</figure>",
            data_address("image/svg+xml", svg.as_bytes()),
            escape(&chart.description())
        );
        html
    }
}

fn show_picture(picture: &Picture) -> String {
    let is_small = picture.width.max(picture.height) < SMALL;
    let title = escape(&picture.title);
    let mut html = String::from("<figure>\n");
    if !title.is_empty() {
        let _ = writeln!(html, "<figcaption>{title}</figcaption>");
    }
    let (class, width) = if is_small {
        (" class=\"small\"", ENLARGED)
    } else {
        ("", picture.width)
    };
    let _ = writeln!(
        html,
        "<img{class} src=\"{}\" width=\"{width}\" alt=\"{title}\">\n</figure>",
        data_address("image/png", &picture.png)
    );
    html
}

/// A file as an address, so that it is inside of the page.
fn data_address(kind: &str, bytes: &[u8]) -> String {
    format!("data:{kind};base64,{}", BASE64_STANDARD.encode(bytes))
}

fn rgb(color: Color) -> u32 {
    color.0 >> 8
}

#[cfg(test)]
mod tests;
