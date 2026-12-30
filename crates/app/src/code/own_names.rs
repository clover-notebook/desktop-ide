//! Puts the names of the project above those of libraries and the language in the list
//! of suggestions. clangd doesn't tell them apart.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use super::lsp_types::{CompletionItem, CompletionItemKind, Documentation};
use clover_map::names::Names;
use clover_toolchain::language::{self, Language};
use clover_workspace::text;

/// More than anyone has beside a file without a project.
const MOST_HEADERS: usize = 50;

/// Nobody writes a longer file by hand. Those that a program made, such as the lists of
/// registers in the Linux kernel, would be most of what there is to read.
const LONGEST: u64 = 1024 * 1024;

/// What a file was like when its names were read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stamp {
    OnDisk(SystemTime, u64),
    InEditor(i32),
}

/// The names that the files of the project declare.
#[derive(Clone, Default)]
pub struct OwnNames {
    known: Arc<Mutex<Known>>,
    /// Counts up when the whole project is read again, so that the reading before stops.
    turn: Arc<AtomicUsize>,
}

#[derive(Default)]
struct Known {
    files: HashMap<PathBuf, File>,
    /// How many files have each name.
    count: HashMap<u64, u32>,
}

struct File {
    stamp: Stamp,
    /// Sorted. Numbers in place of the names, because a large project has millions.
    names: Box<[u64]>,
}

/// Fields and methods are apart from everything else.
fn number(name: &str, is_member: bool) -> u64 {
    let mut hasher = DefaultHasher::new();
    (name, is_member).hash(&mut hasher);
    hasher.finish()
}

impl Known {
    fn set(&mut self, path: &Path, stamp: Stamp, names: &Names) {
        self.remove(path);
        let everywhere = names.everywhere.iter().map(|name| number(name, false));
        let members = names.members.iter().map(|name| number(name, true));
        let mut names: Vec<u64> = everywhere.chain(members).collect();
        names.sort_unstable();
        names.dedup();
        for name in &names {
            *self.count.entry(*name).or_default() += 1;
        }
        let names = names.into();
        self.files.insert(path.to_owned(), File { stamp, names });
    }

    fn remove(&mut self, path: &Path) {
        let Some(file) = self.files.remove(path) else {
            return;
        };
        for name in &file.names {
            if let Some(count) = self.count.get_mut(name) {
                *count -= 1;
                if *count == 0 {
                    self.count.remove(name);
                }
            }
        }
    }

    /// Whether another file than this one has the name.
    fn has(&self, name: &str, is_member: bool, except: &Path) -> bool {
        let name = number(name, is_member);
        let here = self.files.get(except);
        let is_here = here.is_some_and(|file| file.names.binary_search(&name).is_ok());
        self.count.get(&name).copied().unwrap_or(0) > u32::from(is_here)
    }
}

fn read(path: &Path, text: &str) -> Names {
    let language = language::of_source(path).unwrap_or_else(|| language::of_header(path, text));
    Names::for_others(text, language == Language::Cpp)
}

impl OwnNames {
    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn has(&self, path: &Path, stamp: Stamp) -> bool {
        let known = self.known();
        known.files.get(path).is_some_and(|it| it.stamp == stamp)
    }

    fn set(&self, path: &Path, stamp: Stamp, names: Names) {
        self.known().set(path, stamp, &names);
    }

    /// For the text of an editor, which may not be saved.
    pub fn read_text(&self, path: &Path, version: i32, text: &str) {
        self.set(path, Stamp::InEditor(version), read(path, text));
    }

    /// Reads the files of the project that changed and forgets those that don't belong to
    /// it anymore. Takes a while in a large one, and stops when another call begins.
    pub fn read_project(&self, paths: &[PathBuf]) {
        let turn = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        self.keep(paths);
        self.read_while(paths, || self.turn.load(Ordering::Relaxed) == turn);
    }

    /// Reads those of these files that changed.
    pub fn read_files(&self, paths: &[PathBuf]) {
        self.read_while(paths, || true);
    }

    fn read_while(&self, paths: &[PathBuf], goes_on: impl Fn() -> bool) {
        for path in paths {
            if !goes_on() {
                return;
            }
            if language::of_source(path).is_none() && !language::is_header(path) {
                continue;
            }
            let about = std::fs::metadata(path).ok().filter(|it| it.is_file());
            let Some(about) = about.filter(|it| it.len() <= LONGEST) else {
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
            if about.is_none_or(|it| it.len() > LONGEST) {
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

    fn keep(&self, paths: &[PathBuf]) {
        let paths: std::collections::HashSet<_> = paths.iter().collect();
        let mut known = self.known();
        let gone: Vec<_> = known.files.keys().cloned().collect();
        for path in gone.iter().filter(|path| !paths.contains(path)) {
            known.remove(path);
        }
    }

    /// Says for each item whether it is a name of the project, for a cursor at `offset`
    /// of `text`. The others keep their order below them.
    pub fn put_first(&self, items: Vec<CompletionItem>, here: &Here) -> Vec<CompletionItem> {
        let names = Names::read(here.text, here.is_cpp);
        let others = self.known();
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
                return names.members.contains(name) || others.has(name, true, here.path);
            }
            names.has(name, here.offset) || others.has(name, false, here.path)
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
        let names = own.known();
        for name in ["text_length", "text_width"] {
            assert!(names.has(name, false, &main), "{name}");
        }
    }

    #[test]
    fn forgets_names_that_are_gone() {
        let folder = tempfile::tempdir().unwrap();
        let [one, two] = ["one.c", "two.c"].map(|name| folder.path().join(name));
        std::fs::write(&one, "int shared, alone;\nstruct s { int part; };\n").unwrap();
        std::fs::write(&two, "int shared;\n").unwrap();
        let own = OwnNames::default();
        own.read_project(&[one.clone(), two.clone()]);
        let nowhere = Path::new("");
        assert!(own.known().has("alone", false, nowhere));
        assert!(!own.known().has("alone", false, &one));
        assert!(own.known().has("shared", false, &one));
        assert!(own.known().has("part", true, &two) && !own.known().has("part", false, &two));
        // Its text in the editor counts instead of the one on the disk.
        own.read_text(&one, 1, "int other;\n");
        assert!(!own.known().has("alone", false, nowhere));
        assert!(own.known().has("other", false, nowhere));
        own.read_project(std::slice::from_ref(&two));
        assert!(!own.known().has("other", false, nowhere));
        assert!(own.known().has("shared", false, nowhere));
        own.read_project(&[]);
        assert!(own.known().count.is_empty() && own.known().files.is_empty());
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
