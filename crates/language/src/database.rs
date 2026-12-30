//! Tells clangd how every file is compiled. It reads that from a list called
//! `compile_commands.json`, which is kept with the app's own files, so nothing is
//! added to the project. What clangd learns about the project stays beside it.

use std::borrow::Cow;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::Options;
use lsp_types::DidChangeConfigurationParams;
use lsp_types::notification::DidChangeConfiguration;
use serde_json::{Value, json};

use crate::server::Server;

const FILE_NAME: &str = "compile_commands.json";

/// Lists are written in the background, where an older one can take longer than a newer
/// one. If it stayed, a rename would miss the files that it doesn't have.
#[derive(Default)]
pub struct Order {
    given: u64,
    written: Arc<Mutex<u64>>,
}

pub struct Turn {
    number: u64,
    written: Arc<Mutex<u64>>,
}

impl Order {
    /// Take it at the moment when the content of the list is decided.
    pub fn turn(&mut self) -> Turn {
        self.given += 1;
        Turn {
            number: self.given,
            written: self.written.clone(),
        }
    }
}

impl Turn {
    /// Does nothing if a newer list was written before.
    pub fn write<T: Default>(self, write: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if *written > self.number {
            return Ok(T::default());
        }
        let done = write()?;
        *written = self.number;
        Ok(done)
    }
}

/// Whether the list was different before. `known` are entries that a build tool made,
/// which knows its files better than we do.
pub fn write(
    place: &Path,
    compiler: &Compiler,
    options: &Options,
    folder: &Path,
    files: &[PathBuf],
    known: &[Value],
) -> io::Result<bool> {
    let names = known.iter().filter_map(|entry| entry["file"].as_str());
    let names: HashSet<&Path> = names.map(Path::new).collect();
    let own = files
        .iter()
        .filter(|file| !names.contains(file.as_path()))
        .filter_map(|file| {
            let language = language::of_source(file)?;
            Some(json!({
                "directory": folder,
                "arguments": command(compiler, options, language, file),
                "file": file,
            }))
        });
    // One after the other, because all entries of a large project need much memory.
    let mut text = String::from("[");
    let known = known.iter().map(|entry| in_linux(entry, compiler));
    for entry in known.chain(own.map(Cow::Owned)) {
        if text.len() > 1 {
            text.push(',');
        }
        text.push_str(&serde_json::to_string(&*entry)?);
    }
    text.push(']');
    let list = place.join(FILE_NAME);
    if std::fs::read_to_string(&list).is_ok_and(|before| before == text) {
        return Ok(false);
    }
    std::fs::create_dir_all(place)?;
    clover_workspace::save::write(&list, text.as_bytes())?;
    Ok(true)
}

/// clangd can't ask a compiler in WSL for its headers, so the commands of a build tool there
/// have to name them.
fn in_linux<'a>(entry: &'a Value, compiler: &Compiler) -> Cow<'a, Value> {
    let file = entry["file"].as_str().unwrap_or_default();
    let language = language::of_source(Path::new(file));
    let command = entry["command"].as_str().and_then(|it| it.split_once(' '));
    let (Some(language), Some((program, rest)), true) = (language, command, compiler.wsl.is_some())
    else {
        return Cow::Borrowed(entry);
    };
    let flags = compiler.flags_for_clang(language).join(" ");
    let mut entry = entry.clone();
    entry["command"] = format!("{program} {flags} {rest}").into();
    Cow::Owned(entry)
}

/// Tells a running clangd how a file is compiled that is on no list, because it isn't
/// on the disk.
pub fn tell(server: &Server, compiler: &Compiler, options: &Options, folder: &Path, file: &Path) {
    if let Some(language) = language::of_source(file) {
        tell_as(server, compiler, options, folder, file, language);
    }
}

/// The same for a header. clangd takes the options of a source file with a similar name,
/// but without one in its language it would go by the oldest standard.
pub fn tell_as(
    server: &Server,
    compiler: &Compiler,
    options: &Options,
    folder: &Path,
    file: &Path,
    language: Language,
) {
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
    command.extend(compiler.flags_for_clang(language));
    command.extend(options.compile_flags(compiler, language));
    if language::of_source(file).is_none() {
        let kind = match language {
            Language::C => "c-header",
            Language::Cpp => "c++-header",
        };
        command.extend(["-x".to_owned(), kind.to_owned()]);
    }
    command.extend(["-c".to_owned(), file.display().to_string()]);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_list_never_replaces_a_newer_one() {
        let mut order = Order::default();
        let mut list = "none";
        let (first, second, third) = (order.turn(), order.turn(), order.turn());
        let mut write = |turn: Turn, text| {
            turn.write(|| {
                list = text;
                Ok(true)
            })
            .unwrap()
        };
        assert!(write(second, "all files"));
        assert!(!write(first, "only the open ones"));
        // One that failed doesn't keep others away.
        assert!(
            third
                .write(|| Err::<bool, _>(io::Error::other("full")))
                .is_err()
        );
        assert_eq!(list, "all files");
    }
}
