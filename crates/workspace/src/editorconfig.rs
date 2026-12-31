//! `.editorconfig` files, with which a project says how its texts are indented and
//! saved in every editor. See <https://spec.editorconfig.org>.

use std::fs;
use std::path::Path;

/// What the project wants for one file. `None` where it says nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wishes {
    /// Tabs instead of spaces.
    pub tabs: Option<bool>,
    /// How wide a step of indentation is, or a tab.
    pub width: Option<usize>,
    pub trim_spaces: Option<bool>,
    pub final_line: Option<bool>,
    /// How long a line should be at most, or 0 if any length is fine.
    pub longest_line: Option<u16>,
}

/// More than this isn't a file that someone wrote.
const LARGEST: u64 = 256 * 1024;

/// Reads the files in all folders above `path`. Those closer to it win.
pub fn wishes(path: &Path) -> Wishes {
    let mut texts = Vec::new();
    for folder in path.ancestors().skip(1) {
        let place = folder.join(".editorconfig");
        let is_fine = fs::metadata(&place).is_ok_and(|it| it.is_file() && it.len() <= LARGEST);
        let Some(text) = is_fine.then(|| fs::read_to_string(&place).ok()).flatten() else {
            continue;
        };
        let is_root = is_root(&text);
        texts.push((folder, text));
        if is_root {
            break;
        }
    }
    let mut found: Vec<(String, String)> = Vec::new();
    for (folder, text) in texts.iter().rev() {
        let inner = path.strip_prefix(folder).unwrap_or(path);
        let inner = inner.to_string_lossy().replace('\\', "/");
        found.extend(read(text, &inner));
    }
    let value = |name: &str| {
        let mut later = found.iter().rev();
        let (_, value) = later.find(|(known, _)| known == name)?;
        (value != "unset").then_some(value.as_str())
    };
    let is_on = |name: &str| match value(name)? {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };
    let number = |name: &str| {
        let number = value(name)?.parse().ok();
        number.filter(|width| (1..=16).contains(width))
    };
    let tabs = match value("indent_style") {
        Some("tab") => Some(true),
        Some("space") => Some(false),
        _ => None,
    };
    let width = match tabs {
        // For a file with tabs, only the width of a tab matters.
        Some(true) => number("tab_width").or_else(|| number("indent_size")),
        _ => number("indent_size").or_else(|| number("tab_width")),
    };
    Wishes {
        tabs,
        width,
        trim_spaces: is_on("trim_trailing_whitespace"),
        final_line: is_on("insert_final_newline"),
        longest_line: match value("max_line_length") {
            Some("off") => Some(0),
            Some(number) => number.parse().ok(),
            None => None,
        },
    }
}

fn is_root(text: &str) -> bool {
    let head = text.lines().map(str::trim);
    let mut head = head.take_while(|line| !line.starts_with('['));
    head.any(|line| pair(line).is_some_and(|(name, value)| name == "root" && value == "true"))
}

fn pair(line: &str) -> Option<(String, String)> {
    if line.starts_with(['#', ';']) {
        return None;
    }
    let (name, value) = line.split_once('=')?;
    Some((name.trim().to_lowercase(), value.trim().to_lowercase()))
}

/// The values of all sections that `path` belongs to, in their order.
fn read(text: &str, path: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut fits = false;
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            fits = is_for(name, path);
        } else if fits {
            found.extend(pair(line));
        }
    }
    found
}

/// Whether a section such as `*.{c,h}` or `src/**.c` is for this file.
fn is_for(section: &str, path: &str) -> bool {
    // Each letter is a step deeper, and too many would end the app.
    if section.len() > 2000 {
        return false;
    }
    let section: Vec<char> = section.chars().collect();
    let path: Vec<char> = path.chars().collect();
    let mut patience = 100_000;
    if section.contains(&'/') {
        let section = section.strip_prefix(&['/']).unwrap_or(&section);
        return matches(section, &path, &mut patience);
    }
    let name = path.rsplit(|letter| *letter == '/').next().unwrap_or(&path);
    matches(&section, name, &mut patience)
}

/// `patience` ends what someone wrote to take forever.
fn matches(pattern: &[char], text: &[char], patience: &mut u32) -> bool {
    let Some(left) = patience.checked_sub(1) else {
        return false;
    };
    *patience = left;
    let Some(first) = pattern.first() else {
        return text.is_empty();
    };
    let one = |fits: bool, used: usize, patience: &mut u32| {
        fits && matches(&pattern[used..], &text[1..], patience)
    };
    match first {
        '*' => {
            let is_deep = pattern.get(1) == Some(&'*');
            let rest = &pattern[1 + usize::from(is_deep)..];
            for end in 0..=text.len() {
                if matches(rest, &text[end..], patience) {
                    return true;
                }
                if text.get(end) == Some(&'/') && !is_deep {
                    break;
                }
            }
            false
        }
        '?' => one(text.first().is_some_and(|it| *it != '/'), 1, patience),
        '[' => {
            let end = pattern.iter().skip(2).position(|it| *it == ']');
            let (Some(end), Some(letter)) = (end.map(|at| at + 2), text.first()) else {
                return one(text.first() == Some(&'['), 1, patience);
            };
            let inner = &pattern[1..end];
            let (inner, is_not) = match inner.strip_prefix(&['!']) {
                Some(inner) => (inner, true),
                None => (inner, false),
            };
            let mut has = false;
            let mut at = 0;
            while at < inner.len() {
                if let [from, '-', to, ..] = &inner[at..] {
                    has |= (from..=to).contains(&letter);
                    at += 3;
                } else {
                    has |= inner[at] == *letter;
                    at += 1;
                }
            }
            one(has != is_not && *letter != '/', end + 1, patience)
        }
        '{' => match choices(pattern) {
            Some((choices, rest)) => choices.iter().any(|choice| {
                let all: Vec<char> = choice.iter().chain(rest).copied().collect();
                matches(&all, text, patience)
            }),
            None => numbers(pattern, text, patience)
                .unwrap_or_else(|| one(text.first() == Some(&'{'), 1, patience)),
        },
        '\\' if pattern.len() > 1 => one(text.first() == pattern.get(1), 2, patience),
        letter => one(text.first() == Some(letter), 1, patience),
    }
}

