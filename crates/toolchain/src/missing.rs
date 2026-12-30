//! Names that a program uses and nobody defines. Only linkers notice them, and they
//! know compiled files. This finds the line that someone wrote.

use std::fs;
use std::path::{Path, PathBuf};

use crate::diagnostics::{Diagnostic, only_name, undefined, undefined_names};
use crate::paths::joined;

/// One mistake for each name that the linker didn't find, at the place that uses it.
/// `folder` is where the linker ran, and `sources` are the files of the program, as far
/// as they are known.
pub fn explain(errors: &str, folder: &Path, sources: &[&Path]) -> Vec<Diagnostic> {
    let names = undefined_names(errors);
    let found = names.iter().map(|name| {
        let mut problem = Diagnostic::about_program(undefined(name));
        let bare = name.split('(').next().unwrap_or(name);
        let word = bare.rsplit("::").next().unwrap_or(bare);
        let place = told(errors, name, folder)
            .and_then(|(file, line)| {
                let text = read(&file)?;
                let content = text.lines().nth(line as usize - 1)?;
                // A macro may hide the name.
                let column = find(content, word).unwrap_or(0);
                Some((file, line, column))
            })
            .or_else(|| {
                let mut sources = sources.iter();
                sources.find_map(|file| {
                    let text = read(file)?;
                    let (line, column) = first_use(&text, word)?;
                    let (written, line) = written_in(&text, line);
                    let file = written.map_or(file.to_path_buf(), |name| joined(folder, name));
                    Some((file, line, column))
                })
            });
        if let Some((file, line, column)) = place {
            problem.file = file;
            problem.line = line;
            problem.column = column as u32 + 1;
            problem.end = Some((line, (column + word.len()) as u32 + 1));
        }
        problem
    });
    found.collect()
}

