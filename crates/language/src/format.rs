//! Tidying up the layout of code with clang-format, which is part of clangd.
//!
//! A project can describe its style in a file named `.clang-format`. clangd only finds
//! such a file from the place of the code, and has no option for a style of our own. So
//! code without one is shown to it under a name in our data folder, beside our style.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// How wide lines may get, as in the web IDE.
const WIDEST: usize = 100;

/// The layout for projects that don't describe their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub width: usize,
    /// Indents with tabs, which look `width` wide.
    pub tabs: bool,
}

/// The file that describes the style of this code, if its project has one.
pub fn own_style(file: &Path) -> Option<PathBuf> {
    file.ancestors().skip(1).find_map(|folder| {
        [".clang-format", "_clang-format"]
            .map(|name| folder.join(name))
            .into_iter()
            .find(|file| file.is_file())
    })
}

/// The name under which code gets our style. No such file exists, only its style does.
pub fn stand_in(data: &Path, style: Style, cpp: bool) -> io::Result<PathBuf> {
    let Style { width, tabs } = style;
    let kind = if tabs { "tabs" } else { "spaces" };
    let folder = data.join("format").join(format!("{kind}-{width}"));
    let use_tab = if tabs {
        "ForContinuationAndIndentation"
    } else {
        "Never"
    };
    // Another order of the includes can break C code.
    let words = format!(
        "BasedOnStyle: LLVM\nIndentWidth: {width}\nTabWidth: {width}\nUseTab: {use_tab}\n\
         ColumnLimit: {WIDEST}\nSortIncludes: Never\n"
    );
    let file = folder.join(".clang-format");
    if fs::read_to_string(&file).ok().as_deref() != Some(&words) {
        fs::create_dir_all(&folder)?;
        fs::write(&file, words)?;
    }
    Ok(folder.join(if cpp { "code.cpp" } else { "code.c" }))
}

/// Where the cursor belongs after only spaces and lines changed: at the same letter.
pub fn same_letter(before: &str, after: &str, cursor: usize) -> usize {
    let (head, tail) = before.split_at(cursor);
    let letters = head.chars().filter(|char| !char.is_whitespace()).count();
    let mut place = after
        .char_indices()
        .filter(|(_, char)| !char.is_whitespace());
    let end = match letters.checked_sub(1) {
        None => 0,
        Some(last) => match place.nth(last) {
            Some((at, char)) => at + char.len_utf8(),
            None => return after.len(),
        },
    };
    let written = head.trim_end();
    if head.len() == written.len() {
        return end;
    }
    let next = after[end..]
        .find(|char: char| !char.is_whitespace())
        .map_or(after.len(), |more| end + more);
    // Right before a letter, or on an empty line that may be gone.
    if tail.starts_with(|char: char| !char.is_whitespace()) {
        return next;
    }
    let lines = head[written.len()..].matches('\n').count();
    let gap = &after[end..next];
    match gap.match_indices('\n').take(lines).last() {
        Some((at, _)) => end + at + 1,
        None => end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_cursor_at_its_letter() {
        let before = "int  é( ){\n\n\nreturn  1 ;}";
        let after = "int é() {\n\n    return 1;\n}\n";
        let place = |words: &str| before.find(words).unwrap();
        let there = |words: &str| after.find(words).unwrap();
        assert_eq!(same_letter(before, after, 0), 0);
        assert_eq!(same_letter(before, after, place("é")), there("é"));
        assert_eq!(same_letter(before, after, place("return")), there("return"));
        assert_eq!(same_letter(before, after, place("turn")), there("turn"));
        // The empty line, and the spaces after a word.
        assert_eq!(
            same_letter(before, after, place("\n\n") + 1),
            there("\n\n") + 1
        );
        assert_eq!(same_letter(before, after, place("  1") + 1), there(" 1"));
        assert_eq!(same_letter(before, after, before.len()), there("\n}") + 2);
        assert_eq!(same_letter("a b", "", 3), 0);
    }

    #[test]
    fn finds_the_style_of_a_project() {
        let place = tempfile::tempdir().unwrap();
        let code = place.path().join("src/a.c");
        assert_eq!(own_style(&code), None);
        let style = place.path().join(".clang-format");
        fs::write(&style, "BasedOnStyle: GNU\n").unwrap();
        assert_eq!(own_style(&code), Some(style));
    }
}