/// What `{a,b}` offers, and the rest of the pattern. Inner ones stay as they are.
fn choices(pattern: &[char]) -> Option<(Vec<&[char]>, &[char])> {
    let (mut depth, mut start, mut found) = (0, 1, Vec::new());
    for (at, letter) in pattern.iter().enumerate() {
        match letter {
            '{' => depth += 1,
            ',' if depth == 1 => {
                found.push(&pattern[start..at]);
                start = at + 1;
            }
            '}' if depth == 1 => {
                if found.is_empty() {
                    return None;
                }
                found.push(&pattern[start..at]);
                return Some((found, &pattern[at + 1..]));
            }
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// `{1..12}`. `None` if this isn't one.
fn numbers(pattern: &[char], text: &[char], patience: &mut u32) -> Option<bool> {
    let end = pattern.iter().position(|letter| *letter == '}')?;
    let inner: String = pattern[1..end].iter().collect();
    let (from, to) = inner.split_once("..")?;
    let (from, to): (i64, i64) = (from.parse().ok()?, to.parse().ok()?);
    let is_digit =
        |(at, letter): &(usize, &char)| letter.is_ascii_digit() || *at == 0 && **letter == '-';
    let digits = text.iter().enumerate().take_while(is_digit).count();
    let number: String = text[..digits].iter().collect();
    let fits = number
        .parse()
        .is_ok_and(|number| (from..=to).contains(&number));
    Some(fits && matches(&pattern[end + 1..], &text[digits..], patience))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_pattern_without_end() {
        assert!(!is_for(&("*".repeat(99_999) + "x"), "a.c"));
        assert!(!is_for(&"{a,".repeat(50_000), "a.c"));
        assert!(is_for(&("*".repeat(1_999) + "c"), "a.c"));
    }

    #[test]
    fn sections_name_files() {
        let fits = [
            ("*", "src/a.c"),
            ("*.c", "src/a.c"),
            ("*.{c,h}", "a.h"),
            ("{Makefile,*.mk}", "lib/Makefile"),
            ("src/*.c", "src/a.c"),
            ("/a.c", "a.c"),
            ("src/**.c", "src/x/a.c"),
            ("**/é?.c", "x/é1.c"),
            ("[ab].c", "b.c"),
            ("[!a-c].c", "d.c"),
            ("v{1..12}.txt", "v7.txt"),
            ("{single}.c", "{single}.c"),
            ("a\\*.c", "a*.c"),
            ("{a,b{1,2}}.c", "b2.c"),
        ];
        for (section, path) in fits {
            assert!(is_for(section, path), "{section} {path}");
        }
        let others = [
            ("*.c", "a.cpp"),
            ("src/*.c", "src/x/a.c"),
            ("/a.c", "src/a.c"),
            ("[!a-c].c", "b.c"),
            ("v{1..12}.txt", "v13.txt"),
            ("*****************************b", &*"a".repeat(200)),
        ];
        for (section, path) in others {
            assert!(!is_for(section, path), "{section} {path}");
        }
    }

    #[test]
    fn closer_files_win() {
        let place = tempfile::tempdir().unwrap();
        let inner = place.path().join("été/src");
        fs::create_dir_all(&inner).unwrap();
        let write = |folder: &Path, text: &str| {
            fs::write(folder.join(".editorconfig"), text).unwrap();
        };
        write(place.path(), "[*]\nindent_size = 7\n");
        let project = place.path().join("été");
        write(
            &project,
            "; ours\nRoot = TRUE\n\n[*]\nindent_style = space\nindent_size = 2\ntrim_trailing_whitespace = true\ninsert_final_newline=false\nmax_line_length = 100\n[Makefile]\nindent_style = tab\ntab_width = 8\n[*.md]\ntrim_trailing_whitespace = false\n",
        );
        write(
            &inner,
            "[*.c]\nindent_size = 3\ntrim_trailing_whitespace = unset\n",
        );
        let expected = Wishes {
            tabs: Some(false),
            width: Some(3),
            trim_spaces: None,
            final_line: Some(false),
            longest_line: Some(100),
        };
        assert_eq!(wishes(&inner.join("a.c")), expected);
        let make = wishes(&project.join("Makefile"));
        assert_eq!((make.tabs, make.width), (Some(true), Some(8)));
        assert_eq!(wishes(&project.join("a.md")).trim_spaces, Some(false));
        // The first folder isn't asked, because the project is a root.
        assert_eq!(wishes(&project.join("a.c")).width, Some(2));
        assert_eq!(wishes(&place.path().join("a.c")).width, Some(7));
    }
}
