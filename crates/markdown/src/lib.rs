//! What Markdown leaves to others: formulas and diagrams. Both become SVG pictures
//! that need no fonts of the system for formulas and no browser for diagrams. Also the
//! names of headings, which links use, and the quotes that are notes or warnings.
//!
//! A text can be anyone's, so nothing here loads anything, and a drawing that fails
//! never takes the app with it.

mod alert;
mod diagram;
mod drawn;
mod formula;
mod headings;
mod nesting;

use clover_words::t;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub use alert::Alert;
pub use diagram::draw_diagram;
pub use drawn::Drawn;
pub use formula::{Formula, draw_formula, only_formulas};
pub use headings::{Heading, HeadingNames, find_heading, headings, text_of};
pub use nesting::{read, shallow};

/// The colors of the window, as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct Ink {
    pub text: u32,
    pub muted: u32,
    /// Behind the names in a diagram.
    pub fill: u32,
    /// Behind groups and notes.
    pub soft_fill: u32,
    pub back: u32,
    pub accent: u32,
    pub is_dark: bool,
}

/// A picture. Lengths of a formula are in the size of the letters around it, those of
/// a diagram in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub svg: String,
    pub width: f64,
    pub height: f64,
    /// From the top to the line that letters stand on.
    pub baseline: f64,
}

/// The parts that draw read what people write, which may hit a mistake in them.
fn guarded<T>(draw: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(draw)).unwrap_or_else(|_| {
        Err(t("It could not be drawn. That is a mistake of the app.").to_owned())
    })
}

/// Without what comes before the reason, such as "ParseError at position 0: ".
fn reason(error: &impl ToString, before: &str) -> String {
    let error = error.to_string();
    let reason = error.split_once(": ").filter(|_| error.starts_with(before));
    reason
        .map_or(error.as_str(), |(_, reason)| reason)
        .to_owned()
}

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}
