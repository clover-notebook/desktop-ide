//! Reads what Meson says about a project.

use std::path::Path;

use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::paths::joined;

/// Lines such as `src/meson.build:5:73: ERROR: Unknown variable name "skyy".` Some have
/// no place. The files are named from `folder`.
pub fn read(text: &str, folder: &Path) -> Vec<Diagnostic> {
    let mut found: Vec<Diagnostic> = Vec::new();
    for line in text.lines() {
        let kinds = [
            ("ERROR: ", Severity::Error),
            ("WARNING: ", Severity::Warning),
        ];
        let Some((before, words, severity)) = kinds.iter().find_map(|(mark, severity)| {
            let (before, words) = line.split_once(mark)?;
            Some((before.trim_end(), words.trim(), *severity))
        }) else {
            continue;
        };
        let mut problem = Diagnostic {
            severity,
            ..Diagnostic::about_program(words.to_owned())
        };
        if let Some((file, line, column)) = place(before) {
            problem.file = joined(folder, file);
            // Meson counts columns from zero.
            (problem.line, problem.column) = (line, column + 1);
        } else if !before.is_empty() {
            // Something else that has such a word in it.
            continue;
        }
        if !words.is_empty() && !found.contains(&problem) {
            found.push(problem);
        }
    }
    found
}

/// `src/meson.build:5:73:`. The file can have a colon itself on Windows.
fn place(text: &str) -> Option<(&str, u32, u32)> {
    let mut parts = text.strip_suffix(':')?.rsplitn(3, ':');
    let column = parts.next()?.parse().ok()?;
    let line = parts.next()?.parse().ok()?;
    Some((parts.next()?, line, column))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_place_and_the_words() {
        let text = "\
Project name: stars
WARNING: Project does not target a minimum version.
../ms/src/meson.build:5:72: ERROR: Unknown variable name \"skyy\". Did you mean \"sky\"?
../ms/src/meson.build:5:72: ERROR: Unknown variable name \"skyy\". Did you mean \"sky\"?
main.c:3:1: note: with ERROR: inside
";
        let place = std::env::temp_dir().join("build");
        let found = read(text, &place);
        assert_eq!(found.len(), 2, "{found:#?}");
        assert_eq!((found[0].severity, found[0].line), (Severity::Warning, 0));
        assert_eq!(found[1].file, joined(&place, "../ms/src/meson.build"));
        assert_eq!((found[1].line, found[1].column), (5, 73));
        assert!(found[1].message.starts_with("Unknown variable"));
    }

    #[test]
    fn reads_places_on_windows() {
        assert_eq!(
            super::place(r"C:\été\meson.build:12:0:"),
            Some((r"C:\été\meson.build", 12, 0))
        );
    }
}
