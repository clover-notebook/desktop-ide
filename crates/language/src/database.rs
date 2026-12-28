//! Tells clangd how every file is compiled. It reads that from a list called
//! `compile_commands.json`, which is kept with the app's own files, so nothing is
//! added to the project. What clangd learns about the project stays beside it.

use std::io;
use std::path::{Path, PathBuf};

use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::Options;
use lsp_types::DidChangeConfigurationParams;
use lsp_types::notification::DidChangeConfiguration;
use serde_json::{Value, json};

use crate::server::Server;

const FILE_NAME: &str = "compile_commands.json";

/// Whether the list was different before.
pub fn write(
    place: &Path,
    compiler: &Compiler,
    options: &Options,
    folder: &Path,
    files: &[PathBuf],
) -> io::Result<bool> {
    let entries: Vec<Value> = files
        .iter()
        .filter_map(|file| {
            let language = language::of_source(file)?;
            Some(json!({
                "directory": folder,
                "arguments": command(compiler, options, language, file),
                "file": file,
            }))
        })
        .collect();
    let text = serde_json::to_string(&entries)?;
    let list = place.join(FILE_NAME);
    if std::fs::read_to_string(&list).is_ok_and(|before| before == text) {
        return Ok(false);
    }
    std::fs::create_dir_all(place)?;
    clover_workspace::save::write(&list, text.as_bytes())?;
    Ok(true)
}

/// Tells a running clangd how a file is compiled that is on no list, because it isn't
/// on the disk.
pub fn tell(server: &Server, compiler: &Compiler, options: &Options, folder: &Path, file: &Path) {
    let Some(language) = language::of_source(file) else {
        return;
    };
    let change = json!({
        "workingDirectory": folder,
        "compilationCommand": command(compiler, options, language, file),
    });
    let mut changes = serde_json::Map::new();
    changes.insert(file.to_string_lossy().into_owned(), change);
    server.notify::<DidChangeConfiguration>(DidChangeConfigurationParams {
        settings: json!({ "compilationDatabaseChanges": changes }),
    });
}

fn command(compiler: &Compiler, options: &Options, language: Language, file: &Path) -> Vec<String> {
    let mut command = vec![compiler.for_language(language).display().to_string()];
    command.extend(options.compile_flags(compiler, language));
    command.extend(["-c".to_owned(), file.display().to_string()]);
    command
}
