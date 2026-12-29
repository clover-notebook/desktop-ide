//! Puts the names of the project above those of libraries and the language in the list
//! of suggestions. clangd doesn't tell them apart.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use super::lsp_types::{CompletionItem, CompletionItemKind, Documentation};
use clover_map::names::Names;
use clover_toolchain::language::{self, Language};
use clover_workspace::text;

use super::LARGEST;

/// More than anyone has beside a file without a project.
const MOST_HEADERS: usize = 50;

/// What a file was like when its names were read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stamp {
    OnDisk(SystemTime, u64),
    InEditor(i32),
}

/// The names that the files of the project declare.
#[derive(Clone, Default)]
pub struct OwnNames(Arc<Mutex<HashMap<PathBuf, (Stamp, Arc<Names>)>>>);

fn read(path: &Path, text: &str) -> Names {
    let language = language::of_source(path).unwrap_or_else(|| language::of_header(path, text));
    Names::read(text, language == Language::Cpp)
}

impl OwnNames {
    fn known(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, (Stamp, Arc<Names>)>> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn has(&self, path: &Path, stamp: Stamp) -> bool {
        let known = self.known();
        known.get(path).is_some_and(|(known, _)| *known == stamp)
    }

    fn set(&self, path: &Path, stamp: Stamp, names: Names) {
        let entry = (stamp, Arc::new(names));
        self.known().insert(path.to_owned(), entry);
    }

    /// For the text of an editor, which may not be saved.
    pub fn read_text(&self, path: &Path, version: i32, text: &str) {
        self.set(path, Stamp::InEditor(version), read(path, text));
    }

    /// Reads the files that changed. Takes a while in a large project.
    pub fn read_files(&self, paths: &[PathBuf]) {
        for path in paths {
            if language::of_source(path).is_none() && !language::is_header(path) {
                continue;
            }
            let about = std::fs::metadata(path).ok().filter(|it| it.is_file());
            let Some(about) = about.filter(|it| it.len() <= LARGEST as u64) else {
                self.known().remove(path);
                continue;
            };
            let time = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let stamp = Stamp::OnDisk(time, about.len());
            if self.has(path, stamp) {
                continue;
            }
            let bytes = std::fs::read(path).ok();
            if let Some(text) = bytes.and_then(|bytes| text::decode(&bytes)) {
                self.set(path, stamp, read(path, &text.source));
            }
        }
    }

    /// Reads the headers beside a file that belongs to no open folder, and those that they
    /// include.
    pub fn read_headers(&self, path: &Path, text: &str) {
        let mut found = headers_beside(path, text);
        let mut next = 0;
        while let Some(header) = found.get(next).cloned().filter(|_| next < MOST_HEADERS) {
            next += 1;
            let about = std::fs::metadata(&header).ok();
            if about.is_none_or(|it| it.len() > LARGEST as u64) {
                continue;
            }
            let bytes = std::fs::read(&header).unwrap_or_default();
            if let Some(text) = text::decode(&bytes) {
                for more in headers_beside(&header, &text.source) {
                    if more != path && !found.contains(&more) {
                        found.push(more);
                    }
                }
            }
        }
        self.read_files(&found);
    }

    /// Forgets files that don't belong to the project anymore.
    pub fn keep(&self, paths: &[PathBuf]) {
        let paths: std::collections::HashSet<_> = paths.iter().collect();
        self.known().retain(|path, _| paths.contains(path));
    }

    fn all(&self, except: &Path) -> Vec<Arc<Names>> {
        let known = self.known();
        let others = known.iter().filter(|(path, _)| *path != except);
        others.map(|(_, (_, names))| names.clone()).collect()
    }

    /// Says for each item whether it is a name of the project, for a cursor at `offset`
    /// of `text`. The others keep their order below them.
    pub fn put_first(&self, items: Vec<CompletionItem>, here: &Here) -> Vec<CompletionItem> {
        let names = Names::read(here.text, here.is_cpp);
        let others = self.all(here.path);
        let is_own = |item: &CompletionItem| {
            let name = name_of(item);
            if !begins(name, here.typed) || is_from_library(item) {
                return false;
            }
            let is_member = matches!(
                item.kind,
                Some(CompletionItemKind::FIELD | CompletionItemKind::METHOD)
            );
            if is_member {
                let mut all = others.iter().map(|it| &**it).chain([&names]);
                return all.any(|names| names.members.contains(name));
            }
            names.has(name, here.offset) || others.iter().any(|it| it.everywhere.contains(name))
        };
        let (mut own, rest): (Vec<_>, Vec<_>) = items.into_iter().partition(is_own);
        for item in &mut own {
            item.data = Some(serde_json::json!({ gpui_kit::component::input::OWN: true }));
        }
        own.extend(rest);
        own
    }
}

/// The files that a text includes with quotes and that are there.
fn headers_beside(path: &Path, text: &str) -> Vec<PathBuf> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let names = text.lines().filter_map(|line| {
        let rest = line.trim_start().strip_prefix('#')?.trim_start();
        let rest = rest.strip_prefix("include")?.trim_start();
        Some(rest.strip_prefix('"')?.split_once('"')?.0)
    });
    let paths = names.map(|name| folder.join(name));
    paths.filter(|path| path.is_file()).collect()
}

