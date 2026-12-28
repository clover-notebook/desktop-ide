//! Turns a notebook into one source file that people can read, build anywhere and go
//! on with. The program of a run (`plan.rs`) is only for the compiler.

use std::collections::HashSet;
use std::fmt::Write;

use crate::file::Kind;
use crate::plan::{is_include, opening};

const INDENT: &str = "    ";

/// The cells in the order of the page. Notes become comments.
pub fn write<'a>(cells: impl IntoIterator<Item = (Kind, &'a str)>, is_cpp: bool) -> String {
    let cells: Vec<_> = cells.into_iter().collect();
    let mut includes: Vec<&str> = opening(is_cpp).lines().collect();
    let mut outside = Vec::new();
    let mut inside = Vec::new();
    // A note belongs to the code after it.
    let mut notes = String::new();
    let has_blocks = declares_twice(&cells);
    let mut open = 0;
    for &(kind, source) in &cells {
        if kind == Kind::Markdown {
            if !notes.is_empty() && !source.trim().is_empty() {
                notes.push_str("//\n");
            }
            notes.push_str(&comment(source));
            continue;
        }
        let (above, code): (Vec<_>, Vec<_>) =
            source.lines().partition(|line| is_top_include(kind, line));
        for line in above {
            if !includes.iter().any(|include| same_include(include, line)) {
                includes.push(line);
            }
        }
        let code = code.join("\n");
        let code = code.trim_matches('\n').trim_end();
        if code.is_empty() {
            continue;
        }
        let part = std::mem::take(&mut notes) + code;
        if kind == Kind::Declarations {
            outside.push(part);
        } else if has_blocks {
            open += 1;
            inside.push(indented(&format!("{{\n{part}")));
        } else {
            inside.push(indented(&part));
        }
    }
    let end = std::mem::take(&mut notes);
    if !end.is_empty() {
        inside.push(indented(end.trim_end()));
    }
    let mut file = includes.join("\n") + "\n\n";
    for part in outside {
        let _ = write!(file, "{part}\n\n");
    }
    let asks = |name| {
        cells
            .iter()
            .any(|(_, source)| words(source).any(|word| word == name))
    };
    file.push_str(if asks("argc") || asks("argv") {
        "int main(int argc, char **argv) {\n"
    } else {
        "int main(void) {\n"
    });
    if has_blocks {
        file.push_str(
            "    // Several cells use the same names, so each one has a block of its own.\n",
        );
    }
    file.push_str(&inside.join("\n\n"));
    if open > 0 {
        let _ = write!(file, "\n{INDENT}{}", "}".repeat(open));
    }
    if !inside.is_empty() {
        file.push('\n');
    }
    file.push_str("    return 0;\n}\n");
    file
}

/// In declarations, an include can be inside of an `#if`, so it stays there.
fn is_top_include(kind: Kind, line: &str) -> bool {
    kind == Kind::Code && is_include(line)
}

fn same_include(one: &str, other: &str) -> bool {
    let name = |line: &str| {
        let start = line.find(['<', '"'])?;
        let end = start + 1 + line[start + 1..].find(['>', '"'])?;
        Some(line[start..=end].to_owned())
    };
    name(one) == name(other)
}

fn comment(note: &str) -> String {
    let lines = note.trim().lines().map(|line| {
        // A backslash at the end would make the next line a comment too.
        let line = line.trim_end().trim_end_matches('\\').trim_end();
        match line {
            "" => "//\n".to_owned(),
            line => format!("// {line}\n"),
        }
    });
    lines.collect()
}

