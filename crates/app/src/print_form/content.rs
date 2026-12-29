//! What files put on paper: their text in blocks, with colors. A notebook has a block
//! for each cell and each output.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use clover_cells::file::{Cell, Kind as CellKind, Notebook, Output, is_notebook};
use clover_cells::{charts, media, shown};
use clover_print::{Block, Kind, Section, Style, Styles};
use clover_settings::settings::Inks;
use clover_settings::themes::{self, Palette};
use clover_words::t;
use clover_workspace::text;
use gpui_kit::component::highlighter::HighlightTheme;

use crate::document::language_name;
use crate::look;

/// Longer files come from a program, and nobody wants them on paper.
const LARGEST: u64 = 4 * 1024 * 1024;
const GRAY: u32 = 0x55_5555;

pub struct Files {
    pub paths: Vec<PathBuf>,
    /// Texts that are open, which can be newer than the files.
    pub open: HashMap<PathBuf, String>,
    pub root: Option<PathBuf>,
}

/// Turns text into blocks in the colors of the paper.
struct Reader {
    palette: Palette,
    theme: Option<HighlightTheme>,
    is_mono: bool,
    tab_width: usize,
}

impl Reader {
    fn new(inks: Inks, tab_width: usize) -> Self {
        let id = if inks == Inks::Dark { "dark" } else { "light" };
        let palette = themes::find(id).unwrap_or(&themes::all()[0]).palette;
        Self {
            theme: look::highlight(&palette, inks == Inks::Dark),
            palette,
            is_mono: inks == Inks::Mono,
            tab_width,
        }
    }

    fn styles(&self, language: &str, text: &str) -> Styles {
        let theme = self.theme.as_ref();
        let mut styles = theme.map_or_else(Vec::new, |theme| look::colored(language, text, theme));
        if self.is_mono {
            let keyword = self.palette.keyword.0 >> 8;
            let comments = [self.palette.comment, self.palette.doc_comment].map(|it| it.0 >> 8);
            for (_, style) in &mut styles {
                let is_comment = comments.iter().any(|it| is_same(*it, style.color));
                *style = Style {
                    color: if is_comment { GRAY } else { 0 },
                    is_bold: is_same(style.color, keyword),
                    is_italic: is_comment,
                };
            }
        }
        styles
    }

    fn code(&self, label: Option<String>, language: &str, text: &str) -> Block {
        let styles = self.styles(language, text);
        Block::new(Kind::Code, label, text, &styles, self.tab_width)
    }

    fn plain(&self, kind: Kind, label: Option<String>, text: &str) -> Block {
        Block::new(kind, label, text, &Vec::new(), self.tab_width)
    }

    fn cell(&self, number: usize, cell: &Cell, language: &str) -> Vec<Block> {
        let words = match cell.kind {
            CellKind::Markdown if cell.source.trim().is_empty() => return Vec::new(),
            CellKind::Markdown => return vec![self.plain(Kind::Note, None, &cell.source)],
            CellKind::Code => t("Cell"),
            CellKind::Declarations => t("Declarations"),
        };
        let label = Some(format!("{words} {number}"));
        let mut blocks = vec![self.code(label, language, &cell.source)];
        let results = cell.output.as_ref().map(results).unwrap_or_default();
        if !results.is_empty() {
            let label = Some(t("Output").into());
            blocks.push(self.plain(Kind::Output, label, &results.join("\n")));
        }
        blocks
    }

    fn blocks(&self, path: &Path, text: &str) -> Vec<Block> {
        let notebook = is_notebook(path)
            .then_some(text)
            .and_then(|text| Notebook::read(text).ok());
        let blocks = match notebook {
            Some(notebook) => {
                let language = if notebook.is_cpp(path) { "cpp" } else { "c" };
                let cells = notebook.cells.iter().enumerate();
                cells
                    .flat_map(|(index, cell)| self.cell(index + 1, cell, language))
                    .collect()
            }
            None if text.is_empty() => Vec::new(),
            None => vec![self.code(None, language_name(path, text), text)],
        };
        if blocks.is_empty() {
            return vec![Block {
                kind: Kind::Note,
                label: Some(t("Empty file").into()),
                lines: Vec::new(),
            }];
        }
        blocks
    }
}

/// The window turns colors into another form and back, which isn't exact.
fn is_same(one: u32, other: u32) -> bool {
    let (one, other) = (one.to_be_bytes(), other.to_be_bytes());
    let mut pairs = one.iter().zip(other);
    pairs.all(|(one, other)| one.abs_diff(other) <= 2)
}

