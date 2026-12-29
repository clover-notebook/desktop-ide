//! Names that every system can store, so that a project made on one computer
//! opens on the others.

use clover_words::t;
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Why a file or folder can't have this name, or `None` if it can.
pub fn problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        return Some(t("Write a name."));
    }
    if name == "." || name == ".." {
        return Some(t("This name has a special meaning."));
    }
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
    {
        return Some(t("A name can't contain / \\ : * ? \" < > |"));
    }
    if name.ends_with(['.', ' ']) || name.starts_with(' ') {
        return Some(t("A name can't end with a dot or have spaces around it."));
    }
    // It would read as an option of the compiler.
    if name.starts_with('-') {
        return Some(t("A name can't start with a dash."));
    }
    if name.len() > 255 {
        return Some(t("This name is too long."));
    }
    let stem = name.split('.').next().unwrap_or_default().to_lowercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|rest| matches!(rest.as_bytes(), [b'1'..=b'9']))
    };
    if RESERVED.contains(&stem.as_str()) || numbered("com") || numbered("lpt") {
        return Some(t("Windows keeps this name for itself."));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::problem;

    #[test]
    fn accepts_usual_names_only() {
        for name in [
            "main.c",
            ".gitignore",
            "Makefile",
            "été.h",
            "a b.c",
            "console.c",
            "com10",
        ] {
            assert_eq!(problem(name), None, "{name}");
        }
        for name in [
            "", " ", "..", "a/b", "a:b", "x.", " x", "-o", "NUL.c", "com1", "a\n",
        ] {
            assert!(problem(name).is_some(), "{name:?}");
        }
    }
}
