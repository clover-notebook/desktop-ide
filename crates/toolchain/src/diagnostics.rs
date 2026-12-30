//! Reads the messages of Clang, GCC, Visual Studio and their linkers.

use clover_words::t;
use std::path::{Path, PathBuf};

use crate::paths::joined;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    /// Empty when the message is about the whole program.
    pub file: PathBuf,
    /// Counted from 1, as compilers do. The column counts bytes.
    pub line: u32,
    pub column: u32,
    /// The place just after what the message is about, if it is known.
    pub end: Option<(u32, u32)>,
    pub message: String,
    /// The option that turns a warning on, such as `-Wunused-variable`.
    pub option: Option<String>,
    pub notes: Vec<Diagnostic>,
}

impl Diagnostic {
    pub fn about_program(message: String) -> Self {
        Self {
            severity: Severity::Error,
            file: PathBuf::new(),
            line: 0,
            column: 0,
            end: None,
            message,
            option: None,
            notes: Vec::new(),
        }
    }
}

/// `folder` is where the compiler ran, because it can name files from there.
pub fn read(text: &str, folder: &Path) -> Vec<Diagnostic> {
    let mut found: Vec<Diagnostic> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        let read = read_line(line, folder).or_else(|| read_visual_studio(line, folder));
        let Some(diagnostic) = read else {
            continue;
        };
        match (diagnostic.severity, found.last_mut()) {
            (Severity::Note, Some(last)) => last.notes.push(diagnostic),
            _ => found.push(diagnostic),
        }
    }
    unique(found)
}

/// A header gives the same warning for each file that includes it.
pub fn unique(diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut kept: Vec<Diagnostic> = Vec::new();
    for diagnostic in diagnostics {
        if !kept.contains(&diagnostic) {
            kept.push(diagnostic);
        }
    }
    kept
}

fn read_line(line: &str, folder: &Path) -> Option<Diagnostic> {
    const KINDS: [(&str, Severity); 4] = [
        (": fatal error: ", Severity::Error),
        (": error: ", Severity::Error),
        (": warning: ", Severity::Warning),
        (": note: ", Severity::Note),
    ];
    // The first one in the line, since a message can quote another.
    let (at, kind, severity) = KINDS
        .iter()
        .filter_map(|(kind, severity)| Some((line.find(kind)?, *kind, *severity)))
        .min_by_key(|(at, ..)| *at)?;
    let (place, message) = (&line[..at], &line[at + kind.len()..]);

    // "main.c:3:5:{3:5-3:8}{3:10-3:12}" has the ranges that Clang underlines.
    let (place, ranges) = place.split_once(":{").unwrap_or((place, ""));
    let (rest, column) = place.rsplit_once(':')?;
    let (file, line_number) = rest.rsplit_once(':')?;
    let (line_number, column) = (line_number.parse().ok()?, column.parse().ok()?);
    let end = ranges.split(['{', '}']).find_map(|range| {
        let (start, end) = range.split_once('-')?;
        (pair(start)? == (line_number, column))
            .then(|| pair(end))
            .flatten()
    });

    let (message, option) = match message.rsplit_once(" [-W") {
        Some((message, option)) if option.ends_with(']') => {
            // GCC and Clang write "-Werror,-Wname" if warnings count as errors.
            let name = option
                .trim_end_matches(']')
                .rsplit("-W")
                .next()
                .unwrap_or_default();
            (message, Some(format!("-W{name}")))
        }
        _ => (message, None),
    };
    Some(Diagnostic {
        severity,
        file: joined(folder, file),
        line: line_number,
        column,
        end,
        message: message.to_owned(),
        option,
        notes: Vec::new(),
    })
}

/// `C:\a b\main.c(3,5): error C2065: 'y': undeclared identifier`. The column is only there
/// when a project asks for it.
fn read_visual_studio(line: &str, folder: &Path) -> Option<Diagnostic> {
    // Ninja and older versions leave a space before the first colon.
    let (place, rest) = line.split_once("): ").or_else(|| line.split_once(") : "))?;
    let (file, place) = place.rsplit_once('(')?;
    let (row, column) = place.split_once(',').unwrap_or((place, "1"));
    let (row, column) = (row.parse().ok()?, column.parse().ok()?);
    let (kind, message) = rest.split_once(": ")?;
    let mut words = kind.split_whitespace().rev().peekable();
    let is_code = |word: &str| {
        let number = word.trim_start_matches(|it: char| it.is_ascii_uppercase());
        number.len() < word.len() && number.parse::<u32>().is_ok()
    };
    let code = words.next_if(|word| is_code(word));
    let severity = match words.next()? {
        "error" => Severity::Error,
        "warning" => Severity::Warning,
        "note" => Severity::Note,
        _ => return None,
    };
    Some(Diagnostic {
        severity,
        file: joined(folder, file.trim_start()),
        line: row,
        column,
        end: None,
        message: message.to_owned(),
        option: code
            .filter(|_| severity == Severity::Warning)
            .map(str::to_owned),
        notes: Vec::new(),
    })
}

