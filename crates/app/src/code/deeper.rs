//! What the compiler has to know to look for deeper mistakes in a file.

use std::path::Path;

use clover_toolchain::analysis::{Question, problem_with};
use clover_toolchain::compiler::Compiler;
use clover_toolchain::language;
use clover_words::{msg, t};

use super::Code;
use super::macros::flags_for;

impl Code {
    /// Files of the project are read with its options. `others` are the compilers that
    /// can stand in for the chosen one, because not each can do this. `place` is a folder
    /// that no other question uses at the same time.
    pub fn deeper_question(
        &self,
        path: &Path,
        others: &[Compiler],
        place: usize,
    ) -> Result<Question, &'static str> {
        const NO_COMPILER: &str = msg("There is no compiler yet. Choose one in the settings.");
        let setup = self.setup.as_ref().ok_or(t(NO_COMPILER))?;
        let language = language::of_source(path).ok_or(t("This isn't a source file."))?;
        let mut compiler = &setup.compiler;
        if let Some(problem) = problem_with(compiler, language) {
            let can = |other: &&Compiler| problem_with(other, language).is_none();
            compiler = others.iter().find(can).ok_or(problem)?;
        }
        let (flags, folder) = flags_for(setup, compiler, path, language);
        Ok(Question {
            compiler: compiler.clone(),
            language,
            flags,
            folder,
            path: path.to_owned(),
            place: Self::place(setup).join("deeper").join(place.to_string()),
        })
    }
}
