//! Keeps `#include` lines right when files or folders move.

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use clover_workspace::files::new_path;

/// A file or folder that has another place now.
#[derive(Clone, Debug)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
    /// Where `#include` looks besides the folder of a file, as it was before.
    pub before: Vec<PathBuf>,
    /// The same as it is now.
    pub after: Vec<PathBuf>,
}

impl Move {
    /// The text of a file with the names that the move broke repaired, or `None` if
    /// it is fine as it is. `file` is where it is now.
    pub fn repair(&self, file: &Path, source: &str) -> Option<String> {
        let here = file.parent()?;
        // The folder can have moved with the file, or the file alone.
        let was = new_path(file, &self.to, &self.from).unwrap_or_else(|| file.to_owned());
        let was_in = was.parent()?;
        let mut text = String::new();
        let mut done = 0;
        for name in names(source) {
            let own = source[..name.start].ends_with('"');
            let before = folders(own.then_some(was_in), &self.before);
            let after = folders(own.then_some(here), &self.after);
            let Some(new) = self.new_name(&source[name.clone()], own, here, before, after) else {
                continue;
            };
            text.push_str(&source[done..name.start]);
            text.push_str(&new);
            done = name.end;
        }
        (done > 0).then(|| text + &source[done..])
    }

    fn new_name(
        &self,
        name: &str,
        own: bool,
        here: &Path,
        before: Vec<&Path>,
        after: Vec<&Path>,
    ) -> Option<String> {
        let (index, old) = before
            .iter()
            .map(|folder| tidy(&folder.join(name)))
            .enumerate()
            .find(|(_, path)| self.was_there(path))?;
        let target = new_path(&old, &self.from, &self.to).unwrap_or(old);
        let finds = |name: &str| {
            let mut places = after.iter().map(|folder| tidy(&folder.join(name)));
            places.find(|path| path.is_file()).as_ref() == Some(&target)
        };
        if finds(name) {
            return None;
        }
        // A name that started in a folder for headers still does, if it can.
        let from_folder = after
            .iter()
            .skip(own.into())
            .filter_map(|folder| target.strip_prefix(folder).ok())
            .map(with_slashes)
            .find(|name| finds(name));
        let from_file = || Some(relative(here, &target)?).filter(|name| finds(name));
        if own && index == 0 {
            from_file().or(from_folder)
        } else {
            from_folder.or_else(|| own.then(from_file).flatten())
        }
    }

    /// Whether this path was a file before the move.
    fn was_there(&self, path: &Path) -> bool {
        match new_path(path, &self.from, &self.to) {
            Some(new) => new.is_file(),
            None => !path.starts_with(&self.to) && path.is_file(),
        }
    }
}

/// The names in the `#include` lines of a text.
pub fn included(source: &str) -> impl Iterator<Item = &str> {
    names(source).into_iter().map(|name| &source[name])
}

/// One `#include` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Included {
    /// As it is written, without its quotes.
    pub name: String,
    /// From 0.
    pub line: u32,
    /// Nothing for those of the system and of libraries.
    pub path: Option<PathBuf>,
}

/// Which files of a project include which others.
#[derive(Debug, Default)]
pub struct Graph(BTreeMap<PathBuf, Vec<Included>>);

impl Graph {
    /// `texts` are all files of the project with code. Cells count as files inside of
    /// their notebook, whose name `is_notebook` knows.
    pub fn new(
        texts: &[(PathBuf, String)],
        include_folders: &[PathBuf],
        is_notebook: impl Fn(&Path) -> bool,
    ) -> Self {
        let known: HashSet<&Path> = texts.iter().map(|(path, _)| path.as_path()).collect();
        let find = |file: &Path, name: &str, is_own: bool| {
            let mut here = file.parent();
            if here.is_some_and(&is_notebook) {
                here = here.and_then(Path::parent);
            }
            let places = folders(here.filter(|_| is_own), include_folders);
            let mut places = places.iter().map(|folder| tidy(&folder.join(name)));
            if let Some(path) = places.find(|path| known.contains(path.as_path())) {
                return Some(path);
            }
            // The build can have more folders than we know. One file can't be wrong.
            let end = Path::new(name);
            let mut others = known.iter().filter(|path| path.ends_with(end));
            let only = others.next().filter(|_| others.next().is_none())?;
            Some(only.to_path_buf())
        };
        let read = |(file, source): &(PathBuf, String)| {
            let lines = source.lines().zip(0..);
            let included = lines.filter_map(|(text, line)| {
                let name = name_in(text)?;
                let is_own = text[..name.start].ends_with('"');
                let name = text[name].to_owned();
                let path = find(file, &name, is_own);
                Some(Included { name, line, path })
            });
            (file.clone(), included.collect())
        };
        Self(texts.iter().map(read).collect())
    }

