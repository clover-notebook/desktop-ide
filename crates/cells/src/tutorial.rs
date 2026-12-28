//! The notebook that explains notebooks. It is written as one Markdown text, which is
//! easier to read and change than a notebook.

use crate::file::{Cell, Kind, Notebook};

const TEXT: &str = include_str!("tutorial.md");

/// `keys` has the shortcuts that the text names, such as `("{run}", "F8")`.
pub fn notebook(keys: &[(&str, &str)]) -> Notebook {
    let mut text = TEXT.to_owned();
    for (name, keys) in keys {
        text = text.replace(name, keys);
    }
    let mut notebook = Notebook::default();
    notebook.cells = read(&text);
    notebook
}

/// A block that starts with "```c cell" or "```c declarations" becomes a cell that
/// runs. Any other block stays in the notes. Each heading starts new notes, so that
/// people can fold the chapters.
fn read(text: &str) -> Vec<Cell> {
    let mut cells = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    let mut kind = Kind::Markdown;
    let mut is_in_example = false;
    let mut finish = |lines: &mut Vec<&str>, kind| {
        let source = lines.join("\n");
        if !source.trim().is_empty() {
            cells.push(Cell::new(kind, source.trim()));
        }
        lines.clear();
    };
    for line in text.lines() {
        let next = match (kind, line) {
            (Kind::Markdown, "```c cell") => Some(Kind::Code),
            (Kind::Markdown, "```c declarations") => Some(Kind::Declarations),
            (Kind::Code | Kind::Declarations, "```") => Some(Kind::Markdown),
            _ => None,
        };
        if let Some(next) = next {
            finish(&mut lines, kind);
            kind = next;
            continue;
        }
        if kind == Kind::Markdown {
            if line.starts_with("```") {
                is_in_example = !is_in_example;
            } else if line.starts_with('#') && !is_in_example {
                finish(&mut lines, kind);
            }
        }
        lines.push(line);
    }
    finish(&mut lines, kind);
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divides_the_text() {
        let text = "# A\nb\n```c\n# define\n```\n```c cell\nint x;\n```\n\nc\n## D\n";
        let cells = read(text);
        let cells: Vec<_> = cells
            .iter()
            .map(|cell| (cell.kind, &*cell.source))
            .collect();
        assert_eq!(
            cells,
            [
                (Kind::Markdown, "# A\nb\n```c\n# define\n```"),
                (Kind::Code, "int x;"),
                (Kind::Markdown, "c"),
                (Kind::Markdown, "## D"),
            ]
        );
    }
}
