//! The files of a folder on this computer in the form in which they are shared, and back.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

use clover_cells::file::{Notebook, is_notebook};
use clover_sync::folder::{is_allowed, is_private};
use clover_words::t;
use clover_workspace::files::{self, is_generated};
use clover_workspace::text;

use crate::files::{Cell, Content, File, Format, new_id};
use crate::{MOST_BYTES, MOST_FILES};

/// The web IDE can't open larger ones.
pub const LARGEST: u64 = 4 * 1024 * 1024;
/// A notebook can have large results, which aren't shared.
const LARGEST_NOTEBOOK: u64 = 64 * 1024 * 1024;

/// Files that often hold passwords or keys. Whoever shares a folder rarely thinks of them.
fn is_secret(name: &str) -> bool {
    let name = name.to_lowercase();
    let ends = [
        ".env",
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".kdbx",
        ".ppk",
        ".gpg",
    ];
    name.starts_with(".env")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("id_ecdsa")
        || name.starts_with("credentials")
        || name.starts_with("secrets.")
        || ends.iter().any(|end| name.ends_with(end))
}

/// The only names with a dot that are about the code itself.
const DOTTED: [&str; 5] = [
    ".clang-format",
    ".clang-tidy",
    ".editorconfig",
    ".gitattributes",
    ".gitignore",
];

/// Whether a part of a path stays on this computer, whoever made it.
fn stays_here(name: &str) -> bool {
    !DOTTED.contains(&name) && (is_private(name) || is_generated(name) || name.starts_with('.'))
        || is_secret(name)
}

/// Whether a file with this path can come from someone else. It can't lead out of the
/// folder, and it is none that would have an effect without anyone opening it.
pub fn is_path(path: &str) -> bool {
    let is_part = |part: &str| is_allowed(part) && !part.starts_with('-') && !stays_here(part);
    path.len() <= 1000 && path.split('/').all(is_part)
}

/// Whether this file says how the program is built, so that a change of it can run code on
/// a computer that only looks at the project.
pub fn is_about_building(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let names = [
        "cmakelists.txt",
        "cmakepresets.json",
        "cmakeuserpresets.json",
        "meson.build",
        "meson.options",
        "meson_options.txt",
        "makefile",
        "gnumakefile",
        "build.ninja",
        "compile_commands.json",
        "compile_flags.txt",
        "clover-project.json",
        ".clangd",
        "tasks.json",
    ];
    let ends = [
        ".cmake",
        ".mk",
        ".mak",
        ".cbp",
        ".workspace",
        ".sln",
        ".slnx",
        ".vcxproj",
        ".props",
        ".targets",
        ".ninja",
    ];
    names.contains(&name.as_str()) || ends.iter().any(|end| name.ends_with(end))
}

#[derive(Debug, Default)]
pub struct Found {
    pub files: BTreeMap<String, File>,
    pub folders: BTreeSet<String>,
    /// What isn't shared, such as large files, links and keys.
    pub left_out: BTreeSet<String>,
}

/// Reads everything that can be shared, or says why it is too much. `ignored` has the paths
/// that Git leaves out.
pub fn read(root: &Path, ignored: &HashSet<String>) -> io::Result<Found> {
    let mut found = Found::default();
    let mut size = 0;
    walk(root, "", ignored, &mut size, &mut found)?;
    Ok(found)
}

fn walk(
    folder: &Path,
    inside: &str,
    ignored: &HashSet<String>,
    size: &mut usize,
    found: &mut Found,
) -> io::Result<()> {
    for entry in files::list(folder)? {
        let path = match inside {
            "" => entry.name.clone(),
            _ => format!("{inside}/{}", entry.name),
        };
        if !is_path(&path) || ignored.contains(&path) || entry.path.is_symlink() {
            found.left_out.insert(path);
        } else if entry.is_folder {
            walk(&entry.path, &path, ignored, size, found)?;
            found.folders.insert(path);
        } else {
            match read_file(&entry.path, &path)? {
                Some(file) => {
                    *size += file.size();
                    found.files.insert(path, file);
                }
                None => {
                    found.left_out.insert(path);
                }
            }
        }
        if found.files.len() > MOST_FILES {
            return Err(io::Error::other(t!(
                "This folder has more than {MOST_FILES} files. That is too much to share.",
                MOST_FILES
            )));
        }
        if *size > MOST_BYTES {
            let megabytes = MOST_BYTES / 1024 / 1024;
            return Err(io::Error::other(t!(
                "This folder has more than {megabytes} MB. That is too much to share.",
                megabytes
            )));
        }
    }
    Ok(())
}

