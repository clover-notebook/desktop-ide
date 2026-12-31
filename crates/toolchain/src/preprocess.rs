//! The text that the compiler reads in the end, with everything that a file includes.

use std::io;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::compiler::Compiler;
use crate::language::Language;
use crate::options::Options;
use crate::process;

/// Lines such as `# 1 "stdio.h"` say where the next ones come from. Nothing if the compiler
/// can't read the file, or if someone stopped it.
pub fn preprocess(
    compiler: &Compiler,
    options: &Options,
    language: Language,
    file: &Path,
    folder: &Path,
    stop: &AtomicBool,
) -> io::Result<Option<String>> {
    let mut command = compiler.command(language);
    command
        .current_dir(folder)
        .args(options.compile_flags(compiler, language))
        .args(["-w", "-E"])
        .arg(file);
    let finished = process::run(command, stop)?;
    Ok(finished
        .filter(|it| it.status.success())
        .map(|it| it.output))
}
