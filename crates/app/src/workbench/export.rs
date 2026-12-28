//! Notebooks, Markdown files and code as a web page, on paper and as a PDF, and
//! notebooks as a source file.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clover_cells::source;
use clover_page::{Page, Part, Style, Styles};
use clover_settings::commands::Command;
use clover_settings::themes::{self, Palette};
use clover_workspace::save;
use gpui_kit::component::Rope;
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};
use gpui_kit::*;

use super::Workbench;
use crate::ask::{failed, tell};
use crate::document::{Content, Document};
use crate::look::{self, look};
use crate::places;
use crate::preferences::settings;
use crate::save_file::{file_name, save_file};

/// Long enough for the browser to have read a page that was printed.
const PRINTED: Duration = Duration::from_secs(60 * 60);

/// Everything that a page needs, without the window, so that it can be written in the
/// background.
struct Export {
    title: String,
    parts: Vec<Part>,
    folder: Option<PathBuf>,
    palette: Palette,
    is_dark: bool,
    code_font: String,
    has_ligatures: bool,
}

impl Export {
    /// Nothing for a picture or another file without a text.
    fn new(document: &Document, cx: &App) -> Option<Self> {
        let parts = match &document.content {
            Content::Text(_) if document.language == "markdown" => {
                vec![Part::Note(document.source(cx))]
            }
            Content::Text(_) => vec![Part::Code {
                text: document.source(cx),
                language: document.language.to_owned(),
                label: Some(document.name()),
            }],
            Content::Notebook(view) => view.read(cx).parts(cx),
            Content::Image | Content::Pdf(_) | Content::Other => return None,
        };
        let look = look(cx);
        let folder = document.path.parent().filter(|_| !document.untitled);
        Some(Self {
            title: document.name(),
            parts,
            folder: folder.map(Path::to_owned),
            palette: look.palette,
            is_dark: look.dark,
            code_font: look.code_font.family.to_string(),
            has_ligatures: settings(cx).editor.ligatures,
        })
    }

    /// Dark pages waste ink, so paper is always light.
    fn on_paper(mut self) -> Self {
        if let Some(theme) = themes::find("light") {
            self.palette = theme.palette;
            self.is_dark = false;
        }
        self
    }

    fn write(&self, prints: bool) -> String {
        let theme = look::highlight(&self.palette, self.is_dark);
        let page = Page {
            title: &self.title,
            palette: &self.palette,
            is_dark: self.is_dark,
            code_font: &self.code_font,
            has_ligatures: self.has_ligatures,
            folder: self.folder.as_deref(),
            prints,
            color: &|language, text| {
                let theme = theme.as_ref();
                theme.map_or_else(Vec::new, |theme| color(language, text, theme))
            },
        };
        page.write(&self.parts)
    }
}

fn color(language: &str, text: &str, theme: &HighlightTheme) -> Styles {
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, &Rope::from_str(text), None);
    let styles = highlighter.styles(&(0..text.len()), theme).into_iter();
    let colored = styles.filter_map(|(range, style)| {
        let style = Style {
            color: u32::from(Rgba::from(style.color?)) >> 8,
            is_italic: style.font_style == Some(FontStyle::Italic),
            is_bold: style
                .font_weight
                .is_some_and(|weight| weight >= FontWeight::BOLD),
        };
        Some((range, style))
    });
    colored.collect()
}

/// Leaves the page where a browser can open it, and removes those of earlier prints.
fn write_for_printing(export: &Export) -> Result<PathBuf, String> {
    let folder = places::cache().join("print");
    let problem = |error: std::io::Error| format!("The page for printing wasn't written: {error}.");
    fs::create_dir_all(&folder).map_err(problem)?;
    for entry in fs::read_dir(&folder).map_err(problem)?.flatten() {
        let changed = entry.metadata().and_then(|about| about.modified());
        let age = changed.ok().and_then(|time| time.elapsed().ok());
        if age.is_some_and(|age| age > PRINTED) {
            // Someone else may have it open. The next print tries again.
            let _ = fs::remove_file(entry.path());
        }
    }
    let path = folder.join(format!("{}.html", file_name(&export.title, "page")));
    save::write(&path, export.write(true).as_bytes())
        .map_err(|error| format!("The page for printing wasn't written: {error}."))?;
    Ok(path)
}

impl Workbench {
    pub(super) fn run_export_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.active_document() else {
            return tell("Open a file first.", window, cx);
        };
        let document = document.read(cx);
        let folder = match document.path.parent() {
            Some(folder) if !document.untitled => folder.to_owned(),
            _ => self.folder.clone().unwrap_or_else(places::home),
        };
        let stem = document.path.file_stem().unwrap_or_default();
        let stem = stem.to_string_lossy().into_owned();
        if command == Command::SaveAsSource {
            let Some(view) = document.notebook().map(|view| view.read(cx)) else {
                return tell("Open a notebook first.", window, cx);
            };
            let is_cpp = view.is_cpp();
            let cells = view.sources(cx);
            let make = move |_: &Path| {
                let cells = cells.iter().map(|(kind, text)| (*kind, text.as_str()));
                Ok(source::write(cells, is_cpp).into_bytes())
            };
            let extension = if is_cpp { "cpp" } else { "c" };
            return save_file(&stem, "notebook", extension, &folder, make, window, cx);
        }
        let Some(export) = Export::new(document, cx) else {
            return tell("This file has no text to export.", window, cx);
        };
        if command == Command::ExportPage {
            let make = move |_: &Path| Ok(export.write(false).into_bytes());
            return save_file(&stem, "page", "html", &folder, make, window, cx);
        }
        let export = export.on_paper();
        let work = cx
            .background_executor()
            .spawn(async move { write_for_printing(&export) });
        cx.spawn_in(window, async move |this, cx| {
            let written = work.await;
            let _ = this.update_in(cx, |_, window, cx| match written {
                Ok(page) => {
                    tell(
                        "Your browser opens the page and asks for a printer. Choose \
                         “Save as PDF” there for a file.",
                        window,
                        cx,
                    );
                    cx.open_with_system(&page);
                }
                Err(problem) => failed(problem, window, cx),
            });
        })
        .detach();
    }
}
