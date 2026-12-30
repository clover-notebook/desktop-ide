//! Asks the compiler for the machine code of a file or notebook as it is now.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clover_assembly::{Function, Mistake, Question, ask};
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::Optimization;
use clover_words::t;
use gpui_kit::*;

use super::cells::Sheet;
use super::macros::flags_for;
use super::{Code, sheet};
use crate::document::Document;

/// All questions write to the same files, so there is one at a time.
static TURN: Mutex<()> = Mutex::new(());

/// Stops the compiler when nobody waits for its answer anymore.
pub struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub struct Assembled {
    pub functions: Vec<Function>,
    file: PathBuf,
    sheet: Option<Sheet>,
}

impl Assembled {
    /// The file or cell and its line, counted from 0, for a line of what was compiled.
    pub fn place(&self, line: u32) -> Option<(PathBuf, u32)> {
        let line = line.checked_sub(1)?;
        match &self.sheet {
            None => Some((self.file.clone(), line)),
            Some(sheet) => {
                let (cell, line) = sheet.reading.cell(line)?;
                Some((sheet.path(cell), line))
            }
        }
    }
}

impl Code {
    /// The answer is `None` when it was stopped.
    pub fn assembly(
        &self,
        document: &Document,
        speed: Option<Optimization>,
        cx: &App,
    ) -> (Stop, Task<Result<Option<Assembled>, String>>) {
        let stop = Arc::new(AtomicBool::new(false));
        let Some(setup) = &self.setup else {
            let why = t("There is no compiler yet.").to_owned();
            return (Stop(stop), Task::ready(Err(why)));
        };
        let file = document.path.clone();
        let sheet = document
            .notebook()
            .map(|view| sheet(&file, view.read(cx), None, cx));
        let (text, language) = match &sheet {
            Some(sheet) if sheet.is_cpp => (sheet.reading.text.clone(), Language::Cpp),
            Some(sheet) => (sheet.reading.text.clone(), Language::C),
            None => {
                let text = document.source(cx);
                let language = language_of(&file, &text);
                (text, language)
            }
        };
        let (flags, folder) = flags_for(setup, &setup.compiler, &file, language);
        let question = Question {
            compiler: setup.compiler.clone(),
            language,
            flags,
            folder,
            path: file.clone(),
            text,
            speed,
            place: Self::place(setup).join("assembly"),
        };
        let stopped = stop.clone();
        let answer = cx.background_executor().spawn(async move {
            let _turn = TURN.lock().unwrap_or_else(|broken| broken.into_inner());
            if stopped.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let functions = match ask(&question, &stopped) {
                Ok(functions) => functions,
                Err(mistake) => return Err(in_words(mistake, &file, sheet.as_ref())),
            };
            Ok(functions.map(|functions| Assembled {
                functions,
                file,
                sheet,
            }))
        });
        (Stop(stop), answer)
    }
}

/// The line of a notebook is one of its program, which nobody sees.
fn in_words(mistake: Mistake, file: &Path, sheet: Option<&Sheet>) -> String {
    let Mistake { line, words } = mistake;
    let Some(line) = line else { return words };
    if let Some(sheet) = sheet {
        return match sheet.reading.cell(line.saturating_sub(1)) {
            Some((cell, line)) => t!(
                "Cell {cell} has a mistake in line {line}: {words}",
                cell = cell + 1,
                line = line + 1,
                words
            ),
            None => words,
        };
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    t!(
        "{name} has a mistake in line {line}: {words}",
        name,
        line,
        words
    )
}

fn language_of(path: &Path, text: &str) -> Language {
    language::of_source(path).unwrap_or_else(|| language::of_header(path, text))
}
