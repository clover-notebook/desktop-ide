//! Finishes the line at the cursor: adds the brackets, the semicolon or the braces that
//! it lacks and goes on where the next letter belongs. It reads the text alone, so it
//! also works while the rest of the file is unfinished.

use std::ops::Range;

use crate::brackets::{closing, end_of_quoted, is_word};
use crate::edits::Edit;

/// What was read up to the end of the line.
#[derive(Default)]
struct Before {
    /// Brackets that are still open, each with the start of the statement around it.
    open: Vec<(usize, usize)>,
    /// Where the statement starts.
    start: usize,
    /// A comment that ends the line.
    comment: Option<usize>,
    is_directive: bool,
    /// A text in quotes that was never closed.
    quote: Option<char>,
}

/// `indent` is one step of indentation. `is_header` says that functions are more often
/// declared than written here.
pub fn finish(source: &str, at: Range<usize>, indent: &str, is_header: bool) -> Edit {
    let line = source[..at.end].rfind('\n').map_or(0, |end| end + 1);
    let end = source[at.end..]
        .find('\n')
        .map_or(source.len(), |end| at.end + end);
    let whole = line + source[line..end].trim_end().len();
    let before = read(source, line, whole);
    let end = before.comment.unwrap_or(whole).max(line);
    let end = line + source[line..end].trim_end().len();
    if end == line {
        let text = format!("\n{}", margin_at(source, line));
        return edit(whole..whole, text.clone(), text.len());
    }
    let mut edit = finish_code(source, line..end, &before, indent, is_header);
    if whole > end {
        // What is added comes before the comment, and the next line after it.
        let first = edit.text.find('\n').unwrap_or(edit.text.len());
        edit.text.insert_str(first, &source[end..whole]);
        if edit.selection.start > end + first {
            let cursor = edit.selection.start + whole - end;
            edit.selection = cursor..cursor;
        }
        edit.range.end = whole;
    }
    edit
}

fn finish_code(
    source: &str,
    line: Range<usize>,
    before: &Before,
    indent: &str,
    is_header: bool,
) -> Edit {
    let Range { start: line, end } = line;
    let bytes = source.as_bytes();
    let head = |(place, start): &(usize, usize)| source[*start..*place].trim();
    // A list such as `{1, 2` is closed in its line.
    let is_block =
        |open: &(usize, usize)| bytes[open.0] == b'{' && (open.0 < line || !is_list(head(open)));
    let first_open = before.open.iter().rposition(is_block);
    let first_open = first_open.map_or(0, |place| place + 1);
    let missing_ones = &before.open[first_open..];
    let start = missing_ones.first().map_or(before.start, |open| open.1);
    let start = if start < end { start } else { line };
    let statement = &source[start..end];
    let margin = margin_at(source, start);
    let go_on = |text: &str, more: &str| {
        let text = format!("{text}\n{margin}{more}");
        edit(end..end, text.clone(), text.len())
    };
    if source[line..end].trim_start().starts_with('#') {
        return go_on(end_of_include(source[line..end].trim()), "");
    }
    if before.is_directive || statement.ends_with('\\') {
        return go_on("", "");
    }
    // The braces are there already, with nothing between them.
    if statement.ends_with("{}") {
        let text = format!("\n{margin}{indent}\n{margin}");
        let cursor = 1 + margin.len() + indent.len();
        return edit(end - 1..end - 1, text, cursor);
    }
    if statement.ends_with('{') {
        let inside = format!("\n{margin}{indent}");
        let ending = if is_closed(source, end, margin) || is_balanced(source) {
            String::new()
        } else {
            format!("\n{margin}{}", end_of_block(statement))
        };
        let cursor = inside.len();
        return edit(end..end, inside + &ending, cursor);
    }

    let mut missing: String = before.quote.iter().collect();
    for (place, _) in missing_ones.iter().rev() {
        missing.push(char::from(closing(bytes[*place])));
    }
    if statement.ends_with(',') && !missing.is_empty() || awaits_more(statement) {
        return go_on("", indent);
    }
    let whole = format!("{statement}{missing}");
    if missing.is_empty() && goes_on(source[end..].trim_start()) {
        return go_on("", "");
    }
    let around = before.open[..first_open].last().map(head);

    if is_label(&whole) {
        let colon = if whole.ends_with(':') { "" } else { ":" };
        return go_on(&format!("{missing}{colon}"), indent);
    }
    if let Some(ending) = block(&whole, around, is_header) {
        let after = source[end..].trim_start();
        if after.starts_with('{') || has_body(source, end, margin) {
            // Its body is there, so only the brackets were missing.
            return edit(end..end, missing.clone(), missing.len());
        }
        let text = format!("{missing} {{\n{margin}{indent}\n{margin}{ending}");
        let cursor = match place_of_condition(&whole) {
            Some(place) => {
                // It lies before the end of the line if the brackets are there already.
                let place = start + place;
                return Edit {
                    range: end..end,
                    text,
                    selection: place..place,
                };
            }
            None => missing.len() + 3 + margin.len() + indent.len(),
        };
        return edit(end..end, text, cursor);
    }
    if missing.is_empty() && statement.ends_with([';', ',', ':', '}']) {
        let ends_type = statement.ends_with('}') && lacks_semicolon(source, start, end);
        return go_on(if ends_type { ";" } else { "" }, "");
    }
    let sign = if around.is_some_and(is_list) {
        ","
    } else {
        ";"
    };
    go_on(&format!("{missing}{sign}"), "")
}