/// Spaces before the lines of a raw string, or of one that goes on after a backslash,
/// would become a part of it.
fn indented(code: &str) -> String {
    if code.contains("R\"") || code.lines().any(|line| line.ends_with('\\')) {
        return code.to_owned();
    }
    let lines = code.lines().map(|line| match line {
        "" => String::new(),
        line => format!("{INDENT}{line}"),
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token<'a> {
    Word(&'a str),
    Sign(char),
}

/// Whether two cells declare the same name. If this isn't sure, it says yes, because
/// blocks are always right, only less pretty.
fn declares_twice(cells: &[(Kind, &str)]) -> bool {
    let mut known = HashSet::new();
    let code = cells.iter().filter(|(kind, _)| *kind == Kind::Code);
    for (_, source) in code {
        let names = declared(source);
        if names.iter().any(|name| known.contains(name)) {
            return true;
        }
        known.extend(names);
    }
    false
}

/// The names that the code declares outside of its own blocks.
fn declared(source: &str) -> HashSet<&str> {
    let tokens = tokens(source);
    let mut names = HashSet::new();
    let (mut braces, mut brackets) = (0_i32, 0_i32);
    // Where the statement began, and whether it can declare anything.
    let mut start = 0;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Sign('{') => braces += 1,
            Token::Sign('}') => {
                braces -= 1;
                // After a type, names can follow. After other blocks, a statement does.
                let is_type = matches!(
                    tokens.get(start),
                    Some(Token::Word(
                        "struct" | "union" | "enum" | "class" | "typedef" | "static" | "const"
                    ))
                );
                let goes_on = matches!(tokens.get(at + 1), Some(Token::Sign(',' | ';' | '=')));
                if braces == 0 && !is_type && !goes_on {
                    start = at + 1;
                }
            }
            Token::Sign('(' | '[') => brackets += 1,
            Token::Sign(')' | ']') => brackets -= 1,
            Token::Sign(';') if braces == 0 && brackets == 0 => start = at + 1,
            Token::Word(name) if braces == 0 && at > start => {
                let first = tokens[start];
                if matches!(
                    first,
                    Token::Word("return" | "using" | "goto" | "delete" | "case")
                ) {
                    continue;
                }
                let is_binding = brackets > 0 && first == Token::Word("auto");
                let is_after_type = brackets == 0
                    && matches!(
                        tokens[at - 1],
                        Token::Word(_) | Token::Sign('*' | '&' | '>' | ',' | '}')
                    );
                // The parentheses of `int (*call)(void)`.
                let is_pointer = brackets == 1
                    && tokens[at - 1] == Token::Sign('*')
                    && at >= 3
                    && matches!(tokens[at - 3], Token::Word(_));
                if is_after_type || is_binding || is_pointer {
                    names.insert(*name);
                }
            }
            _ => {}
        }
    }
    names
}

fn words(source: &str) -> impl Iterator<Item = &str> {
    tokens(source).into_iter().filter_map(|token| match token {
        Token::Word(word) => Some(word),
        Token::Sign(_) => None,
    })
}

/// Without comments, texts, numbers and lines of the preprocessor.
fn tokens(source: &str) -> Vec<Token<'_>> {
    let mut found = Vec::new();
    let mut rest = source;
    let mut is_line_start = true;
    while let Some(letter) = rest.chars().next() {
        let long = if rest.starts_with("//") || (letter == '#' && is_line_start) {
            line_end(rest)
        } else if let Some(comment) = rest.strip_prefix("/*") {
            comment.find("*/").map_or(rest.len(), |end| end + 4)
        } else if letter == '"' || letter == '\'' {
            text_end(rest, letter)
        } else if letter.is_alphabetic() || letter == '_' {
            let end = rest.find(|letter: char| !letter.is_alphanumeric() && letter != '_');
            let end = end.unwrap_or(rest.len());
            if rest[end..].starts_with('"') && rest[..end].ends_with('R') {
                raw_end(&rest[end..]) + end
            } else {
                found.push(Token::Word(&rest[..end]));
                end
            }
        } else if letter.is_ascii_digit() {
            let is_part = |letter: char| letter.is_alphanumeric() || "_.'".contains(letter);
            rest.find(|letter| !is_part(letter)).unwrap_or(rest.len())
        } else {
            if !letter.is_whitespace() {
                found.push(Token::Sign(letter));
            }
            letter.len_utf8()
        };
        is_line_start = letter == '\n' || is_line_start && letter.is_whitespace();
        rest = &rest[long..];
    }
    found
}

/// A line goes on after a backslash.
fn line_end(text: &str) -> usize {
    let ends = text.match_indices('\n');
    let mut ends = ends.filter(|(at, _)| !text[..*at].trim_end_matches('\r').ends_with('\\'));
    ends.next().map_or(text.len(), |(at, _)| at)
}

