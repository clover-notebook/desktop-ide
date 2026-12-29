//! Shows comments with the commands of Doxygen as Markdown.

use crate::words::command;
use clover_words::{msg, t};

/// What can follow `@` in a comment, for the suggestions, with a word about each.
pub const COMMANDS: [(&str, &str); 24] = [
    ("brief", msg("What it is, in a sentence")),
    ("param", msg("A parameter, by its name")),
    ("return", msg("What the function gives back")),
    ("retval", msg("One value that it can give back")),
    ("note", msg("Something to know")),
    ("warning", msg("Something that can go wrong")),
    ("see", msg("Where to read more")),
    ("tparam", msg("A parameter of a template")),
    ("throws", msg("An exception, by its type")),
    ("pre", msg("What has to be true before")),
    ("post", msg("What is true afterwards")),
    ("code", msg("Code, until @endcode")),
    ("endcode", msg("Ends @code")),
    ("deprecated", msg("What to use instead")),
    ("since", msg("The version that brought it")),
    ("todo", msg("What is left to do")),
    ("bug", msg("What doesn't work")),
    ("details", msg("The longer explanation")),
    ("file", msg("The comment is about the file")),
    ("author", msg("Who wrote it")),
    ("c", msg("The next word is code")),
    ("p", msg("The next word is a parameter")),
    ("ref", msg("A link to a name")),
    ("ingroup", msg("The group that it belongs to")),
];

/// Parts with their own title, and those that are one list together.
fn title(name: &str) -> Option<(&'static str, bool)> {
    Some(match name {
        "param" | "arg" => (t("Parameters"), true),
        "tparam" => (t("Template parameters"), true),
        "retval" => (t("Returned values"), true),
        "throw" | "throws" | "exception" => (t("Throws"), true),
        "return" | "returns" | "result" => (t("Returns"), false),
        "note" | "remark" | "remarks" => (t("Note"), false),
        "warning" | "attention" => (t("Warning"), false),
        "see" | "sa" => (t("See"), false),
        "pre" => (t("Before"), false),
        "post" => (t("Afterwards"), false),
        "invariant" => (t("Always"), false),
        "deprecated" => (t("Deprecated"), false),
        "since" => (t("Since"), false),
        "todo" => (t("To do"), false),
        "bug" => (t("Bug"), false),
        "author" | "authors" => (t("Author"), false),
        "date" => (t("Date"), false),
        "version" => (t("Version"), false),
        "copyright" => (t("Copyright"), false),
        _ => return None,
    })
}

/// The text of a comment without its signs, if it is one for Doxygen.
pub fn inside(comment: &str) -> Option<String> {
    let starts = ["/**", "/*!", "///", "//!"];
    let is_ours = starts.iter().any(|start| comment.starts_with(start))
        && !["/***", "////", "/**/"]
            .iter()
            .any(|start| comment.starts_with(start));
    if !is_ours {
        return None;
    }
    let is_block = comment.starts_with("/*");
    let comment = comment.trim_end();
    let comment = comment.strip_suffix("*/").unwrap_or(comment);
    let lines = comment.lines().enumerate().map(|(row, line)| {
        let line = line.trim();
        let line = match is_block {
            true if row == 0 => &line[3..],
            true => line.strip_prefix('*').unwrap_or(line),
            false => line.trim_start_matches('/').trim_start_matches('!'),
        };
        let line = line.strip_prefix('<').unwrap_or(line);
        line.strip_prefix(' ').unwrap_or(line).trim_end()
    });
    Some(lines.collect::<Vec<_>>().join("\n").trim().to_owned())
}

#[derive(Default)]
struct Page {
    text: String,
    /// The title above the list that is open.
    list: Option<&'static str>,
}

impl Page {
    /// Starts a new paragraph.
    fn part(&mut self) {
        self.list = None;
        self.text.truncate(self.text.trim_end().len());
        if !self.text.is_empty() {
            self.text += "\n\n";
        }
    }

    fn item(&mut self, title: &'static str) {
        if self.list == Some(title) {
            self.text.truncate(self.text.trim_end().len());
            self.text += "\n- ";
        } else {
            self.part();
            self.text += &format!("**{title}**\n\n- ");
            self.list = Some(title);
        }
    }
}