    pub fn of(&self, file: &Path) -> &[Included] {
        self.0.get(file).map_or(&[], Vec::as_slice)
    }

    /// The files that include this one, with the lines from 0.
    pub fn who_includes(&self, file: &Path) -> Vec<(&Path, u32)> {
        let lines = self.0.iter().filter_map(|(other, included)| {
            let mut included = included.iter();
            let found = included.find(|included| included.path.as_deref() == Some(file))?;
            Some((other.as_path(), found.line))
        });
        lines.collect()
    }
}

/// Where a new `#include` line goes: after the others that always count, or at the start,
/// below what keeps a header from being read twice. `None` if the text has this one
/// already. The new text has its line breaks.
pub fn insertion(source: &str, line: &str) -> Option<(usize, String)> {
    let new = included(line).next()?;
    let known = names(source);
    if known.iter().any(|name| &source[name.clone()] == new) {
        return None;
    }
    let ending = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let (guard, conditional) = conditions(source);
    let is_usual = |name: &&Range<usize>| !conditional.iter().any(|it| it.contains(&name.start));
    let Some(last) = known.iter().rfind(is_usual) else {
        let before = if guard > 0 { ending } else { "" };
        let after = match source[guard..].starts_with(ending) {
            true => "",
            false => ending,
        };
        return Some((guard, format!("{before}{line}{ending}{after}")));
    };
    Some(match source[last.end..].find('\n') {
        Some(end) => (last.end + end + 1, format!("{line}{ending}")),
        None => (source.len(), format!("{ending}{line}{ending}")),
    })
}

/// Where the lines end that keep a header from being read twice, and the parts of a text
/// that only count sometimes.
fn conditions(source: &str) -> (usize, Vec<Range<usize>>) {
    let mut directives = Vec::new();
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        if let Some(words) = line.trim_start().strip_prefix('#') {
            directives.push((start, start + line.len(), words.trim()));
        }
        start += line.len();
    }
    let guard = match directives.as_slice() {
        [(_, end, "pragma once"), ..] => Some(*end),
        [(_, _, first), (_, end, second), ..] => {
            let name = first.strip_prefix("ifndef").map(str::trim);
            let defined = second.strip_prefix("define").map(str::trim);
            (name.is_some() && name == defined).then_some(*end)
        }
        _ => None,
    };
    let is_open = guard.is_some() && !directives[0].2.starts_with("pragma");
    let mut open = Vec::new();
    let mut parts = Vec::new();
    for (start, end, words) in directives.into_iter().skip(usize::from(is_open)) {
        if words.starts_with("if") {
            open.push(start);
        } else if words.starts_with("endif")
            && let Some(first) = open.pop()
        {
            parts.push(first..end);
        }
    }
    (guard.unwrap_or(0), parts)
}

fn folders<'a>(own: Option<&'a Path>, others: &'a [PathBuf]) -> Vec<&'a Path> {
    own.into_iter()
        .chain(others.iter().map(PathBuf::as_path))
        .collect()
}

/// Where the names in the `#include` lines are, without their quotes.
fn names(source: &str) -> Vec<Range<usize>> {
    let mut names = Vec::new();
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        if let Some(name) = name_in(line) {
            names.push(start + name.start..start + name.end);
        }
        start += line.len();
    }
    names
}

fn name_in(line: &str) -> Option<Range<usize>> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start();
    let rest = rest.strip_prefix("include")?.trim_start();
    let end = match rest.chars().next()? {
        '"' => '"',
        '<' => '>',
        _ => return None,
    };
    let start = line.len() - rest.len() + 1;
    let length = line[start..].find(end)?;
    Some(start..start + length)
}