fn pair(text: &str) -> Option<(u32, u32)> {
    let (line, column) = text.split_once(':')?;
    Some((line.parse().ok()?, column.parse().ok()?))
}

/// The names that a linker didn't find, as it writes them.
pub fn undefined_names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in text.lines() {
        let name = if let Some((_, rest)) = line.split_once("undefined reference to ") {
            rest.trim_matches(['`', '\'', '"', ' '])
        } else if let Some((_, rest)) = line.split_once("undefined symbol: ") {
            only_name(rest.trim())
        } else if let Some((_, rest)) = line.split_once("unresolved external symbol ") {
            // `"int __cdecl area(int)" (?area@@YAHH@Z) referenced in function main`
            let name = match rest.strip_prefix('"') {
                Some(rest) => rest.split('"').next(),
                None => rest.split(" referenced in ").next(),
            };
            only_name(name.unwrap_or(rest))
        } else if let Some((name, _)) = line.split_once(", referenced from:") {
            // The linker of macOS: `  "_area", referenced from:`
            let name = name.trim().trim_matches('"');
            name.strip_prefix('_').unwrap_or(name)
        } else {
            continue;
        };
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    names
}

/// `area(int)` of `int __cdecl area(int)`, as linkers write it for Visual Studio.
pub(crate) fn only_name(name: &str) -> &str {
    let before = [" __cdecl ", " __thiscall ", " __stdcall ", " __vectorcall "];
    // It comes from a library of the system.
    let name = name.strip_prefix("__declspec(dllimport) ").unwrap_or(name);
    let rest = before.iter().find_map(|word| name.split_once(word));
    rest.map_or(name, |(_, rest)| rest)
}

/// What to say about a name that a linker didn't find.
pub fn undefined(name: &str) -> String {
    let bare = name.split('(').next().unwrap_or(name);
    t!(
        "\"{bare}\" is used, but no file of this project defines it.",
        bare
    )
}

/// Whether a message is one of these, in any language.
pub fn is_undefined(message: &str) -> bool {
    let example = undefined("\u{1}");
    let (start, end) = example.split_once('\u{1}').unwrap_or_default();
    !end.is_empty() && message.starts_with(start) && message.ends_with(end)
}

/// Some systems have the checks of a compiler in a package of their own.
pub fn missing_checks(errors: &str) -> Option<String> {
    let lower = errors.to_lowercase();
    if lower.contains("libclang_rt.profile") || lower.contains("lgcov") {
        let words = t("This compiler came without what it needs to count which lines run.");
        return Some(match cfg!(target_os = "linux") {
            true => t!(
                "{words} On Ubuntu and Debian that is in the package libclang-rt-dev.",
                words
            ),
            false => t!("{words} Choose another compiler in the settings.", words),
        });
    }
    let names = ["libclang_rt", "lasan", "lubsan", "ltsan"];
    names.iter().any(|name| lower.contains(name)).then(|| {
        t(
            "This compiler came without its checks. Turn off \"Run with checks\" or choose \
         another compiler in the settings.",
        )
        .to_owned()
    })
}

/// GCC 11 to 13.2 for Windows has this function twice in C++23, once in its headers
/// and once in its library, and then refuses programs that are right. It only counts
/// if nothing else is defined twice or missing.
pub fn is_mistake_of_gcc(errors: &str) -> bool {
    let mut reasons = errors
        .lines()
        .filter(|line| line.contains(": ") && !line.contains("ld returned"))
        .peekable();
    reasons.peek().is_some()
        && reasons.all(|line| {
            line.contains("libstdc++")
                && line.contains("multiple definition of `std::type_info::operator==(")
        })
}