/// Where someone types.
pub struct Here<'a> {
    pub path: &'a Path,
    pub text: &'a str,
    pub is_cpp: bool,
    pub offset: usize,
    pub typed: &'a str,
}

/// `add` of `add(int left, int right)`.
fn name_of(item: &CompletionItem) -> &str {
    let name = item.filter_text.as_deref().unwrap_or(&item.label);
    let name = name.trim();
    let end = name.find(|char: char| !char.is_alphanumeric() && char != '_');
    &name[..end.unwrap_or(name.len())]
}

/// Whether this is the whole name.
pub fn is(item: &CompletionItem, name: &str) -> bool {
    name_of(item) == name
}

/// Whether the name, or a word in it, starts with what was typed: `my_print` and
/// `myPrint` for `pri`, but not `sprint`.
fn begins(name: &str, typed: &str) -> bool {
    if typed.is_empty() {
        return true;
    }
    let mut before = '_';
    name.char_indices().any(|(at, char)| {
        let is_start = before == '_' || (char.is_uppercase() && !before.is_uppercase());
        before = char;
        let mut rest = name[at..].chars().flat_map(char::to_lowercase);
        is_start
            && typed
                .chars()
                .flat_map(char::to_lowercase)
                .all(|char| rest.next() == Some(char))
    })
}

/// clangd names the header of some, such as `From <stdio.h>`.
fn is_from_library(item: &CompletionItem) -> bool {
    let words = match &item.documentation {
        Some(Documentation::String(words)) => words,
        Some(Documentation::MarkupContent(words)) => &words.value,
        None => return false,
    };
    words
        .lines()
        .next()
        .is_some_and(|line| line.starts_with("From") && line.contains('<'))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn item(label: &str, kind: CompletionItemKind) -> CompletionItem {
        CompletionItem {
            label: label.into(),
            kind: Some(kind),
            ..Default::default()
        }
    }

    #[test]
    fn names_of_the_project_come_first() {
        let own = OwnNames::default();
        own.read_text(
            Path::new("words.h"),
            1,
            "int text_length(const char *text);\n",
        );
        // Its own local variables mean nothing elsewhere.
        own.read_text(
            Path::new("words.c"),
            1,
            "int f(void) { int tmpfile; return 0; }\n",
        );
        let text =
            "typedef struct hey { int a; } t_hey;\nint main() {\n    t_hey test;\n    t\n}\n";
        let here = Here {
            path: Path::new("main.c"),
            text,
            is_cpp: false,
            offset: text.find("    t\n").unwrap() + 5,
            typed: "t",
        };
        let variable = CompletionItemKind::VARIABLE;
        let items = vec![
            item("TMP_MAX", variable),
            item("tmpfile", CompletionItemKind::FUNCTION),
            item("test", variable),
            item(
                "text_length(const char *text)",
                CompletionItemKind::FUNCTION,
            ),
            item("typedef", CompletionItemKind::KEYWORD),
            item("t_hey", CompletionItemKind::CLASS),
        ];
        let sorted = own.put_first(items, &here);
        let names: Vec<_> = sorted.iter().map(name_of).collect();
        assert_eq!(
            names,
            [
                "test",
                "text_length",
                "t_hey",
                "TMP_MAX",
                "tmpfile",
                "typedef"
            ]
        );
        assert_eq!(sorted.iter().filter(|item| item.data.is_some()).count(), 3);
    }

    #[test]
    fn finds_the_headers_of_a_file_without_a_project() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = folder.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        write(
            "words.h",
            "#include \"more.h\"\nint text_length(const char *);\n",
        );
        write("more.h", "# include \"words.h\"\nint text_width(void);\n");
        let main = write("main.c", "");
        let own = OwnNames::default();
        own.read_headers(&main, "#include <stdio.h>\n#include \"words.h\"\n");
        let names = own.all(&main);
        for name in ["text_length", "text_width"] {
            assert!(
                names.iter().any(|it| it.everywhere.contains(name)),
                "{name}"
            );
        }
    }

    #[test]
    fn a_word_in_the_name_has_to_start_like_what_was_typed() {
        for name in ["print", "my_print", "myPrint", "Print_all"] {
            assert!(begins(name, "pri"), "{name}");
        }
        for name in ["sprint", "p_r_i", "FPRINT"] {
            assert!(!begins(name, "pri"), "{name}");
        }
    }
}
