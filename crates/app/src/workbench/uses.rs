//! The panel with places in the code: where a name is used, what takes its place, or which
//! functions nothing uses. A name can have thousands, so only the visible ones are drawn.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::PathBuf;

use clover_language::lsp_types::{self, Location};
use clover_language::{clangd, convert};
use clover_words::{plural, t};
use clover_workspace::text;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::look::{c, look, u};
use crate::notebook::cell_of;
use crate::sides::Sides;
use crate::widgets::{column, icon, row, text as words};

/// How high each line is.
const ROW: f32 = 23.;

/// Where a name is used.
pub struct Uses {
    pub name: String,
    /// clangd only looks for namespaces in the file where it was asked.
    pub only_open: bool,
    pub about: About,
    pub places: Vec<Use>,
    /// Each file, and below it its places.
    rows: Vec<Row>,
}

#[derive(Clone, Copy)]
enum Row {
    /// Of the place with this number, which is the first in it.
    File(usize),
    Place(usize),
}

impl Uses {
    pub fn new(name: String, about: About, places: Vec<Use>, only_open: bool) -> Self {
        let mut rows = Vec::new();
        for (index, place) in places.iter().enumerate() {
            if index == 0 || places[index - 1].file != place.file {
                rows.push(Row::File(index));
            }
            rows.push(Row::Place(index));
        }
        Self {
            name,
            only_open,
            about,
            places,
            rows,
        }
    }
}

pub struct Use {
    pub file: PathBuf,
    /// Counted from 1. The column counts bytes.
    pub line: u32,
    pub column: u32,
    pub text: String,
    /// What there is to say about it.
    pub note: Option<String>,
}

/// What the places have to do with the name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum About {
    Uses,
    /// They take over from it.
    Implementations,
    /// There is no name: these are all functions that nothing uses.
    Unused,
}

impl Workbench {
    pub(super) fn render_uses(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let Some(uses) = &self.uses else {
            return row().into_any_element();
        };
        let count = uses.places.len();
        let title = match count {
            0 if uses.about == About::Unused => t("Every function here is used").to_owned(),
            _ if uses.about == About::Unused => plural(
                count,
                "{count} function that nothing uses",
                "{count} functions that nothing uses",
                &[],
            ),
            _ if uses.about == About::Implementations => {
                t!("What takes the place of “{name}”", name = uses.name)
            }
            0 => t!("“{name}” is used nowhere", name = uses.name),
            1 => t!("“{name}” is used once", name = uses.name),
            _ => plural(
                count,
                "“{name}” is used {count} time",
                "“{name}” is used {count} times",
                &[("name", &uses.name)],
            ),
        };
        let mut list = column()
            .size_full()
            .py(u(6.))
            .child(words(title, 12., look.muted).px(u(16.)).py(u(4.)));
        if uses.about == About::Unused && count > 0 {
            let hint = t(
                "No code in this project says their names. Programs elsewhere could still use them, if this is a library.",
            );
            list = list.child(words(hint, 12., look.muted).px(u(16.)).pb(u(4.)));
        }
        if uses.only_open {
            let hint = t(
                "Only in this file or notebook. Namespaces can't be looked up in the others: search for the name instead.",
            );
            list = list.child(words(hint, 12., look.muted).px(u(16.)).pb(u(4.)));
        }
        let rows = uniform_list(
            "uses",
            uses.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|row| this.render_use(row, cx)).collect()
            }),
        )
        .track_scroll(&self.uses_walk.scroll)
        .size_full();
        let lines = uses.rows.iter();
        let places: Vec<_> = lines.map(|row| matches!(row, Row::Place(_))).collect();
        let is_line = move |at: usize| places[at];
        let walk = &self.uses_walk;
        list.child(walk.around(rows, uses.rows.len(), is_line, window, cx))
            .into_any_element()
    }

    fn render_use(&self, row_index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let known = self.uses.as_ref();
        // The list can be a moment older than what is known.
        let Some((uses, kind)) = known.and_then(|uses| Some((uses, *uses.rows.get(row_index)?)))
        else {
            return row().into_any_element();
        };
        let line = row().w_full().h(u(ROW)).px(u(16.));
        let index = match kind {
            Row::File(index) => {
                let file = &uses.places[index].file;
                let name = match cell_of(file) {
                    Some((notebook, cell)) => {
                        t!(
                            "{place}, cell {cell}",
                            place = self.short_path(notebook),
                            cell = cell + 1
                        )
                    }
                    None => self.short_path(file),
                };
                return line
                    .gap(u(8.))
                    .child(icon("file", 13., look.muted))
                    .child(words(name, 12.5, look.fg))
                    .into_any_element();
            }
            Row::Place(index) => index,
        };
        let (place, hover) = (&uses.places[index], c(look.hover));
        let (file, number, column) = (place.file.clone(), place.line, place.column);
        let line = line
            .id(("use", index))
            .role(Role::Button)
            .aria_label(format!("{number}: {}", place.text.trim()))
            .gap(u(12.))
            .hover(move |style| style.bg(hover))
            .child(
                words(number.to_string(), 12., look.hint)
                    .font(look.code_font.clone())
                    .w(u(44.))
                    .text_end(),
            )
            .child(
                words(place.text.clone(), 12.5, look.soft)
                    .font(look.code_font.clone())
                    .flex_1()
                    .min_w_0()
                    .text_left()
                    .truncate(),
            )
            .children(place.note.clone().map(|note| words(note, 12., look.muted)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.go_to_place(&file, number, column, window, cx);
            }));
        self.uses_walk.line(row_index, line, cx).into_any_element()
    }
}

/// The lines with these places, with every file read once.
#[allow(clippy::mutable_key_type)]
pub fn read_uses(places: Vec<Location>, open: HashMap<PathBuf, String>) -> Vec<Use> {
    let mut files: BTreeMap<PathBuf, Vec<lsp_types::Range>> = BTreeMap::new();
    for place in places {
        if let Some(path) = clangd::path(&place.uri) {
            files.entry(path).or_default().push(place.range);
        }
    }
    let mut uses = Vec::new();
    for (file, mut ranges) in files {
        ranges.sort_by_key(|range| range.start);
        ranges.dedup();
        let source = open.get(&file).cloned().or_else(|| {
            let bytes = std::fs::read(&file).ok()?;
            Some(text::decode(&bytes)?.source)
        });
        let source = source.unwrap_or_default();
        let lines = convert::Lines::new(&source);
        for range in ranges {
            let line = lines.line(range.start.line);
            let before = line.chars().take(range.start.character as usize);
            uses.push(Use {
                file: file.clone(),
                line: range.start.line + 1,
                column: before.map(char::len_utf8).sum::<usize>() as u32 + 1,
                text: line.trim().to_owned(),
                note: None,
            });
        }
    }
    uses
}