fn text_end(text: &str, quote: char) -> usize {
    let mut letters = text.char_indices().skip(1);
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\\' => drop(letters.next()),
            '\n' => return at,
            _ if letter == quote => return at + 1,
            _ => {}
        }
    }
    text.len()
}

/// `text` starts with the quote after the R.
fn raw_end(text: &str) -> usize {
    let Some(open) = text.find('(') else {
        return 1;
    };
    let close = format!("){}\"", &text[1..open]);
    let end = text[open..].find(&close);
    end.map_or(text.len(), |at| open + at + close.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: Kind = Kind::Code;

    #[test]
    fn makes_a_file_that_reads_well() {
        let cells = [
            (Kind::Markdown, "# Circles\n\nTheir area. \\"),
            (
                Kind::Declarations,
                "double area(double r) {\n    return 3.14 * r * r;\n}\n",
            ),
            (Kind::Markdown, "Now use it."),
            (
                CODE,
                "#include <math.h>\n#include \"stdio.h\"\n#include <stdio.h>\ndouble r = sqrt(2);\n",
            ),
            (CODE, "if (r > 1) {\n    printf(\"%g\\n\", area(r));\n}"),
            (CODE, "  \n"),
            (Kind::Markdown, "The end."),
        ];
        assert_eq!(
            write(cells, false),
            "#include <stdio.h>\n#include <math.h>\n#include \"stdio.h\"\n\n\
             // # Circles\n//\n// Their area.\n\
             double area(double r) {\n    return 3.14 * r * r;\n}\n\n\
             int main(void) {\n    // Now use it.\n    double r = sqrt(2);\n\n\
             \x20   if (r > 1) {\n        printf(\"%g\\n\", area(r));\n    }\n\n\
             \x20   // The end.\n    return 0;\n}\n"
        );
        assert_eq!(
            write([], false),
            "#include <stdio.h>\n\nint main(void) {\n    return 0;\n}\n"
        );
    }

    #[test]
    fn keeps_cells_with_the_same_names_apart() {
        let file = write([(CODE, "int x = 1;"), (CODE, "float x = 2;")], false);
        assert!(
            file.contains("    {\n    int x = 1;\n\n    {\n    float x = 2;\n    }}\n"),
            "{file}"
        );
        let twice = |one, other| declares_twice(&[(CODE, one), (CODE, other)]);
        assert!(twice("int a, *b;", "char *b = 0;"));
        assert!(twice("std::vector<int> all{1, 2};", "auto all = 3;"));
        assert!(twice("auto [key, value] = pair;", "int value;"));
        assert!(twice("struct P { int x; } p;", "int p;"));
        assert!(twice("int (*call)(void) = f;", "int call;"));
        assert!(twice(
            "while (1) { break; }\nint n;",
            "for (;;) {}\nint n = 2;"
        ));
        assert!(!twice("int a = 1;", "a = 2; f(a, a);"));
        assert!(!twice(
            "for (int i = 0; i < 3; i++) { int k = i; }",
            "for (int i = 0; i < 3; i++) { int k = 2; }"
        ));
        assert!(!twice("using namespace std;", "using namespace std;"));
        assert!(!twice("int a; // int b\nputs(\"int b;\");", "int b;"));
        assert!(!twice("#define twice(x) \\\n  int b\n", "int b;"));
    }

    #[test]
    fn leaves_texts_over_several_lines_alone() {
        let file = write([(CODE, "auto text = R\"x(\na)\" )x\";\nint b;")], true);
        assert!(file.contains("\na)\" )x\";\nint b;\n"), "{file}");
        assert_eq!(tokens("R\"(\nint a;)\" + 1.5e3").len(), 1);
    }

    #[test]
    fn passes_the_arguments_that_a_cell_reads() {
        assert!(
            write([(CODE, "puts(argv[0]);")], false).contains("int main(int argc, char **argv)")
        );
        assert!(!write([(CODE, "puts(\"argv\");")], false).contains("argc"));
    }
}
