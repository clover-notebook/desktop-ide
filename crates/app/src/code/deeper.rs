//! What the compiler has to know to look for deeper mistakes in a file.

use std::path::Path;

use clover_toolchain::analysis::{Question, problem_with};
use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::{self, Language};
use clover_words::{msg, t};

use super::macros::flags_for;
use super::{Code, Sheet};
use crate::places;

impl Code {
    /// Files of the project are read with its options. `others` are the compilers that
    /// can stand in for the chosen one, because not each can do this. `place` is a folder
    /// that no other question uses at the same time. For a notebook, `sheet` has its cells.
    pub fn deeper_question(
        &self,
        path: &Path,
        sheet: Option<&Sheet>,
        others: &[Compiler],
        place: usize,
    ) -> Result<Question, &'static str> {
        const NO_COMPILER: &str = msg("There is no compiler yet. Choose one in the settings.");
        let setup = self.setup.as_ref().ok_or(t(NO_COMPILER))?;
        let language = match sheet {
            Some(sheet) if sheet.is_cpp => Language::Cpp,
            Some(_) => Language::C,
            None => language::of_source(path).ok_or(t("This isn't a source file."))?,
        };
        let mut compiler = &setup.compiler;
        if let Some(problem) = problem_with(compiler, language) {
            let can = |other: &&Compiler| problem_with(other, language).is_none();
            compiler = others.iter().find(can).ok_or(problem)?;
        }
        let place = Self::place(setup).join("deeper").join(place.to_string());
        if let Some(sheet) = sheet {
            let folder = setup.folder.clone().unwrap_or_else(places::home);
            let mut options = setup.options.clone();
            clover_build::notebook::set_options(&mut options, path, &folder);
            let name = if sheet.is_cpp { "cells.cpp" } else { "cells.c" };
            return Ok(Question {
                compiler: compiler.clone(),
                language,
                flags: options.compile_flags(compiler, language),
                folder,
                path: place.join(name),
                text: Some(sheet.reading.text.clone()),
                place,
            });
        }
        let (flags, folder) = flags_for(setup, compiler, path, language);
        Ok(Question {
            compiler: compiler.clone(),
            language,
            flags,
            folder,
            path: path.to_owned(),
            text: None,
            place,
        })
    }
}