fn edit(range: Range<usize>, text: String, cursor: usize) -> Edit {
    let cursor = range.start + cursor;
    Edit {
        range,
        text,
        selection: cursor..cursor,
    }
}

fn read(source: &str, line: usize, end: usize) -> Before {
    let bytes = source.as_bytes();
    let mut before = Before::default();
    let mut at = 0;
    let mut is_new = true;
    while at < end {
        let byte = bytes[at];
        if byte.is_ascii_whitespace() {
            at += 1;
            continue;
        }
        if byte == b'#' && source[..at].trim_end_matches([' ', '\t']).ends_with(['\n'])
            || byte == b'#' && source[..at].trim().is_empty()
        {
            // The line of a directive can go on in the next one.
            while at < end {
                let stop = source[at..end].find('\n').map_or(end, |stop| at + stop);
                let is_last = !source[at..stop].trim_end().ends_with('\\');
                before.is_directive = stop >= end;
                at = (stop + 1).min(end);
                if is_last {
                    break;
                }
            }
            continue;
        }
        if source.is_char_boundary(at)
            && let Some(stop) = end_of_quoted(source, at, "//")
        {
            let is_comment = byte == b'/';
            if stop >= end {
                before.comment = is_comment.then_some(at);
                let is_closed = stop == end
                    && stop > at + 1
                    && bytes[stop - 1] == byte
                    && bytes[stop - 2] != b'\\';
                let quote = char::from(byte);
                before.quote = (!is_comment && !is_closed && at >= line).then_some(quote);
            }
            if !is_comment && is_new {
                (before.start, is_new) = (at, false);
            }
            at = stop;
            continue;
        }
        if is_new && !matches!(byte, b'}' | b';') {
            (before.start, is_new) = (at, false);
        }
        match byte {
            b'(' | b'[' => before.open.push((at, before.start)),
            b'{' => {
                before.open.push((at, before.start));
                // What comes behind it on the last line belongs to it.
                is_new = !source[at + 1..end].trim().is_empty();
            }
            b')' | b']' | b'}' => {
                let fits = |open: &(usize, usize)| closing(bytes[open.0]) == byte;
                if let Some(place) = before.open.iter().rposition(fits) {
                    let (_, start) = before.open[place];
                    before.open.truncate(place);
                    if byte == b'}' {
                        before.start = start;
                        is_new = !source[at + 1..end]
                            .trim_start()
                            .starts_with([';', ',', ')', '.', '(', '['])
                            && !source[at + 1..end].trim().is_empty();
                    }
                }
            }
            b';' => {
                let is_loop = before.open.last().is_some_and(|open| bytes[open.0] == b'(');
                is_new = !is_loop && !source[at + 1..end].trim().is_empty();
            }
            b':' if ends_label(source, before.start, at) => {
                is_new = !source[at + 1..end].trim().is_empty();
            }
            _ => {}
        }
        at += 1;
    }
    before
}

/// The spaces at the start of the line of a place.
fn margin_at(source: &str, at: usize) -> &str {
    let line = source[..at].rfind('\n').map_or(0, |end| end + 1);
    let rest = &source[line..];
    &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
}

