//! Between the cells of notebooks and the one program that clangd reads for each
//! notebook. In answers, a cell looks like a file inside of its notebook, such as
//! `notes.ccnb/cell-3.c`, as in the messages of the compiler.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_cells::file::Notebook;
use clover_cells::plan::Step;
use clover_cells::reading::Reading;
use clover_language::lsp_types::*;
use clover_language::{clangd, convert};
use clover_toolchain::diagnostics::Diagnostic as Problem;
use clover_words::t;

use crate::notebook::cell_name;

/// A notebook as clangd knows it.
#[derive(Clone)]
pub struct Sheet {
    pub notebook: PathBuf,
    pub is_cpp: bool,
    pub reading: Arc<Reading>,
}

impl Sheet {
    /// A notebook that isn't open. The answer is `None` if it can't be read.
    pub fn from_disk(notebook: &Path) -> Option<Self> {
        let file = Notebook::read(&std::fs::read_to_string(notebook).ok()?).ok()?;
        let is_cpp = file.is_cpp(notebook);
        let steps = file.cells.into_iter().zip(0..).map(|(cell, number)| Step {
            cell: number,
            kind: cell.kind,
            source: cell.source,
        });
        let steps: Vec<_> = steps.collect();
        Some(Self {
            notebook: notebook.to_owned(),
            is_cpp,
            reading: Arc::new(Reading::new(&steps, &[], file.execution_mode, is_cpp)),
        })
    }

    /// The text of each cell with code, under its name.
    pub fn texts(&self) -> impl Iterator<Item = (PathBuf, String)> {
        (0..self.reading.cells()).filter_map(|cell| {
            let lines: Vec<_> = self.reading.lines(cell)?.collect();
            Some((self.path(cell), lines.join("\n")))
        })
    }

    pub fn path(&self, cell: usize) -> PathBuf {
        self.notebook.join(cell_name(cell, self.is_cpp))
    }

    /// A place in the text as one in a cell. It can't go from one cell to the next.
    fn range(&self, range: Range) -> Option<(usize, Range)> {
        let (cell, start) = self.reading.cell(range.start.line)?;
        let end = match self.reading.cell(range.end.line) {
            Some((same, line)) if same == cell && line >= start => {
                Position::new(line, range.end.character)
            }
            // A whole line ends at the start of the next one, which can be elsewhere.
            _ if range.end == Position::new(range.start.line + 1, 0) => Position::new(start + 1, 0),
            _ => return None,
        };
        Some((
            cell,
            Range::new(Position::new(start, range.start.character), end),
        ))
    }

    /// Where a mistake is shown, or `None` when it is about nothing that people wrote.
    pub fn problem(&self, mut problem: Problem) -> Option<Problem> {
        if self.may_be_known(&problem) {
            return None;
        }
        // Notes about other files stay as they are.
        let file = problem.file.clone();
        self.place(&mut problem)?;
        problem
            .notes
            .retain_mut(|note| note.file != file || self.place(note).is_some());
        Some(problem)
    }

    fn place(&self, problem: &mut Problem) -> Option<()> {
        let (cell, line) = self.reading.cell(problem.line.checked_sub(1)?)?;
        problem.end = problem.end.and_then(|(end, column)| {
            let (other, end) = self.reading.cell(end.checked_sub(1)?)?;
            (other == cell).then_some((end + 1, column))
        });
        problem.line = line + 1;
        problem.file = self.path(cell);
        Some(())
    }

    /// In Free mode, a cell can use what a cell below it declares, once that one ran.
    fn may_be_known(&self, problem: &Problem) -> bool {
        let is_unknown = ["undeclared", t("Unknown type name"), "undefined"];
        let mut words = problem.message.split('\'');
        is_unknown.iter().any(|sign| problem.message.contains(sign))
            && words.nth(1).is_some_and(|name| {
                let line = problem.line.saturating_sub(1);
                self.reading.may_be_known(line, name)
            })
    }
}

/// All open notebooks, by the names under which clangd knows them, as they were when
/// something was asked. The answer is about that state.
#[derive(Clone, Default)]
pub struct Sheets(Arc<HashMap<PathBuf, Sheet>>);

impl Sheets {
    pub fn new(sheets: impl IntoIterator<Item = (PathBuf, Sheet)>) -> Self {
        Self(Arc::new(sheets.into_iter().collect()))
    }

    pub fn at(&self, uri: &Uri) -> Option<&Sheet> {
        self.0.get(&clangd::path(uri)?)
    }

    /// Whether it is a file and not the program of a notebook.
    pub fn is_file(&self, uri: &Uri) -> bool {
        self.at(uri).is_none()
    }