/// Markdown for the text of a comment, whose own Markdown stays. The text can also come
/// from clangd, which puts a second backslash before the first one and joins some lines.
pub fn to_markdown(text: &str) -> String {
    let mut page = Page::default();
    let mut is_code = false;
    let mut leaves_out = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let name = command(trimmed);
        if is_code {
            match name {
                Some("endcode" | "endverbatim") => {
                    page.text += "```\n\n";
                    is_code = false;
                }
                _ => page.text += &format!("{line}\n"),
            }
            continue;
        }
        if trimmed.is_empty() {
            page.part();
            leaves_out = false;
            continue;
        }
        let Some(name) = name else {
            if !leaves_out {
                page.text += &format!("{}\n", words(line));
            }
            continue;
        };
        leaves_out = false;
        let rest = trimmed.split_once(name).map_or("", |it| it.1);
        match name {
            "code" | "verbatim" => {
                page.part();
                // The kind of code can stand in braces, as in @code{.c}.
                let rest = rest.split_once('}').map_or(rest, |it| it.1).trim();
                page.text += "```cpp\n";
                if !rest.is_empty() {
                    page.text += &format!("{rest}\n");
                }
                is_code = true;
            }
            "brief" | "short" | "details" => {
                page.part();
                page.text += &format!("{}\n", words(rest.trim()));
            }
            "par" => {
                page.part();
                page.text += &format!("**{}**\n\n", words(rest.trim()));
            }
            "li" => page.text += &format!("- {}\n", words(rest.trim())),
            "file" | "fn" | "class" | "struct" | "union" | "enum" | "var" | "def" | "typedef"
            | "defgroup" | "ingroup" | "addtogroup" | "internal" | "endinternal" | "mainpage" => {
                page.part();
                leaves_out = true;
            }
            _ => match title(name) {
                Some((title, true)) => {
                    page.item(title);
                    page.text += &item(rest);
                    page.text.push('\n');
                }
                Some((title, false)) => {
                    page.part();
                    page.text += &format!("**{title}:** {}\n", words(rest.trim()));
                }
                None => page.text += &format!("{}\n", words(trimmed)),
            },
        }
    }
    if is_code {
        page.text += "```";
    }
    page.text.trim().to_owned()
}

/// `[in] name what it is`, after `@param`.
fn item(rest: &str) -> String {
    let (direction, rest) = match rest.strip_prefix('[').and_then(|it| it.split_once(']')) {
        Some((direction, rest)) => (format!(" ({direction})"), rest),
        None => (String::new(), rest),
    };
    let rest = rest.trim();
    let (name, about) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let about = about.trim().trim_start_matches(['-', ':']).trim_start();
    let gap = if about.is_empty() { "" } else { ": " };
    format!("`{name}`{direction}{gap}{}", words(about))
}

/// Commands inside of a line, such as `@p name`.
fn words(line: &str) -> String {
    let mut all = String::new();
    let mut rest = line;
    while let Some(at) = rest.find(['@', '\\']) {
        let (before, from) = rest.split_at(at);
        all += before;
        let is_start = before.is_empty() && all.is_empty() || before.ends_with([' ', '(']);
        let name = command(from).filter(|_| is_start).unwrap_or_default();
        let sign = match name {
            "c" | "p" | "a" | "ref" | "e" | "em" | "b" => name,
            _ => {
                let length = from.chars().next().map_or(1, char::len_utf8);
                all += &from[..length];
                rest = &from[length..];
                continue;
            }
        };
        let after = from.split_once(sign).map_or("", |it| it.1).trim_start();
        let end = after.find(char::is_whitespace).unwrap_or(after.len());
        let word = after[..end].trim_end_matches(['.', ',', ';', ':', ')']);
        let mark = match sign {
            "e" | "em" => "*",
            "b" => "**",
            _ => "`",
        };
        if !word.is_empty() {
            all += &format!("{mark}{word}{mark}");
        }
        rest = &after[word.len()..];
    }
    all + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_signs_away() {
        let block = "/**\n * @brief Adds.\n *\n *   Indented\n */";
        assert_eq!(inside(block).unwrap(), "@brief Adds.\n\n  Indented");
        assert_eq!(inside("/// One\n/// two").unwrap(), "One\ntwo");
        assert_eq!(inside("//!< After it").unwrap(), "After it");
        assert_eq!(inside("/** Short. */").unwrap(), "Short.");
        for other in ["// no", "/* no */", "/**/", "/*****/", "//////////"] {
            assert_eq!(inside(other), None, "{other}");
        }
    }

    #[test]
    fn shows_commands_as_markdown() {
        let text = "@brief Adds @p a and \\c b, see me@home.net.
Still brief.

Longer *text*.
@param[in] a the first,
  on two lines
@param b - The second
@return their sum
@code{.c}
int c = add(1, 2);
@endcode
@note Never fails.";
        assert_eq!(
            to_markdown(text),
            "Adds `a` and `b`, see me@home.net.
Still brief.

Longer *text*.

**Parameters**

- `a` (in): the first,
  on two lines
- `b`: The second

**Returns:** their sum

```cpp
int c = add(1, 2);
```

**Note:** Never fails."
        );
        // The way of clangd.
        let clangd = "\\\\brief Short one.\n\\\\param x the x\n@code int a;\n@endcode";
        assert_eq!(
            to_markdown(clangd),
            "Short one.\n\n**Parameters**\n\n- `x`: the x\n\n```cpp\nint a;\n```"
        );
    }

    #[test]
    fn leaves_other_comments_alone() {
        for text in [
            "Copies `n` bytes.\n\n- one\n- two",
            "C:\\path\\code and a\\nb",
            "a @unknown b",
        ] {
            assert_eq!(to_markdown(text), text);
        }
        assert_eq!(to_markdown("@file a.c\nall of it\n\nText"), "Text");
        assert_eq!(to_markdown("@code\nint a;"), "```cpp\nint a;\n```");
        assert_eq!(to_markdown("@param"), "**Parameters**\n\n- ``");
    }
}
