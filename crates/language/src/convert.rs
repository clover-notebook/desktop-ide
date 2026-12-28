//! Between the words of the protocol and ours. Its lines and letters start at 0. Ours
//! start at 1 and count bytes, as compilers do.

use std::ops::Range;
use std::path::{Path, PathBuf};

use clover_toolchain::diagnostics::{Diagnostic, Severity};
use lsp_types::{
    DiagnosticSeverity, DocumentChangeOperation, DocumentChanges, Documentation, NumberOrString,
    OneOf, ParameterLabel, Position, SignatureHelp, TextEdit, WorkspaceEdit,
};

use crate::{advice, clangd};

/// Finds places in a text quickly, because a long file can have many mistakes.
pub struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    pub fn new(text: &'a str) -> Self {
        let starts = text.match_indices('\n').map(|(at, _)| at + 1);
        Self {
            text,
            starts: std::iter::once(0).chain(starts).collect(),
        }
    }

    pub fn line(&self, line: u32) -> &'a str {
        let Some(&start) = self.starts.get(line as usize) else {
            return "";
        };
        let next = self.starts.get(line as usize + 1);
        &self.text[start..next.map_or(self.text.len(), |next| next - 1)]
    }

    /// The byte where a place is. One past the end of a line or text is its end.
    pub fn offset(&self, place: Position) -> usize {
        match self.starts.get(place.line as usize) {
            Some(start) => start + bytes(self.line(place.line), place.character),
            None => self.text.len(),
        }
    }

    /// The other way around.
    pub fn position(&self, offset: usize) -> Position {
        let line = self.starts.partition_point(|&start| start <= offset) - 1;
        let letters = self.text[self.starts[line]..offset].chars().count();
        Position::new(line as u32, letters as u32)
    }

    /// clangd marks what comes after a missing `;`, often on another line. The compiler
    /// names the end of what is before, which is where people have to write it.
    fn where_missing(&self, problem: &lsp_types::Diagnostic) -> Option<lsp_types::Range> {
        if !problem.message.starts_with("Expected ';'") {
            return None;
        }
        let before = self.text[..self.offset(problem.range.start)].trim_end();
        let line = before.matches('\n').count() as u32;
        let start = self.starts[line as usize];
        let end = before[start..].chars().count() as u32;
        let place = |letter| Position::new(line, letter);
        Some(lsp_types::Range::new(
            place(end.checked_sub(1)?),
            place(end),
        ))
    }

    fn place(&self, place: Position) -> (u32, u32) {
        let column = bytes(self.line(place.line), place.character);
        (place.line + 1, column as u32 + 1)
    }
}

fn bytes(line: &str, letters: u32) -> usize {
    line.char_indices()
        .nth(letters as usize)
        .map_or(line.len(), |(at, _)| at)
}

/// Mistakes that clangd found in `file`, which has this text.
pub fn mistakes(found: &[lsp_types::Diagnostic], file: &Path, text: &str) -> Vec<Diagnostic> {
    let lines = Lines::new(text);
    let one = |problem: &lsp_types::Diagnostic| {
        let range = lines.where_missing(problem).unwrap_or(problem.range);
        let (line, column) = lines.place(range.start);
        let severity = match problem.severity {
            // A project can ask for errors. Otherwise the code is right, and could be better.
            Some(DiagnosticSeverity::WARNING) if advice::rule(problem).is_some() => Severity::Note,
            Some(DiagnosticSeverity::WARNING) => Severity::Warning,
            Some(DiagnosticSeverity::INFORMATION | DiagnosticSeverity::HINT) => Severity::Note,
            _ => Severity::Error,
        };
        let related = problem.related_information.iter().flatten();
        let notes = related.filter_map(|note| {
            let file = clangd::path(&note.location.uri)?;
            let start = note.location.range.start;
            Some(Diagnostic {
                severity: Severity::Note,
                file,
                line: start.line + 1,
                column: start.character + 1,
                end: None,
                message: note.message.clone(),
                option: None,
                notes: Vec::new(),
            })
        });
        let code = match &problem.code {
            Some(NumberOrString::String(code)) if code.starts_with("-W") => Some(code.clone()),
            _ => advice::rule(problem).map(str::to_owned),
        };
        let message = problem.message.replace(" (fix available)", "");
        Diagnostic {
            severity,
            file: file.to_owned(),
            line,
            column,
            end: Some(lines.place(range.end)),
            message: message.trim().to_owned(),
            option: code,
            notes: notes.collect(),
        }
    };
    found.iter().map(one).collect()
}

