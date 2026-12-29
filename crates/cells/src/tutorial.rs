//! The notebook that explains notebooks. It is written as one Markdown text, which is
//! easier to read and change than a notebook. Its translations only have the text, with
//! an `@` for each block of code, so that the code is the same in every language.

use crate::file::{Cell, Kind, Notebook};
use clover_words::Language;

const TEXT: &str = include_str!("tutorial.md");

fn translation(language: Language) -> Option<&'static str> {
    use Language::*;
    Some(match language {
        English => return None,
        French => include_str!("tutorial/fr.md"),
        Spanish => include_str!("tutorial/es.md"),
        Italian => include_str!("tutorial/it.md"),
        German => include_str!("tutorial/de.md"),
        Portuguese => include_str!("tutorial/pt.md"),
        Russian => include_str!("tutorial/ru.md"),
        Chinese => include_str!("tutorial/zh.md"),
        Japanese => include_str!("tutorial/ja.md"),
        Korean => include_str!("tutorial/ko.md"),
        Arabic => include_str!("tutorial/ar.md"),
    })
}

/// Puts the blocks of code of the English text into a translation.
fn with_code(translation: &str) -> String {
    let mut blocks = TEXT.split("```").skip(1).step_by(2);
    let lines = translation.lines().map(|line| match line {
        "@" => blocks
            .next()
            .map_or_else(String::new, |code| format!("```{code}```")),
        _ => line.to_owned(),
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// `keys` has the shortcuts that the text names, such as `("{run}", "F8")`.
pub fn notebook(language: Language, keys: &[(&str, &str)]) -> Notebook {
    let mut text = translation(language).map_or_else(|| TEXT.to_owned(), with_code);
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

    #[test]
    fn has_the_same_parts_in_every_language() {
        let shape = |language| {
            let cells = notebook(language, &[]).cells;
            let code = |cell: &Cell| (cell.kind != Kind::Markdown).then(|| cell.source.clone());
            let cells = cells.iter().map(|cell| (cell.kind, code(cell)));
            cells.collect::<Vec<_>>()
        };
        for language in Language::ALL {
            assert_eq!(shape(language), shape(Language::English), "{language:?}");
            let text = translation(language).map_or_else(|| TEXT.to_owned(), with_code);
            assert_eq!(text.matches("```").count(), TEXT.matches("```").count());
            for name in ["{cell}", "{run}", "{save}"] {
                assert_eq!(text.matches(name).count(), 1, "{name} in {language:?}");
            }
        }
    }
}
