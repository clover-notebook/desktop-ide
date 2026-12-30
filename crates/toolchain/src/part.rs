//! Small parts of our own that are linked into programs, such as what measures them.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::compiler::Compiler;
use crate::language::Language;
use crate::process;

/// Compiles `source`, unless `folder` has it already. The answer is the object file.
pub fn object(
    compiler: &Compiler,
    folder: &Path,
    name: &str,
    source: &str,
    options: &[&str],
) -> Result<PathBuf, String> {
    let object = folder.join(format!("{name}.o"));
    let file = folder.join(format!("{name}.c"));
    if object.is_file() && fs::read_to_string(&file).is_ok_and(|known| known == source) {
        return Ok(object);
    }
    let _ = fs::remove_file(&object);
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    fs::write(&file, source).map_err(|error| error.to_string())?;
    let mut command = compiler.command(Language::C);
    command
        .args(["-std=gnu11", "-O2", "-w"])
        // Clang refuses it for Visual Studio, and Windows needs it nowhere.
        .args(["-fPIC"].iter().filter(|_| !compiler.for_windows))
        .args(options)
        .arg("-c")
        .arg(&file)
        .arg("-o")
        .arg(&object);
    match process::run(command, &AtomicBool::new(false)) {
        Ok(Some(done)) if done.status.success() => Ok(object),
        Ok(done) => {
            let _ = fs::remove_file(&object);
            let errors = done.map_or(String::new(), |done| done.errors);
            let first = errors.lines().find(|line| line.contains("error"));
            Err(first.unwrap_or(&errors).trim().to_owned())
        }
        Err(error) => Err(error.to_string()),
    }
}