/// Whether the block that was opened before `at` has its brace, by the indentation.
fn is_closed(source: &str, at: usize, margin: &str) -> bool {
    let mut lines = source[at..].lines().skip(1);
    let next = lines.find(|line| {
        let is_inside = line.starts_with(margin) && line[margin.len()..].starts_with([' ', '\t']);
        !line.trim().is_empty() && !is_inside && !line.starts_with('#')
    });
    next.is_some_and(|line| line.starts_with(margin) && line[margin.len()..].starts_with('}'))
}

/// Whether every brace of the file has its other one.
fn is_balanced(source: &str) -> bool {
    let open = read(source, source.len(), source.len()).open;
    open.iter()
        .all(|(place, _)| source.as_bytes()[*place] != b'{')
}

/// Whether the next line is a statement that belongs to this one, without braces.
fn has_body(source: &str, at: usize, margin: &str) -> bool {
    let next = source[at..].lines().nth(1).unwrap_or_default();
    let inside = next.strip_prefix(margin).unwrap_or_default();
    inside.starts_with([' ', '\t']) && !inside.trim().is_empty()
}

/// Whether a value has to follow.
fn awaits_more(statement: &str) -> bool {
    statement.ends_with(['=', '+', '-', '*', '/', '%', '&', '|', '^', '!', '?', '<'])
        && !statement.ends_with("++")
        && !statement.ends_with("--")
}

/// Whether what follows belongs to the same statement.
fn goes_on(next: &str) -> bool {
    next.starts_with([
        '.', ',', ')', ']', '?', ':', '=', '|', '/', '%', '^', '<', '>',
    ]) && !next.starts_with("//")
        && !next.starts_with("/*")
        && !next.starts_with("::")
        || ["&& ", "-> ", "->", "+ ", "- "]
            .iter()
            .any(|sign| next.starts_with(sign))
}

fn end_of_include(line: &str) -> &'static str {
    let name = line[1..].trim_start().strip_prefix("include");
    match name.map(str::trim_start) {
        Some(name) if name.starts_with('<') && !name.contains('>') => ">",
        Some(name) if name.starts_with('"') && name.matches('"').count() == 1 => "\"",
        _ => "",
    }
}

fn first_word(text: &str) -> &str {
    let end = text.bytes().position(|byte| !is_word(byte));
    &text[..end.unwrap_or(text.len())]
}

fn is_label(statement: &str) -> bool {
    let text = statement.trim_end_matches(':').trim_end();
    match first_word(text) {
        "case" => text.len() > 5 && !statement.contains(';'),
        "default" | "public" | "private" | "protected" => first_word(text).len() == text.len(),
        _ => false,
    }
}

/// Whether a colon ends a label, such as `case 1` or the target of a `goto`.
fn ends_label(source: &str, start: usize, at: usize) -> bool {
    let text = source[start..at].trim();
    let is_target = first_word(text).len() == text.len() && !source[at + 1..].starts_with(':');
    is_target || is_label(text)
}

/// What ends the block of a line that needs one.
fn block(statement: &str, around: Option<&str>, is_header: bool) -> Option<&'static str> {
    let text = statement.trim_start_matches(['}', ' ', '\t', '\n']);
    let words: Vec<_> = text.split_whitespace().collect();
    let word = first_word(text);
    let ends_with_condition = text.ends_with(')');
    match word {
        "if" | "for" | "while" | "switch" | "catch" => ends_with_condition.then_some("}"),
        "else" => (text == "else" || (words.get(1)?.starts_with("if") && ends_with_condition))
            .then_some("}"),
        "do" if text == "do" => Some("} while ();"),
        "try" if text == "try" => Some("}"),
        "namespace" if !text.contains('=') && !text.ends_with(';') => Some("}"),
        "extern" if words.len() == 2 && words[1].starts_with('"') => Some("}"),
        "struct" | "class" | "union" | "enum" | "typedef" => is_new_type(text).then_some("};"),
        "return" | "using" | "static_assert" | "delete" | "new" | "throw" | "goto" => None,
        _ => {
            let is_inside_function = around.is_some_and(|around| {
                let around = first_word(around);
                !["namespace", "extern", ""].contains(&around)
            });
            (!is_inside_function && !is_header && is_function(text)).then_some("}")
        }
    }
}

/// `struct point`, but not the variable `struct point first`.
fn is_new_type(text: &str) -> bool {
    if text.contains(['(', ';', '{', '=', '*', '[', '}']) {
        return false;
    }
    let name = text.split_once(':').map_or(text, |(name, _)| name);
    let words = name.split_whitespace();
    let names = words.filter(|word| {
        !["struct", "class", "union", "enum", "typedef", "final"].contains(word)
            && !word.starts_with("[[")
    });
    let names = names.count();
    names == 1 || (names == 0 && name.trim() != "typedef")
}