/// What a cell printed. Its charts and pictures are only named.
fn results(output: &Output) -> Vec<String> {
    let named = |what: &str, title: &str| match title {
        "" => format!("[{what}]"),
        title => format!("[{what}: {title}]"),
    };
    let text = shown::shown(&output.text);
    let text = text.trim_end_matches('\n');
    let mut results = Vec::new();
    if !text.is_empty() {
        results.push(text.to_owned());
    }
    let charts = charts::read(output);
    results.extend(
        charts
            .iter()
            .map(|it| named(t("Chart"), it.titles.title.as_deref().unwrap_or_default())),
    );
    let pictures = media::read(output);
    results.extend(pictures.iter().map(|it| named(t("Picture"), &it.title)));
    results
}

fn read(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > LARGEST {
        return None;
    }
    Some(text::decode(&std::fs::read(path).ok()?)?.source)
}

impl Files {
    fn name(&self, path: &Path) -> String {
        let inside = self
            .root
            .as_deref()
            .and_then(|root| path.strip_prefix(root).ok());
        match inside {
            Some(inside) => inside.to_string_lossy().replace('\\', "/"),
            None => path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        }
    }

    /// Everything with a text, and how many files have none. `None` once it isn't wanted
    /// anymore.
    pub fn read(
        &self,
        inks: Inks,
        tab_width: usize,
        goes_on: &dyn Fn() -> bool,
    ) -> Option<(Vec<Section>, usize)> {
        let reader = Reader::new(inks, tab_width);
        let mut sections = Vec::new();
        for path in &self.paths {
            if !goes_on() {
                return None;
            }
            let Some(text) = self.open.get(path).cloned().or_else(|| read(path)) else {
                continue;
            };
            sections.push(Section {
                name: self.name(path),
                blocks: reader.blocks(path, &text),
            });
        }
        let without = self.paths.len() - sections.len();
        Some((sections, without))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use serde_json::json;

    use super::*;

    fn files(root: &Path, names: &[&str]) -> Files {
        Files {
            paths: names.iter().map(|name| root.join(name)).collect(),
            open: HashMap::new(),
            root: Some(root.to_owned()),
        }
    }

    fn texts(block: &Block) -> Vec<&str> {
        block.lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn prints_what_is_in_the_editor() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.c"), "int old;\n").unwrap();
        std::fs::write(root.join("b.bin"), [0, 159, 146, 150, 0]).unwrap();
        std::fs::write(root.join("empty.h"), "").unwrap();
        let mut files = files(root, &["src/a.c", "b.bin", "empty.h", "gone.c"]);
        let new = "int new_one; // yes\n".to_owned();
        files.open.insert(root.join("src/a.c"), new);
        let (sections, without) = files.read(Inks::Light, 4, &|| true).unwrap();
        assert_eq!(without, 2);
        let names: Vec<_> = sections.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["src/a.c", "empty.h"]);
        assert_eq!(texts(&sections[0].blocks[0]), ["int new_one; // yes"]);
        assert_eq!(sections[1].blocks[0].label.as_deref(), Some("Empty file"));
        assert!(files.read(Inks::Light, 4, &|| false).is_none());
    }

    #[test]
    fn notebooks_have_a_block_for_each_cell_and_output() {
        let folder = tempfile::tempdir().unwrap();
        let mut notebook = Notebook::default();
        let mut run = Cell::new(CellKind::Code, "printf(\"hi\\n\");");
        run.output = Some(Output {
            text: "\u{1b}[31mhi\u{1b}[0m\n".into(),
            charts: Some(json!([{
                "title": "Speed", "kind": "lines",
                "series": [{ "name": "a", "points": [[0, 1]] }]
            }])),
            ..Output::default()
        });
        notebook.cells = vec![
            Cell::new(CellKind::Markdown, "# Title"),
            Cell::new(CellKind::Declarations, "int x;"),
            run,
        ];
        let path = folder.path().join("notes.ccnb");
        std::fs::write(&path, notebook.write()).unwrap();
        let files = files(folder.path(), &["notes.ccnb"]);
        let (sections, _) = files.read(Inks::Light, 4, &|| true).unwrap();
        let blocks = &sections[0].blocks;
        let labels: Vec<_> = blocks.iter().map(|it| it.label.as_deref()).collect();
        let wanted = [None, Some("Declarations 2"), Some("Cell 3"), Some("Output")];
        assert_eq!(labels, wanted);
        assert_eq!(texts(&blocks[3]), ["hi", "[Chart: Speed]"]);
    }

    #[test]
    fn a_printer_without_colors_still_tells_words_apart() {
        let reader = Reader::new(Inks::Mono, 4);
        let text = "return 1; // why";
        let styles = reader.styles("c", text);
        let of = |word: &str| {
            let at = text.find(word).unwrap();
            let found = styles.iter().find(|(range, _)| range.contains(&at));
            found.unwrap().1
        };
        assert!(of("return").is_bold);
        assert_eq!(of("return").color, 0);
        assert!(of("// why").is_italic);
        assert_eq!(of("// why").color, GRAY);
        assert!(styles.iter().all(|(_, it)| [0, GRAY].contains(&it.color)));
    }
}