/// The changes to each file. `None` when it wants more than to change text, such as
/// to create a file, because doing only a part of it would break the project.
pub fn changes(edit: WorkspaceEdit) -> Option<Vec<(PathBuf, Vec<TextEdit>)>> {
    let documents = match edit.document_changes {
        Some(DocumentChanges::Edits(edits)) => edits,
        Some(DocumentChanges::Operations(operations)) => operations
            .into_iter()
            .map(|operation| match operation {
                DocumentChangeOperation::Edit(edit) => Some(edit),
                DocumentChangeOperation::Op(_) => None,
            })
            .collect::<Option<_>>()?,
        None => {
            // The order is only for people, who see it in messages.
            #[allow(clippy::mutable_key_type)]
            let changes = edit.changes.unwrap_or_default();
            let mut files = changes
                .into_iter()
                .map(|(uri, edits)| Some((clangd::path(&uri)?, edits)))
                .collect::<Option<Vec<_>>>()?;
            files.sort_by(|a, b| a.0.cmp(&b.0));
            return Some(files);
        }
    };
    documents
        .into_iter()
        .map(|document| {
            let edits = document.edits.into_iter().map(|edit| match edit {
                OneOf::Left(edit) => edit,
                OneOf::Right(annotated) => annotated.text_edit,
            });
            Some((clangd::path(&document.text_document.uri)?, edits.collect()))
        })
        .collect()
}

/// The parts of a text that the changes replace, in bytes.
pub fn places(text: &str, edits: &[TextEdit]) -> Vec<Range<usize>> {
    let lines = Lines::new(text);
    edits
        .iter()
        .map(|edit| lines.offset(edit.range.start)..lines.offset(edit.range.end))
        .collect()
}

/// The text after the changes. All places in `edits` are
/// from before.
pub fn apply(text: &str, edits: &[TextEdit]) -> String {
    let lines = Lines::new(text);
    let mut edits: Vec<(Range<usize>, &str)> = edits
        .iter()
        .map(|edit| {
            let start = lines.offset(edit.range.start);
            let end = lines.offset(edit.range.end);
            (start..end.max(start), edit.new_text.as_str())
        })
        .collect();
    // Texts put in at the same place keep their order.
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut result = String::with_capacity(text.len());
    let mut done = 0;
    for (range, new) in edits {
        // The protocol forbids changes that overlap.
        if range.start < done {
            continue;
        }
        result += &text[done..range.start];
        result += new;
        done = range.end;
    }
    result + &text[done..]
}

/// One way to call a function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub text: String,
    /// The bytes of `text` with the parameter that the cursor is at.
    pub parameter: Option<Range<usize>>,
    pub comment: String,
}