/// Why a linker stopped, if that isn't about a name that nobody defines.
pub fn link_problem(errors: &str) -> Option<String> {
    let lower = errors.to_lowercase();
    if lower.contains("permission denied") || lower.contains("text file busy") {
        return Some(
            t("The program is still running, so it can't be replaced. Stop it and try again.")
                .to_owned(),
        );
    }
    if let Some(words) = missing_checks(errors) {
        return Some(words);
    }
    let is_reason = |line: &&str| {
        line.contains("error:")
            || line.contains("multiple definition")
            || line.contains("cannot find")
    };
    errors.lines().find(is_reason).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_mistake_of_gcc() {
        let twice = "C:/gcc/bin/ld.exe: C:/gcc/lib\\libstdc++.a(tinfo.o):(.text$_ZNKSt9type_infoeqERKS_+0x0): multiple definition of `std::type_info::operator==(std::type_info const&) const'; built\\main.o:C:/gcc/include/c++/13.2.0/typeinfo:194: first defined here\r\n";
        let end = "collect2.exe: error: ld returned 1 exit status\n";
        assert!(is_mistake_of_gcc(&format!("{twice}{end}")));
        let own = "C:/gcc/bin/ld.exe: b.o:b.cpp:1: multiple definition of `draw()'; a.o:a.cpp:1: first defined here\r\n";
        assert!(!is_mistake_of_gcc(&format!("{twice}{own}{end}")));
        assert!(!is_mistake_of_gcc(&format!("{own}{end}")));
        let missing = "C:/gcc/bin/ld.exe: a.o:a.cpp:3: undefined reference to `draw()'\r\n";
        assert!(!is_mistake_of_gcc(&format!("{twice}{missing}{end}")));
        assert!(!is_mistake_of_gcc(end) && !is_mistake_of_gcc(""));
    }

    #[test]
    fn reads_clang() {
        let text = "\
In file included from main.c:1:
/p/list.h:4:9:{4:9-4:12}{4:1-4:2}: warning: unused variable 'abc' [-Wunused-variable]
main.c:7:3: error: use of undeclared identifier 'x'; did you mean ': error: '?
main.c:2:5: note: 'y' declared here
main.c:9:1: fatal error: 'no.h' file not found
2 errors generated.
";
        let found = read(text, Path::new("/p"));
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].file, Path::new("/p/list.h"));
        assert_eq!(
            (found[0].line, found[0].column, found[0].end),
            (4, 9, Some((4, 12)))
        );
        assert_eq!(found[0].message, "unused variable 'abc'");
        assert_eq!(found[0].option.as_deref(), Some("-Wunused-variable"));
        assert_eq!(found[1].file, Path::new("/p").join("main.c"));
        assert_eq!(found[1].notes[0].message, "'y' declared here");
        assert_eq!(found[2].severity, Severity::Error);
    }

    #[test]
    fn reads_visual_studio() {
        let text = "\
main.c
src\\main.c(7): error C2065: 'x': undeclared identifier
list.h(4,9): warning C4101: 'abc': unreferenced local variable
list.h(2): note: see declaration of 'abc'
main.c(9): fatal error C1083: Cannot open include file: 'no.h': No such file or directory
f(3): nothing: here
LINK : fatal error LNK1120: 1 unresolved externals
";
        let found = read(text, Path::new("/p"));
        let facts: Vec<_> = found
            .iter()
            .map(|it| (it.severity, it.line, it.column, it.option.as_deref()))
            .collect();
        assert_eq!(
            facts,
            [
                (Severity::Error, 7, 1, None),
                (Severity::Warning, 4, 9, Some("C4101")),
                (Severity::Error, 9, 1, None),
            ]
        );
        assert_eq!(found[0].message, "'x': undeclared identifier");
        assert_eq!(found[1].notes[0].message, "see declaration of 'abc'");
        assert!(found[2].message.contains("'no.h'"));
    }

    #[test]
    fn a_file_has_one_name_from_every_folder() {
        let text = "../src/./main.c:7:3: error: expected ';'\n";
        let found = read(text, Path::new("/p/build"));
        assert_eq!(found[0].file, Path::new("/p/src/main.c"));
    }

    #[test]
    fn reads_windows_paths_and_errors_from_warnings() {
        let found = read(
            r"C:\a b\main.c:1:2: error: bad [-Werror,-Wshadow]",
            Path::new(""),
        );
        assert_eq!(found[0].file, Path::new(r"C:\a b\main.c"));
        assert_eq!(found[0].option.as_deref(), Some("-Wshadow"));
        assert!(read("ld: warning: something", Path::new("")).is_empty());
    }

    #[test]
    fn reads_every_linker() {
        let gnu = "/usr/bin/ld: main.o: in function `main':\nmain.c:4:(.text+0x5): undefined reference to `area'";
        assert_eq!(undefined_names(gnu), ["area"]);
        let lld = "ld.lld: error: undefined symbol: shape::area(int)\n>>> referenced by main.cpp:4";
        assert_eq!(undefined_names(lld), ["shape::area(int)"]);
        assert!(is_undefined(&undefined("area(int)")) && !is_undefined("expected ';'"));
        let studio = "main.obj : error LNK2019: unresolved external symbol \"void __cdecl shape::draw(int)\" (?draw@shape@@YAXH@Z) referenced in function main\nb.obj : error LNK2001: unresolved external symbol area\nlld-link: error: undefined symbol: double __cdecl twice(double)\nlld-link: error: undefined symbol: __declspec(dllimport) OpenClipboard";
        assert_eq!(
            undefined_names(studio),
            ["shape::draw(int)", "area", "twice(double)", "OpenClipboard"]
        );
        let mac = "Undefined symbols for architecture arm64:\n  \"_area\", referenced from:\n      _main in main.o";
        assert_eq!(undefined_names(mac), ["area"]);
    }
}