/// `None` for a file that is too large.
pub fn read_file(place: &Path, name: &str) -> io::Result<Option<File>> {
    let length = fs::metadata(place)?.len();
    let most = if is_notebook(Path::new(name)) {
        LARGEST_NOTEBOOK
    } else {
        LARGEST
    };
    if length > most {
        return Ok(None);
    }
    let file = from_bytes(name, &fs::read(place)?);
    Ok((file.size() as u64 <= LARGEST).then_some(file))
}

/// Each cell gets a new id.
pub fn from_bytes(name: &str, bytes: &[u8]) -> File {
    let decoded = text::decode(bytes);
    let format = decoded.as_ref().map(|it| Format::from(&it.format));
    let content = match decoded {
        None => Content::Bytes(bytes.to_vec()),
        Some(text) => from_text(name, text.source),
    };
    File {
        name: name.to_owned(),
        content,
        format: format.unwrap_or_default(),
    }
}

/// The same for the text of an editor. A damaged notebook is only a text.
pub fn from_text(name: &str, source: String) -> Content {
    let notebook = is_notebook(Path::new(name)).then(|| Notebook::read(&source));
    match notebook {
        Some(Ok(notebook)) => Content::Notebook {
            mode: notebook.execution_mode,
            language: notebook.language().map(str::to_owned),
            cells: notebook
                .cells
                .into_iter()
                .map(|cell| Cell {
                    id: new_id(),
                    kind: cell.kind,
                    source: lines(&cell.source),
                })
                .collect(),
        },
        _ => Content::Text(source),
    }
}

/// Editors turn every line ending into `\n`. Cells can come with others.
fn lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Gives cells that were read again the ids that they had: those that are the same first,
/// then those at the same place between them.
pub fn keep_ids(file: &mut File, before: &File) {
    let (Content::Notebook { cells: new, .. }, Content::Notebook { cells: old, .. }) =
        (&mut file.content, &before.content)
    else {
        return;
    };
    let is_same = |a: &Cell, b: &Cell| a.kind == b.kind && a.source == b.source;
    let mut partner: Vec<Option<usize>> = vec![None; new.len()];
    let start = new
        .iter()
        .zip(old)
        .take_while(|(a, b)| is_same(a, b))
        .count();
    let left = new.len().min(old.len()) - start;
    let ends = new.iter().rev().zip(old.iter().rev()).take(left);
    let end = ends.take_while(|(a, b)| is_same(a, b)).count();
    for (at, partner) in partner.iter_mut().enumerate() {
        if at < start {
            *partner = Some(at);
        } else if at >= new.len() - end {
            *partner = Some(at + old.len() - new.len());
        }
    }
    let mut free: Vec<usize> = (start..old.len() - end).collect();
    let middle = start..new.len() - end;
    for at in middle.clone() {
        if let Some(which) = free.iter().position(|&it| is_same(&new[at], &old[it])) {
            partner[at] = Some(free.remove(which));
        }
    }
    // One that someone edited is still at its place.
    if free.len() == middle.clone().filter(|&at| partner[at].is_none()).count() {
        let mut free = free.into_iter();
        for at in middle {
            if partner[at].is_none() {
                partner[at] = free.next().filter(|&it| new[at].kind == old[it].kind);
            }
        }
    }
    for (cell, partner) in new.iter_mut().zip(partner) {
        if let Some(at) = partner {
            cell.id.clone_from(&old[at].id);
        }
    }
}