    /// A place as people know it, or `None` when it is in the frame around the cells.
    pub fn location(&self, place: Location) -> Option<Location> {
        let Some(sheet) = self.at(&place.uri) else {
            return Some(place);
        };
        let (cell, range) = sheet.range(place.range)?;
        Some(Location::new(clangd::uri(&sheet.path(cell))?, range))
    }

    pub fn link(&self, mut link: LocationLink) -> Option<LocationLink> {
        let place = Location::new(link.target_uri, link.target_selection_range);
        let place = self.location(place)?;
        link.target_uri = place.uri;
        (link.target_range, link.target_selection_range) = (place.range, place.range);
        // The line that was asked about isn't one that the editor knows.
        link.origin_selection_range = None;
        Some(link)
    }

    /// The same changes for cells. `asked` is the cell that gets new `#include` lines.
    /// `None` when something else than the text of cells would change.
    pub fn edit(&self, edit: WorkspaceEdit, asked: Option<usize>) -> Option<WorkspaceEdit> {
        if self.0.is_empty() {
            return Some(edit);
        }
        #[allow(clippy::mutable_key_type)]
        let mut changes: HashMap<Uri, Vec<TextEdit>> = HashMap::new();
        for (path, edits) in convert::changes(edit)? {
            let Some(sheet) = self.0.get(&path) else {
                changes
                    .entry(clangd::uri(&path)?)
                    .or_default()
                    .extend(edits);
                continue;
            };
            for edit in edits {
                let (cell, edit) = sheet_edit(sheet, edit, asked)?;
                let uri = clangd::uri(&sheet.path(cell))?;
                changes.entry(uri).or_default().push(edit);
            }
        }
        Some(WorkspaceEdit::new(changes))
    }

    /// What completion puts into the cell where it was asked.
    pub fn completion(&self, uri: &Uri, asked: usize, item: &mut CompletionItem) {
        let Some(sheet) = self.at(uri) else { return };
        let here = |range: &mut Range| {
            let place = sheet.range(*range).filter(|(cell, _)| *cell == asked);
            place.map(|(_, new)| *range = new).is_some()
        };
        let is_here = match &mut item.text_edit {
            Some(CompletionTextEdit::Edit(edit)) => here(&mut edit.range),
            Some(CompletionTextEdit::InsertAndReplace(edit)) => {
                here(&mut edit.insert) && here(&mut edit.replace)
            }
            None => true,
        };
        if !is_here {
            item.text_edit = None;
        }
        let more = item.additional_text_edits.take().into_iter().flatten();
        let more = more.filter_map(|edit| {
            let (cell, edit) = sheet_edit(sheet, edit, Some(asked))?;
            (cell == asked).then_some(edit)
        });
        item.additional_text_edits = Some(more.collect());
    }

    pub fn hover(&self, uri: &Uri, hover: &mut Hover) {
        if let Some(sheet) = self.at(uri) {
            let range = hover.range.and_then(|range| sheet.range(range));
            hover.range = range.map(|(_, range)| range);
        }
    }
}