/// A type, a name and parameters, such as `int main(void)`.
fn is_function(text: &str) -> bool {
    let Some((before, after)) = text.split_once('(') else {
        return false;
    };
    let after = after
        .rfind(')')
        .map_or(after, |end| after[end + 1..].trim());
    let is_end = after.is_empty()
        || after.starts_with("->")
        || after
            .split_whitespace()
            .all(|word| ["const", "noexcept", "override", "final", "&", "&&"].contains(&word));
    let before = before.trim();
    let is_method = before.contains("::");
    let names = before
        .split([' ', '*', '&', '\n'])
        .filter(|word| !word.is_empty());
    is_end
        && !before.contains(['=', '.', '[', '"'])
        && !before.contains("->")
        && (names.count() > 1 || is_method)
        && before.ends_with(|letter: char| letter.is_alphanumeric() || letter == '_')
}

/// The brace that ends a block, with what has to follow.
fn end_of_block(statement: &str) -> &'static str {
    let text = statement.trim_end_matches('{').trim_end();
    if text.ends_with('=') || is_list(text) || is_new_type(text) && has_type_word(text) {
        "};"
    } else if first_word(text) == "do" {
        "} while ();"
    } else {
        "}"
    }
}

fn has_type_word(text: &str) -> bool {
    ["struct", "class", "union", "enum", "typedef"].contains(&first_word(text))
}

/// Whether the braces behind it hold a list.
fn is_list(before: &str) -> bool {
    before.ends_with(['=', ',', '(', '{']) || before.is_empty() || {
        let word = first_word(before);
        word == "enum" || before.starts_with("typedef enum")
    }
}

/// The end of a structure or of a list, which needs a semicolon.
fn lacks_semicolon(source: &str, start: usize, end: usize) -> bool {
    let text = &source[start..end];
    let Some(head) = text.split_once('{').map(|(head, _)| head.trim()) else {
        return false;
    };
    !source[end..].trim_start().starts_with(';')
        && (head.ends_with('=') || has_type_word(head) && is_new_type(head))
}