/// Takes `.` and `..` out without asking the disk, where the old folders may be
/// gone.
pub(crate) fn tidy(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(tidy.pop()),
            part => tidy.push(part),
        }
    }
    tidy
}

pub(crate) fn with_slashes(path: &Path) -> String {
    let parts = path.components();
    let parts: Vec<_> = parts
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

/// How a file in `folder` names a header after `#include`.
pub fn name_from(folder: &Path, header: &Path, include_folders: &[PathBuf]) -> Option<String> {
    if header.parent() != Some(folder) {
        // The shortest name comes from the folder that is closest to the header.
        let around = include_folders
            .iter()
            .filter_map(|include| header.strip_prefix(include).ok())
            .min_by_key(|rest| rest.components().count());
        if let Some(rest) = around {
            return Some(with_slashes(rest));
        }
    }
    relative(folder, header)
}

/// The way to a file, with `/` and `..`.
pub fn relative(folder: &Path, file: &Path) -> Option<String> {
    let common = folder
        .ancestors()
        .find(|ancestor| file.starts_with(ancestor))?;
    let up = folder.strip_prefix(common).ok()?.components().count();
    let down = with_slashes(file.strip_prefix(common).ok()?);
    let path = "../".repeat(up) + &down;
    Some(path.trim_end_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn knows_which_files_include_each_other() {
        let file = |name: &str, text: &str| (Path::new("/p").join(name), text.to_owned());
        let texts = [
            file(
                "src/main.c",
                "#include <stdio.h>\n#include \"../lib/boat.h\"\n",
            ),
            file("src/boat.c", "\n#include <boat.h>\n#include \"twice.h\"\n"),
            file("lib/boat.h", "#include \"wind.h\"\n"),
            file("lib/wind.h", ""),
            file("a/twice.h", ""),
            file("b/twice.h", ""),
            file("notes.ccnb/cell-1.c", "#include \"lib/wind.h\"\n"),
        ];
        let is_notebook = |path: &Path| path.extension().is_some_and(|end| end == "ccnb");
        let graph = Graph::new(&texts, &[], is_notebook);
        let path = |name: &str| Path::new("/p").join(name);
        let of: Vec<_> = graph
            .of(&path("src/main.c"))
            .iter()
            .map(|it| (it.name.as_str(), it.line, it.path.clone()))
            .collect();
        let expected = [
            ("stdio.h", 0, None),
            ("../lib/boat.h", 1, Some(path("lib/boat.h"))),
        ];
        assert_eq!(of, expected);
        let into = |name: &str| graph.who_includes(&path(name)).len();
        // Two files have this name, and nobody knows which one is meant.
        assert_eq!(
            [into("lib/boat.h"), into("lib/wind.h"), into("a/twice.h")],
            [2, 2, 0]
        );
        let main = path("src/main.c");
        assert_eq!(
            graph.who_includes(&path("lib/boat.h"))[1],
            (main.as_path(), 1)
        );
    }

    #[test]
    fn names_a_header_the_shortest_way() {
        let root = std::env::temp_dir().join("été");
        let folders = [root.join("include"), root.clone()];
        let name = |header: &str| name_from(&root.join("src"), &root.join(header), &folders);
        assert_eq!(name("src/a.h").as_deref(), Some("a.h"));
        assert_eq!(name("include/game/a.h").as_deref(), Some("game/a.h"));
        assert_eq!(name("other/a.h").as_deref(), Some("other/a.h"));
        let without = name_from(&root.join("src"), &root.join("other/a.h"), &[]);
        assert_eq!(without.as_deref(), Some("../other/a.h"));
    }

    struct Project(tempfile::TempDir);

    impl Project {
        fn new(files: &[&str]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            for file in files {
                let path = folder.path().join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "").unwrap();
            }
            Self(folder)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn change(&self, from: &str, to: &str, before: &[&str], after: &[&str]) -> Move {
            let (from, to) = (self.path(from), self.path(to));
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::rename(&from, &to).unwrap();
            let paths = |names: &[&str]| names.iter().map(|name| self.path(name)).collect();
            Move {
                from,
                to,
                before: paths(before),
                after: paths(after),
            }
        }
    }

    #[test]
    fn adds_a_line_after_the_others() {
        let line = "#include \"raylib.h\"";
        let with = |source: &str| {
            let (at, text) = insertion(source, line)?;
            Some(format!("{}{text}{}", &source[..at], &source[at..]))
        };
        assert_eq!(
            with("// A game\n#include <math.h>\n\nint main(void) {}\n").unwrap(),
            "// A game\n#include <math.h>\n#include \"raylib.h\"\n\nint main(void) {}\n"
        );
        assert_eq!(
            with("int a;\n").unwrap(),
            "#include \"raylib.h\"\n\nint a;\n"
        );
        assert_eq!(
            with("#include <a.h>").unwrap(),
            "#include <a.h>\n#include \"raylib.h\"\n"
        );
        assert_eq!(with("#include <raylib.h>\n"), None);
        assert_eq!(
            with("#include <a.h>\r\nint a;\r\n").unwrap(),
            "#include <a.h>\r\n#include \"raylib.h\"\r\nint a;\r\n"
        );
    }

    #[test]
    fn follows_a_header_with_a_new_name() {
        let project = Project::new(&["src/list.h", "src/main.c", "src/deep/a.c"]);
        let change = project.change("src/list.h", "src/chain.h", &[], &[]);
        let source =
            "#include <stdio.h>\r\n#  include \"list.h\" // list.h\r\nchar *a = \"list.h\";\r\n";
        assert_eq!(
            change.repair(&project.path("src/main.c"), source).unwrap(),
            "#include <stdio.h>\r\n#  include \"chain.h\" // list.h\r\nchar *a = \"list.h\";\r\n"
        );
        let deep = change.repair(&project.path("src/deep/a.c"), "#include \"../list.h\"");
        assert_eq!(deep.unwrap(), "#include \"../chain.h\"");
        let other = change.repair(&project.path("src/main.c"), "#include \"none.h\"\n");
        assert_eq!(other, None);
    }

    #[test]
    fn follows_a_source_into_another_folder() {
        let project = Project::new(&["src/stats.h", "tests/run.c", "tests/help.h", "data/x"]);
        let change = project.change("tests", "data/tests", &[], &[]);
        let source = "#include \"../src/stats.h\"\n#include \"help.h\"\n";
        assert_eq!(
            change.repair(&project.path("data/tests/run.c"), source),
            Some("#include \"../../src/stats.h\"\n#include \"help.h\"\n".into())
        );
    }

    #[test]
    fn keeps_names_that_start_in_a_folder_for_headers() {
        let project = Project::new(&["include/app/list.h", "src/main.c"]);
        let folders = ["include"];
        let change = project.change(
            "include/app/list.h",
            "include/data/list.h",
            &folders,
            &folders,
        );
        let repaired = |source: &str| change.repair(&project.path("src/main.c"), source).unwrap();
        assert_eq!(
            repaired("#include <app/list.h>\n"),
            "#include <data/list.h>\n"
        );
        assert_eq!(
            repaired("#include \"app/list.h\"\n"),
            "#include \"data/list.h\"\n"
        );

        // The folder itself has another name, and the compiler looks there now.
        let change = project.change("include", "inc", &["include"], &["inc"]);
        let source = "#include \"data/list.h\"\n";
        assert_eq!(change.repair(&project.path("src/main.c"), source), None);
        // Or it doesn't.
        let change = project.change("inc", "headers", &["inc"], &[]);
        let repaired = change.repair(&project.path("src/main.c"), source);
        assert_eq!(repaired.unwrap(), "#include \"../headers/data/list.h\"\n");
    }

    #[test]
    fn leaves_a_file_that_took_the_old_place_alone() {
        // “b.h” was never what this line meant.
        let project = Project::new(&["a.h", "main.c"]);
        let change = project.change("a.h", "b.h", &[], &[]);
        let source = "#include \"b.h\"\n";
        assert_eq!(change.repair(&project.path("main.c"), source), None);
    }
}