fn read(file: &Path) -> Option<String> {
    let bytes = fs::read(file).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Where the linker says that a name is used. It knows the line only if the program was
/// compiled for a debugger.
fn told(errors: &str, name: &str, folder: &Path) -> Option<(PathBuf, u32)> {
    let mut lines = errors.lines();
    while let Some(line) = lines.next() {
        if let Some((place, rest)) = line.split_once(": undefined reference to ") {
            // `/usr/bin/ld: /a b/main.c:4:(.text+0x5)`, on Windows also `main.o:main.c:4`
            if rest.trim_matches(['`', '\'', '"', ' ']) != name {
                continue;
            }
            let place = place.rsplit_once(":(").map_or(place, |(place, _)| place);
            let place = place.rsplit_once(": ").map_or(place, |(_, place)| place);
            let place = place.rsplit_once(".o:").map_or(place, |(_, place)| place);
            if let Some(found) = file_and_line(place, folder) {
                return Some(found);
            }
        } else if let Some((_, rest)) = line.split_once("undefined symbol: ") {
            if only_name(rest.trim()) != name {
                continue;
            }
            // `>>> referenced by main.c:4 (/a b/main.c:4)`
            let uses = lines.clone().take_while(|line| line.starts_with(">>> "));
            let mut uses = uses.filter_map(|line| line.split_once("referenced by "));
            let found = uses.find_map(|(_, place)| {
                let whole = place.strip_suffix(')').and_then(|it| it.split_once(" ("));
                file_and_line(whole.map_or(place, |(_, whole)| whole), folder)
            });
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

fn file_and_line(place: &str, folder: &Path) -> Option<(PathBuf, u32)> {
    let (file, line) = place.trim().rsplit_once(':')?;
    let line = line.parse().ok().filter(|line| *line > 0)?;
    let file = joined(folder, file);
    file.is_file().then_some((file, line))
}

/// Where this word stands in a line, counted in bytes.
fn find(line: &str, word: &str) -> Option<usize> {
    let is_part = |char: char| char.is_alphanumeric() || char == '_';
    let mut all = line.match_indices(word);
    let found = all.find(|(at, _)| {
        !line[..*at].ends_with(is_part) && !line[at + word.len()..].starts_with(is_part)
    });
    found.map(|(at, _)| at)
}

/// The first line that uses a name. One inside of a function says more than the one that
/// declares it.
fn first_use(text: &str, word: &str) -> Option<(u32, usize)> {
    // For each open bracket, whether it holds code.
    let mut open: Vec<bool> = Vec::new();
    // What stands before the next bracket.
    let mut before = String::new();
    let mut declared = None;
    for (line, number) in text.lines().zip(1..) {
        let column = find(line, word);
        let is_comment = line.trim_start().starts_with(['*', '/']);
        for (at, char) in line.char_indices() {
            if column == Some(at) && !is_comment && open.contains(&true) {
                return Some((number, at));
            }
            match char {
                '{' => {
                    open.push(is_code(&before));
                    before.clear();
                }
                '}' => {
                    open.pop();
                    before.clear();
                }
                ';' => before.clear(),
                _ => before.push(char),
            }
        }
        before.push(' ');
        declared = declared.or(column.map(|column| (number, column)));
    }
    declared
}

/// Whether a bracket after these words holds code, or a list with names. What is in a
/// namespace or a class is only declared there.
fn is_code(before: &str) -> bool {
    let holds = ["namespace", "extern", "class", "struct", "union"];
    let mut words = before.split(|char: char| !(char.is_alphanumeric() || char == '_'));
    before.contains(['(', '=']) || !words.any(|word| holds.contains(&word))
}

/// Where a line comes from, if `#line` says that before it, as in the program that is
/// made of the cells of a notebook.
fn written_in(text: &str, line: u32) -> (Option<&str>, u32) {
    let mut from = (None, line);
    for (content, number) in text.lines().zip(1..line) {
        let Some(rest) = content.strip_prefix("#line ") else {
            continue;
        };
        let (first, name) = rest.split_once(' ').unwrap_or((rest, ""));
        if let Ok(first) = first.parse::<u32>() {
            let name = name.trim().trim_matches('"');
            let name = if name.is_empty() { from.0 } else { Some(name) };
            from = (name, first + line - number - 1);
        }
    }
    from
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "int area(int);\n\n// area\nint main(void) {\n    int areas = 1;\n    return area(areas);\n}\n";

    #[test]
    fn finds_the_first_use() {
        assert_eq!(first_use(TEXT, "area"), Some((6, 11)));
        assert_eq!(first_use("int (*it)(int) = area;\n", "area"), Some((1, 17)));
        assert_eq!(first_use(TEXT, "size"), None);
        assert_eq!(first_use("int f() { return g(); }", "g"), Some((1, 17)));
        // A namespace and a class only declare it.
        let inside = "namespace shape { int area(int); }\nstruct Kind\n{\n    int area(int);\n};\nint main()\n{\n    return shape::area(2);\n}\n";
        assert_eq!(first_use(inside, "area"), Some((8, 18)));
    }

    #[test]
    fn follows_the_cells_of_a_notebook() {
        let text = "int late(void);\nint main(void) {\n#line 1 \"a.ccnb/cell-2.c\"\nint x;\nlate();\n#line 9 \"b\"\n}\n";
        let (line, _) = first_use(text, "late").unwrap();
        assert_eq!(written_in(text, line), (Some("a.ccnb/cell-2.c"), 2));
        assert_eq!(written_in(text, 1), (None, 1));
    }

    #[test]
    fn believes_the_linker() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("a é");
        fs::create_dir(&folder).unwrap();
        let file = folder.join("main.c");
        fs::write(&file, TEXT).unwrap();
        let whole = file.display();
        let gnu = format!(
            "/usr/bin/ld: main.o: in function `main':\n{whole}:6:(.text+0x5): undefined reference to `area'"
        );
        let second = format!("/usr/bin/ld: {whole}:6:(.text+0x5): undefined reference to `area'");
        let windows = "C:/gcc/bin/ld.exe: main.o:main.c:6: undefined reference to `area'";
        let lld = format!(
            "ld.lld: error: undefined symbol: other\n>>> referenced by b.c:1 (/b.c:1)\n\n\
             ld.lld: error: undefined symbol: area\n>>> referenced by main.c:6 ({whole}:6)\n>>>  m.o:(main)"
        );
        for errors in [&gnu, &second, windows, &lld] {
            let found = explain(errors, &folder, &[]);
            let found = found.last().unwrap();
            assert_eq!((found.line, found.column), (6, 12), "{errors}");
            assert_eq!(found.file, file);
        }
        // Without a line, the file is looked through.
        let bare = "main.c:(.text+0x5): undefined reference to `area'";
        let found = explain(bare, &folder, &[&file]);
        assert_eq!((found[0].line, found[0].end), (6, Some((6, 16))));
        assert_eq!(explain(bare, &folder, &[])[0].line, 0);
    }
}