/// Between empty parentheses of an `if` or a loop, where the condition is missing.
fn place_of_condition(statement: &str) -> Option<usize> {
    let word = first_word(statement);
    let is_condition = ["if", "while", "for", "switch", "else", "catch"].contains(&word);
    let at = statement.find("()").filter(|_| is_condition)?;
    Some(at + 1)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    /// `|` is the cursor.
    #[track_caller]
    fn check(before: &str, after: &str) {
        check_in(before, after, false);
    }

    #[track_caller]
    fn check_in(before: &str, after: &str, is_header: bool) {
        let at = before.find('|').unwrap();
        let mut text = before.replacen('|', "", 1);
        let edit = finish(&text, at..at, "    ", is_header);
        text.replace_range(edit.range, &edit.text);
        text.insert(edit.selection.start, '|');
        assert_eq!(text, after);
    }

    #[test]
    fn ends_statements() {
        check("int a = 5|", "int a = 5;\n|");
        check(
            "void f() {\n    puts(\"hi|\n}",
            "void f() {\n    puts(\"hi\");\n    |\n}",
        );
        check(
            "void f() {\n    g(a[2|, 3\n}",
            "void f() {\n    g(a[2, 3]);\n    |\n}",
        );
        check(
            "void f() {\n    g(1);|\n}",
            "void f() {\n    g(1);\n    |\n}",
        );
        check(
            "void f() {\n    int a|;\n}",
            "void f() {\n    int a;\n    |\n}",
        );
        check(
            "void f() {\n    g(1,\n      2|\n}",
            "void f() {\n    g(1,\n      2);\n    |\n}",
        );
        check(
            "void f() {\n    return a|\n}",
            "void f() {\n    return a;\n    |\n}",
        );
        check(
            "void f() {\n    a = b|\n        + c;\n}",
            "void f() {\n    a = b\n    |\n        + c;\n}",
        );
        check("char c = 'a|", "char c = 'a';\n|");
        check("char *c = \"a\\\"b\"|", "char *c = \"a\\\"b\";\n|");
        check("int a[] = {1, 2|", "int a[] = {1, 2};\n|");
        check("struct point p|", "struct point p;\n|");
    }

    #[test]
    fn gives_blocks_their_braces() {
        check(
            "void f() {\n    if (a|\n}",
            "void f() {\n    if (a) {\n        |\n    }\n}",
        );
        check(
            "void f() {\n    if (|)\n}",
            "void f() {\n    if (|) {\n        \n    }\n}",
        );
        check(
            "void f() {\n    } else|\n}",
            "void f() {\n    } else {\n        |\n    }\n}",
        );
        check(
            "void f() {\n    for (int i = 0; i < 3; i++|)\n}",
            "void f() {\n    for (int i = 0; i < 3; i++) {\n        |\n    }\n}",
        );
        check(
            "void f() {\n    do|\n}",
            "void f() {\n    do {\n        |\n    } while ();\n}",
        );
        check("int main(void|)", "int main(void) {\n    |\n}");
        check("int A::size() const|", "int A::size() const {\n    |\n}");
        check("struct point|", "struct point {\n    |\n};");
        check("class A : public B|", "class A : public B {\n    |\n};");
        check("namespace a|", "namespace a {\n    |\n}");
        check(
            "void f() {\n    if (a) {|}\n}",
            "void f() {\n    if (a) {\n        |\n    }\n}",
        );
        check(
            "void f() {\n    if (a) {|\n}",
            "void f() {\n    if (a) {\n        |\n    }\n}",
        );
        check(
            "void f() {\n    if (a) {|\n        b();\n    }\n}",
            "void f() {\n    if (a) {\n        |\n        b();\n    }\n}",
        );
        check(
            "void f() {\n    if (a|\n        b();\n}",
            "void f() {\n    if (a)|\n        b();\n}",
        );
        check("struct point {|", "struct point {\n    |\n};");
    }

    #[test]
    fn knows_what_is_around() {
        check_in("int f(void|)", "int f(void);\n|", true);
        check(
            "struct p {\n    int x|\n};",
            "struct p {\n    int x;\n    |\n};",
        );
        check(
            "struct p {\n    int size()|\n};",
            "struct p {\n    int size();\n    |\n};",
        );
        check("enum c {\n    RED|\n};", "enum c {\n    RED,\n    |\n};");
        check("int a[] = {\n    1|\n};", "int a[] = {\n    1,\n    |\n};");
        check(
            "void f() {\n    switch (a) {\n    case 1|\n    }\n}",
            "void f() {\n    switch (a) {\n    case 1:\n        |\n    }\n}",
        );
        check(
            "struct p {\n    int x;\n}|",
            "struct p {\n    int x;\n};\n|",
        );
        check("void f() {\n    g();\n}|", "void f() {\n    g();\n}\n|");
        check(
            "namespace a {\nint f(int b|\n}",
            "namespace a {\nint f(int b) {\n    |\n}\n}",
        );
        check("#include <stdio.h|", "#include <stdio.h>\n|");
        check("#include \"list.h|", "#include \"list.h\"\n|");
        check("#define A 1|\nint a;", "#define A 1\n|\nint a;");
        check("    // a note|", "    // a note\n    |");
        check(
            "void f() {\n    // it's (\n    g(a|\n}",
            "void f() {\n    // it's (\n    g(a);\n    |\n}",
        );
        check("int é = 1|", "int é = 1;\n|");
        check("#define A(b) \\\n    b|\n", "#define A(b) \\\n    b\n|\n");
        check("int a| // one", "int a; // one\n|");
        check(
            "void f() {\n    if (a|) /* one */\n}",
            "void f() {\n    if (a) { /* one */\n        |\n    }\n}",
        );
        check(
            "int a; /* one\n   two */|",
            "int a; /* one\n   two */\n   |",
        );
        check(
            "void f() {\nend:\n    if (a|\n}",
            "void f() {\nend:\n    if (a) {\n        |\n    }\n}",
        );
        check(
            "void f() {|\nend:\n    g();\n}",
            "void f() {\n    |\nend:\n    g();\n}",
        );
        check("int a =|", "int a =\n    |");
        check("int f(int a,|", "int f(int a,\n    |");
        check("|", "\n|");
    }

    #[test]
    fn never_breaks_a_text() {
        let source = include_str!("edits.rs");
        for at in (0..source.len())
            .filter(|at| source.is_char_boundary(*at))
            .step_by(7)
        {
            let edit = finish(source, at..at, "\t", false);
            let mut text = source.to_owned();
            text.replace_range(edit.range, &edit.text);
            assert!(text.is_char_boundary(edit.selection.start));
        }
    }
}