/// Every way to call the function around the cursor, the most likely one first.
pub fn signatures(help: SignatureHelp) -> Vec<Signature> {
    let first = help.active_signature.unwrap_or(0) as usize;
    let mut found: Vec<_> = help
        .signatures
        .into_iter()
        .map(|signature| {
            let at = signature.active_parameter.or(help.active_parameter);
            let parameters = signature.parameters.unwrap_or_default();
            let parameter = at.and_then(|at| parameters.get(at as usize));
            let parameter = parameter.and_then(|parameter| match &parameter.label {
                ParameterLabel::LabelOffsets([from, to]) => {
                    let place = |letters| bytes(&signature.label, letters);
                    Some(place(*from)..place(*to))
                }
                ParameterLabel::Simple(words) => {
                    let at = signature.label.find(words)?;
                    Some(at..at + words.len())
                }
            });
            Signature {
                parameter: parameter.filter(|range| range.start < range.end),
                comment: match signature.documentation {
                    Some(Documentation::String(words)) => words,
                    Some(Documentation::MarkupContent(words)) => words.value,
                    None => String::new(),
                },
                text: signature.label,
            }
        })
        .collect();
    if first < found.len() {
        found[..=first].rotate_right(1);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{ParameterInformation, SignatureInformation};

    #[test]
    fn reads_the_ways_to_call_a_function() {
        let way = |label: &str, parameters: Vec<ParameterLabel>| SignatureInformation {
            label: label.into(),
            documentation: Some(Documentation::String("Why.".into())),
            parameters: Some(
                parameters
                    .into_iter()
                    .map(|label| ParameterInformation {
                        label,
                        documentation: None,
                    })
                    .collect(),
            ),
            active_parameter: None,
        };
        let found = signatures(SignatureHelp {
            signatures: vec![
                way("f() -> int", vec![]),
                way(
                    "f(été a, int b)",
                    vec![
                        ParameterLabel::LabelOffsets([2, 7]),
                        ParameterLabel::LabelOffsets([9, 14]),
                    ],
                ),
                way(
                    "f(int a, int c)",
                    vec![
                        ParameterLabel::Simple("int a".into()),
                        ParameterLabel::Simple("int c".into()),
                    ],
                ),
            ],
            active_signature: Some(1),
            active_parameter: Some(1),
        });
        let shown = |signature: &Signature| {
            let range = signature.parameter.clone();
            range.map(|range| signature.text[range].to_owned())
        };
        let shown: Vec<_> = found.iter().map(shown).collect();
        assert_eq!(shown, [Some("int b".into()), None, Some("int c".into())]);
        assert_eq!(found[0].comment, "Why.");
    }

    fn edit(from: (u32, u32), to: (u32, u32), text: &str) -> TextEdit {
        let place = |(line, letter)| Position::new(line, letter);
        TextEdit::new(lsp_types::Range::new(place(from), place(to)), text.into())
    }

    #[test]
    fn changes_text_from_places_that_were_before() {
        let text = "été = été;\n🍀 = été;";
        let edits = [
            edit((1, 4), (1, 7), "a"),
            edit((0, 0), (0, 3), "summer"),
            edit((0, 6), (0, 9), "b"),
            edit((9, 0), (9, 0), "\n// end"),
        ];
        assert_eq!(apply(text, &edits), "summer = b;\n🍀 = a;\n// end");
        assert_eq!(apply(text, &[]), text);
        let twice = [edit((0, 0), (0, 0), "1"), edit((0, 0), (0, 0), "2")];
        assert_eq!(apply("x", &twice), "12x");
    }

    #[test]
    fn puts_a_missing_semicolon_where_it_belongs() {
        let found = lsp_types::Diagnostic {
            range: lsp_types::Range::new(Position::new(2, 0), Position::new(2, 1)),
            message: "Expected ';' after expression (fix available)".into(),
            ..Default::default()
        };
        let found = mistakes(&[found], Path::new("/a.c"), "{\n  é = 1\n}\n");
        assert_eq!((found[0].line, found[0].column), (2, 8));
        assert_eq!(found[0].end, Some((2, 9)));
    }

    #[test]
    fn counts_bytes_like_a_compiler() {
        let found = lsp_types::Diagnostic {
            range: lsp_types::Range::new(Position::new(1, 4), Position::new(1, 99)),
            severity: Some(DiagnosticSeverity::WARNING),
            code: Some(NumberOrString::String("-Wunused-variable".into())),
            message: "Unused variable 'x' (fix available)".into(),
            ..Default::default()
        };
        let file = Path::new("/a.c");
        let found = mistakes(&[found], file, "\nété x;\n");
        assert_eq!((found[0].line, found[0].column), (2, 7));
        assert_eq!(found[0].end, Some((2, 9)));
        assert_eq!(found[0].message, "Unused variable 'x'");
        assert_eq!(found[0].severity, Severity::Warning);
        assert_eq!(found[0].option.as_deref(), Some("-Wunused-variable"));
    }
}