/// A notebook as its file has it. What `mine` has stays: outputs of cells that are the
/// same, and what a later version wrote there.
pub fn notebook_of(content: &Content, mine: Option<&str>) -> Option<String> {
    let Content::Notebook {
        cells,
        mode,
        language,
    } = content
    else {
        return None;
    };
    let mut notebook = mine
        .and_then(|text| Notebook::read(text).ok())
        .unwrap_or_default();
    let mut left = std::mem::take(&mut notebook.cells);
    notebook.execution_mode = *mode;
    notebook.set_language(language.clone());
    notebook.cells = cells
        .iter()
        .map(|cell| {
            let mut new = clover_cells::file::Cell::new(cell.kind, cell.source.clone());
            let is_same = |it: &clover_cells::file::Cell| {
                it.kind == cell.kind && lines(&it.source) == cell.source
            };
            if let Some(at) = left.iter().position(is_same) {
                new.output = left.remove(at).output;
            }
            new
        })
        .collect();
    Some(notebook.write())
}

/// The bytes for the disk. A file that is there already keeps its line endings and encoding.
pub fn to_bytes(file: &File, mine: Option<&[u8]>) -> Vec<u8> {
    let mine = mine.and_then(text::decode);
    let format = match &mine {
        Some(text) => text.format.clone(),
        None => file.format.into(),
    };
    match &file.content {
        Content::Bytes(bytes) => bytes.clone(),
        Content::Text(source) => text::encode(source, &format),
        notebook => {
            let mine = mine.as_ref().map(|text| text.source.as_str());
            let text = notebook_of(notebook, mine).unwrap_or_default();
            text::encode(&text, &format)
        }
    }
}

/// What happened to the files on the disk since they were shared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Own {
    /// A new file, another text or another name.
    Put(String, File),
    Removed(String),
}

/// Compares the disk with what is shared. `here` has the name that each shared file has on
/// this disk. Files for which `is_busy` is true are between the two at this moment, so
/// they say nothing.
pub fn own_changes(
    found: Found,
    here: &HashMap<String, String>,
    known: &BTreeMap<String, File>,
    is_busy: impl Fn(&str) -> bool,
) -> Vec<Own> {
    let ids: HashMap<&str, &str> = here
        .iter()
        .map(|(id, name)| (name.as_str(), id.as_str()))
        .collect();
    let is_left_out = |name: &str| {
        let mut parts = name.match_indices('/').map(|(at, _)| &name[..at]);
        found.left_out.contains(name) || parts.any(|part| found.left_out.contains(part))
    };
    let mut gone: BTreeMap<&str, &File> = here
        .iter()
        .filter(|(_, name)| {
            !found.files.contains_key(*name) && !is_busy(name) && !is_left_out(name)
        })
        .filter_map(|(id, _)| Some((id.as_str(), known.get(id)?)))
        .collect();
    let mut own = Vec::new();
    for (name, file) in &found.files {
        if is_busy(name) {
            continue;
        }
        let mut file = file.clone();
        let known_as = ids.get(name.as_str()).copied();
        let id = known_as.or_else(|| {
            // Another program gave it a new name. An empty file could be any.
            let is_same = |old: &File| file.size() > 0 && has_same_content(old, &file);
            let from = gone.iter().find(|(_, old)| is_same(old)).map(|(id, _)| *id);
            from.inspect(|id| {
                gone.remove(id);
            })
        });
        let Some(before) = id.and_then(|id| known.get(id)) else {
            own.push(Own::Put(new_id(), file));
            continue;
        };
        keep_ids(&mut file, before);
        // Each computer has line endings of its own.
        file.format = before.format;
        if file != *before {
            own.push(Own::Put(id.unwrap_or_default().to_owned(), file));
        }
    }
    let removed = gone.into_keys().map(|id| Own::Removed(id.to_owned()));
    own.splice(0..0, removed);
    own
}

