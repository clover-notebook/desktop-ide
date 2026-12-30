//! What a number or a text in quotes is, for the explanation under the mouse. clangd only
//! says that it is one.

use clover_language::lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind};
use clover_values::{numbers, texts};
use clover_words::{plural, t};
use gpui_kit::component::input::{Rope, RopeExt};

/// Reading more for every move of the mouse would be felt.
const LARGEST: usize = 1_000_000;

/// None for anything else than a number or a text, and nothing inside for one that
/// explains itself.
pub fn explained(text: &Rope, offset: usize) -> Option<Option<Hover>> {
    if text.len() > LARGEST {
        return None;
    }
    let code = text.to_string();
    let (range, words) = if let Some(number) = numbers::at(&code, offset) {
        match about_number(&number.value) {
            Some(words) => (number.range, words),
            None => return Some(None),
        }
    } else {
        let quoted = texts::at(&code, offset)?;
        let range = quoted.range.clone();
        (range, about_text(&quoted))
    };
    let start = text.offset_to_position(range.start);
    let end = text.offset_to_position(range.end);
    Some(Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: words,
        }),
        range: Some(clover_language::lsp_types::Range::new(start, end)),
    }))
}

fn about_number(value: &numbers::Value) -> Option<String> {
    let mut lines = Vec::new();
    let mut line = |name: &str, value: String| lines.push(format!("{name}: `{value}`"));
    match value {
        numbers::Value::Whole { value, base } => {
            // Everyone knows what a 3 is.
            if *value < 10 {
                return None;
            }
            line(t("Decimal"), numbers::grouped(*value));
            line(t("Hexadecimal"), format!("0x{value:X}"));
            if *base == 8 {
                line(t("Octal"), format!("0{value:o}"));
            }
            line(t("Bits"), numbers::bits(*value));
            if let Some(size) = numbers::size(*value) {
                line(t("As a size"), size);
            }
            if let Some(letter) = numbers::letter(*value) {
                line(t("Letter"), letter.to_string());
            }
        }
        numbers::Value::Real { is_exact: true, .. } => {
            return Some(t("The computer keeps exactly this number.").to_owned());
        }
        numbers::Value::Real { stored, .. } => {
            line(t("What the computer keeps"), stored.clone());
        }
    }
    // Two spaces at the end of a line keep the lines apart in Markdown.
    Some(lines.join("  \n"))
}

fn about_text(text: &texts::Text) -> String {
    let mut words = plural(text.letters, "{count} letter", "{count} letters", &[]);
    words += "  \n";
    words += &plural(
        text.bytes + 1,
        "{count} byte in memory, with the 0 at the end",
        "{count} bytes in memory, with the 0 at the end",
        &[],
    );
    words
}