fn sheet_edit(
    sheet: &Sheet,
    mut edit: TextEdit,
    asked: Option<usize>,
) -> Option<(usize, TextEdit)> {
    // clangd wants it below the others, which are in front of all cells.
    let is_include = edit.range.start == edit.range.end && edit.new_text.starts_with("#include");
    if let Some(asked) = asked.filter(|_| is_include) {
        edit.range = Range::default();
        return Some((asked, edit));
    }
    let (cell, range) = match sheet.range(edit.range) {
        Some(found) => found,
        None => {
            // A new line below the last one of a cell would be in the frame.
            let start = edit.range.start;
            let is_line = start == edit.range.end && start.character == 0;
            let line = edit.new_text.strip_suffix('\n').filter(|_| is_line)?;
            let above = start.line.checked_sub(1)?;
            let (cell, row) = sheet.reading.cell(above)?;
            let text = sheet.reading.text.lines().nth(above as usize)?;
            let end = Position::new(row, text.encode_utf16().count() as u32);
            edit.new_text = format!("\n{line}");
            (cell, Range::new(end, end))
        }
    };
    edit.range = range;
    Some((cell, edit))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::path::Path;

    use clover_cells::file::{Kind, Mode};
    use clover_cells::plan::Step;
    use clover_toolchain::diagnostics::Severity;

    use super::*;

    fn folder() -> PathBuf {
        std::env::temp_dir().join("été notes")
    }

    fn sheets() -> (Uri, Sheets, Sheet) {
        let sources = ["int x = 1;\nint y = x;", "x = 2;", "int late;"];
        let cells = sources.iter().zip(1..).map(|(source, cell)| Step {
            cell,
            kind: Kind::Code,
            source: (*source).to_owned(),
        });
        let cells: Vec<_> = cells.collect();
        let sheet = Sheet {
            notebook: folder().join("a.ccnb"),
            is_cpp: false,
            reading: Arc::new(Reading::new(&cells, &[], Mode::Free, false)),
        };
        let path = folder().join("notebook.c");
        let sheets = Sheets::new([(path.clone(), sheet.clone())]);
        (clangd::uri(&path).unwrap(), sheets, sheet)
    }

    fn range(line: u32, from: u32, to: u32) -> Range {
        Range::new(Position::new(line, from), Position::new(line, to))
    }

    #[test]
    fn answers_are_about_cells() {
        let (uri, sheets, sheet) = sheets();
        let line = |cell, line| sheet.reading.line(cell, line).unwrap();
        let place = sheets.location(Location::new(uri.clone(), range(line(0, 1), 4, 5)));
        let place = place.unwrap();
        assert_eq!(
            clangd::path(&place.uri),
            Some(folder().join("a.ccnb/cell-1.c"))
        );
        assert_eq!(place.range, range(1, 4, 5));
        assert!(
            sheets
                .location(Location::new(uri, range(0, 0, 1)))
                .is_none()
        );
        let other = Location::new(clangd::uri(&folder().join("b.c")).unwrap(), range(0, 0, 1));
        assert_eq!(sheets.location(other.clone()), Some(other));
    }

    #[test]
    #[allow(clippy::mutable_key_type)]
    fn one_change_can_reach_several_cells() {
        let (uri, sheets, sheet) = sheets();
        let line = |cell, line| sheet.reading.line(cell, line).unwrap();
        let new = |range| TextEdit::new(range, "z".into());
        let edits = vec![
            new(range(line(0, 0), 4, 5)),
            new(range(line(0, 1), 8, 9)),
            new(range(line(1, 0), 0, 1)),
        ];
        let whole = WorkspaceEdit::new(HashMap::from([(uri.clone(), edits)]));
        let changes = convert::changes(sheets.edit(whole, None).unwrap()).unwrap();
        let changes: Vec<_> = changes
            .iter()
            .map(|(path, edits)| (path.strip_prefix(folder()).unwrap(), edits.len()))
            .collect();
        assert_eq!(
            changes,
            [
                (Path::new("a.ccnb/cell-1.c"), 2),
                (Path::new("a.ccnb/cell-2.c"), 1)
            ]
        );
        // Nobody could see a change of the frame.
        let frame = WorkspaceEdit::new(HashMap::from([(uri.clone(), vec![new(range(0, 0, 1))])]));
        assert!(sheets.edit(frame, None).is_none());
        // A brace below the last line of a cell stays in it.
        let below = line(1, 0) + 1;
        let brace = TextEdit::new(range(below, 0, 0), "}\n".into());
        let brace = WorkspaceEdit::new(HashMap::from([(uri.clone(), vec![brace])]));
        let changes = convert::changes(sheets.edit(brace, None).unwrap()).unwrap();
        assert_eq!(changes[0].0, folder().join("a.ccnb/cell-2.c"));
        assert_eq!(changes[0].1, [TextEdit::new(range(0, 6, 6), "\n}".into())]);
        let include = TextEdit::new(range(1, 0, 0), "#include <math.h>\n".into());
        let include = WorkspaceEdit::new(HashMap::from([(uri, vec![include])]));
        let changes = convert::changes(sheets.edit(include, Some(1)).unwrap()).unwrap();
        assert_eq!(changes[0].0, folder().join("a.ccnb/cell-2.c"));
        assert_eq!(changes[0].1[0].range, Range::default());
    }

    #[test]
    fn mistakes_are_shown_in_their_cell() {
        let (_, _, sheet) = sheets();
        let problem = |line, message: &str| Problem {
            severity: Severity::Error,
            file: folder().join("notebook.c"),
            line,
            column: 3,
            end: Some((line, 4)),
            message: message.to_owned(),
            option: None,
            notes: Vec::new(),
        };
        let line = sheet.reading.line(1, 0).unwrap() + 1;
        let shown = sheet.problem(problem(line, "Expected expression")).unwrap();
        assert_eq!((shown.line, shown.end), (1, Some((1, 4))));
        assert_eq!(shown.file, folder().join("a.ccnb/cell-2.c"));
        let unknown = |name| format!("Use of undeclared identifier '{name}'");
        assert!(sheet.problem(problem(line, &unknown("late"))).is_none());
        assert!(sheet.problem(problem(line, &unknown("lat"))).is_some());
        assert!(sheet.problem(problem(1, "In the frame")).is_none());
    }
}
