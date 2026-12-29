//! Asks the compiler what a macro becomes, with the options and the unsaved text of its file.

use std::path::{Path, PathBuf};

use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::{self, Language};
use clover_toolchain::macros::{Answer, Question, explain, flags_of};
use clover_words::t;
use gpui_kit::*;
use serde_json::Value;

use super::{Code, Setup, sheet};
use crate::document::Document;
use crate::places;

impl Code {
    /// About the name at the cursor, or what is selected. The place in the answer is one of
    /// the text in the editor.
    pub fn explain_macro(
        &self,
        document: &Entity<Document>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Answer, String>> {
        let question = self.question(document.read(cx), cx);
        cx.background_executor().spawn(async move {
            let (question, moved) = question.ok_or(t("Put the cursor on a name first."))?;
            let mut answer = explain(&question)?;
            let back = |place: usize| place.checked_add_signed(-moved);
            let range = back(answer.range.start).zip(back(answer.range.end));
            let (start, end) = range.ok_or(t("This is outside of the cell."))?;
            answer.range = start..end;
            Ok(answer)
        })
    }

    /// The second answer says how far the text of a cell is moved in its program.
    fn question(&self, document: &Document, cx: &App) -> Option<(Question, isize)> {
        let setup = self.setup.as_ref()?;
        let editor = document.editor_in_use(cx)?.read(cx);
        let mut selected = editor.selected_range();
        let path = &document.path;
        let mut moved = 0;
        let (text, language) = match document.notebook() {
            None => {
                let text = editor.text().to_string();
                let language =
                    language::of_source(path).unwrap_or_else(|| language::of_header(path, &text));
                (text, language)
            }
            Some(view) => {
                let view = view.read(cx);
                let sheet = sheet(path, view, None, cx);
                let line = sheet.reading.line(view.code_cell()?, 0)?;
                let text = sheet.reading.text.clone();
                let lines = text.split_inclusive('\n').take(line as usize);
                moved = lines.map(str::len).sum::<usize>().cast_signed();
                let language = if sheet.is_cpp {
                    Language::Cpp
                } else {
                    Language::C
                };
                (text, language)
            }
        };
        selected.start = selected.start.checked_add_signed(moved)?;
        selected.end = selected.end.checked_add_signed(moved)?;
        let (flags, folder) = flags_for(setup, &setup.compiler, path, language);
        let question = Question {
            compiler: setup.compiler.clone(),
            language,
            flags,
            folder,
            path: path.clone(),
            text,
            selected,
            place: Self::place(setup).join("macros"),
        };
        Some((question, moved))
    }
}

/// The options of a file and the folder where the compiler starts.
pub(super) fn flags_for(
    setup: &Setup,
    compiler: &Compiler,
    path: &Path,
    language: Language,
) -> (Vec<String>, PathBuf) {
    known_flags(setup, path, language).unwrap_or_else(|| {
        let folder = setup.folder.clone().unwrap_or_else(places::home);
        (setup.options.compile_flags(compiler, language), folder)
    })
}

/// How the build tool of the project compiles this file. Nothing compiles a header by
/// itself, so another file of the same language stands for it.
fn known_flags(setup: &Setup, path: &Path, language: Language) -> Option<(Vec<String>, PathBuf)> {
    let file = |entry: &Value| entry["file"].as_str().map(Path::new).map(Path::to_owned);
    let is_it = |entry: &&Value| file(entry).as_deref() == Some(path);
    let is_like_it = |entry: &&Value| {
        language::is_header(path)
            && file(entry).is_some_and(|it| language::of_source(&it) == Some(language))
    };
    let all = &setup.commands;
    let entry = all
        .iter()
        .find(is_it)
        .or_else(|| all.iter().find(is_like_it))?;
    let command = match entry["arguments"].as_array() {
        Some(all) => all
            .iter()
            .filter_map(|it| it.as_str().map(str::to_owned))
            .collect(),
        None => clover_project::arguments::split(entry["command"].as_str()?).ok()?,
    };
    let folder = entry["directory"].as_str()?.into();
    Some((flags_of(&command, &file(entry)?), folder))
}