fn has_same_content(one: &File, other: &File) -> bool {
    let cells = |file: &File| match &file.content {
        Content::Notebook { cells, .. } => Some(
            cells
                .iter()
                .map(|cell| (cell.kind, cell.source.clone()))
                .collect::<Vec<_>>(),
        ),
        _ => None,
    };
    match (cells(one), cells(other)) {
        (Some(one), Some(other)) => one == other,
        _ => one.content == other.content,
    }
}

/// Whether a path stays in the folder on this disk too: a folder in it can be a link to
/// another place.
pub fn stays_inside(root: &Path, name: &str) -> bool {
    let mut place = root.to_owned();
    name.split('/').all(|part| {
        place.push(part);
        !place.is_symlink()
    })
}

/// Another name beside one that is taken, such as "list (2).c".
pub fn free_name(name: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let start = name.rfind('/').map_or(0, |at| at + 1);
    let dot = name[start..].rfind('.').filter(|at| *at > 0);
    let (stem, ending) = name.split_at(dot.map_or(name.len(), |at| start + at));
    (2..)
        .map(|number| format!("{stem} ({number}){ending}"))
        .find(|name| !is_taken(name))
        .expect("there is always another number")
}

#[cfg(test)]
mod tests {
    use super::*;
    use clover_cells::file::Kind;

    #[test]
    fn only_harmless_paths_come_in() {
        for path in [
            "main.c",
            "src/list.h",
            "Makefile",
            ".clang-format",
            "été/ü.cpp",
        ] {
            assert!(is_path(path), "{path}");
        }
        for path in [
            "",
            "/etc/passwd",
            "../a.c",
            "a/../b.c",
            "a//b.c",
            "a\\b.c",
            "C:/a.c",
            ".git/hooks/x",
            "src/.git/config",
            ".clover-desktop/settings.json",
            ".vscode/tasks.json",
            ".env",
            "keys/server.pem",
            "-o.c",
            "con.c",
            "a.c ",
            "build/a.o",
            ".bashrc",
            "a/",
        ] {
            assert!(!is_path(path), "{path}");
        }
        assert!(is_about_building("sub/CMakeLists.txt"));
        assert!(is_about_building("clover-project.json"));
        assert!(!is_about_building("src/make.c"));
    }

    #[test]
    fn a_folder_is_read_without_secrets_and_what_git_ignores() {
        let root = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &[u8]| {
            let place = root.path().join(path);
            fs::create_dir_all(place.parent().unwrap()).unwrap();
            fs::write(place, text).unwrap();
        };
        write("main.c", b"int main() {}\r\n");
        write("src/a.c", b"");
        write("data/x.bin", &[0, 1, 2]);
        write("notes/secret.txt", b"mine");
        write(".env", b"KEY=1");
        write(".git/config", b"");
        write("big.txt", &vec![b'a'; 5 * 1024 * 1024]);
        fs::create_dir(root.path().join("empty")).unwrap();
        let found = read(root.path(), &HashSet::from(["notes/secret.txt".into()])).unwrap();
        let names: Vec<_> = found.files.keys().collect();
        assert_eq!(names, ["data/x.bin", "main.c", "src/a.c"]);
        let main = &found.files["main.c"];
        assert_eq!(main.content, Content::Text("int main() {}\n".into()));
        assert!(main.format.windows_lines);
        assert_eq!(to_bytes(main, None), b"int main() {}\r\n");
        assert_eq!(
            found.files["data/x.bin"].content,
            Content::Bytes(vec![0, 1, 2])
        );
        assert!(found.left_out.contains("big.txt"));
        assert!(found.folders.contains("empty"));
    }

    #[test]
    fn cells_keep_their_ids_and_results() {
        let file = |sources: &[&str]| File {
            name: "a.ccnb".into(),
            format: Format::default(),
            content: Content::Notebook {
                cells: sources
                    .iter()
                    .map(|source| Cell {
                        id: new_id(),
                        kind: Kind::Code,
                        source: (*source).into(),
                    })
                    .collect(),
                mode: Default::default(),
                language: None,
            },
        };
        let ids = |file: &File| match &file.content {
            Content::Notebook { cells, .. } => {
                cells.iter().map(|cell| cell.id.clone()).collect::<Vec<_>>()
            }
            _ => unreachable!(),
        };
        let old = file(&["a", "b", "c", "d"]);
        let before = ids(&old);
        for (now, expected) in [
            (vec!["a", "B", "c", "d"], vec![0, 1, 2, 3]),
            (vec!["a", "c", "d"], vec![0, 2, 3]),
            (vec!["d", "a", "b", "c"], vec![3, 0, 1, 2]),
            (vec!["a", "b", "new", "c", "d"], vec![0, 1, 9, 2, 3]),
        ] {
            let mut new = file(&now);
            keep_ids(&mut new, &old);
            for (id, expected) in ids(&new).iter().zip(expected) {
                assert_eq!(before.iter().position(|it| it == id).unwrap_or(9), expected);
            }
        }

        let mut notebook = Notebook::default();
        notebook.cells[0].source = "one();".into();
        notebook.cells[0].output = Some(clover_cells::file::Output {
            text: "1".into(),
            ..Default::default()
        });
        let mine = notebook.write();
        let new = file(&["zero();", "one();"]);
        let written = String::from_utf8(to_bytes(&new, Some(mine.as_bytes()))).unwrap();
        let read = Notebook::read(&written).unwrap();
        assert_eq!(read.cells[0].output, None);
        assert_eq!(read.cells[1].output, notebook.cells[0].output);
    }

    #[test]
    fn finds_out_what_happened_on_the_disk() {
        let text = |name: &str, source: &str| from_bytes(name, source.as_bytes());
        let known: BTreeMap<String, File> = [
            ("a", text("a.c", "same")),
            ("b", text("b.c", "moves")),
            ("c", text("c.c", "old")),
            ("d", text("d.c", "goes")),
            ("e", text("e.c", "being written")),
            ("f", text("big/f.c", "left out by now")),
        ]
        .map(|(id, file)| (id.to_owned(), file))
        .into();
        let here = known
            .iter()
            .map(|(id, file)| (id.clone(), file.name.clone()))
            .collect();
        let files = [
            ("a.c", "same"),
            ("src/b.c", "moves"),
            ("c.c", "new"),
            ("g.c", "is new"),
        ];
        let found = Found {
            files: files
                .map(|(name, source)| (name.to_owned(), text(name, source)))
                .into(),
            left_out: ["big".to_owned()].into(),
            ..Found::default()
        };
        let mut own = own_changes(found, &here, &known, |name| name == "e.c");
        let Some(Own::Put(_, new)) = own.pop() else {
            panic!("{own:?}");
        };
        assert_eq!(new.name, "src/b.c");
        let Some(Own::Put(id, new)) = own.pop() else {
            panic!("{own:?}");
        };
        assert!(new.name == "g.c" && !known.contains_key(&id));
        assert_eq!(
            own,
            [
                Own::Removed("d".into()),
                Own::Put("c".into(), text("c.c", "new"))
            ]
        );
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let taken = ["src/list.c", "src/list (2).c", ".gitignore", "Makefile"];
        let is_taken = |name: &str| taken.contains(&name);
        assert_eq!(free_name("src/list.c", is_taken), "src/list (3).c");
        assert_eq!(free_name("a.b/Makefile", is_taken), "a.b/Makefile (2)");
        assert_eq!(free_name(".gitignore", is_taken), ".gitignore (2)");
    }

    #[cfg(unix)]
    #[test]
    fn links_lead_out_of_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("src")).unwrap();
        std::os::unix::fs::symlink("/tmp", folder.path().join("out")).unwrap();
        assert!(stays_inside(folder.path(), "src/new/a.c"));
        assert!(!stays_inside(folder.path(), "out/a.c"));
        assert!(!stays_inside(folder.path(), "out"));
    }
}
