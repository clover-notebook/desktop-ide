//! The words of a source file outside its function bodies. A function or
//! variable that a file defines is always among them, so a file without the word
//! can't be the one that a program misses, and needs no compiling to know that.

use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq)]
enum Token<'a> {
    Word(&'a str),
    Text,
    Sign(u8),
}

/// After these, a `{` still starts the body of a function.
const AFTER_PARAMETERS: [&str; 5] = ["const", "noexcept", "override", "final", "try"];

pub fn outer_words(text: &str) -> HashSet<&str> {
    let tokens = tokens(text);
    let mut words = HashSet::new();
    let mut statement = 0;
    let mut index = 0;
    while index < tokens.len() {
        match tokens[index] {
            Token::Word(word) => {
                words.insert(word);
            }
            Token::Sign(b';' | b'}') => statement = index + 1,
            Token::Sign(b'{') => {
                if !holds_declarations(&tokens[statement..index]) {
                    index = closing(&tokens, index);
                    // "{1, 2}, other = …" goes on after the values.
                    index += 1;
                    if !matches!(tokens.get(index), Some(Token::Sign(b',' | b';'))) {
                        statement = index;
                    }
                    continue;
                }
                statement = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    words
}

/// Whether one of these is among the outer words. Most files of a large project don't have
/// them anywhere, which is much quicker to find out.
pub fn has_outer_word(text: &str, wanted: &HashSet<&str>) -> bool {
    let is_part = |byte: &u8| *byte == b'_' || byte.is_ascii_alphanumeric() || *byte >= 0x80;
    let longest = wanted.iter().map(|word| word.len()).max().unwrap_or(0);
    let mut fits = vec![false; longest + 1];
    for word in wanted {
        fits[word.len()] = true;
    }
    let mut words = text.as_bytes().split(|byte| !is_part(byte));
    let is_there = words.any(|word| {
        fits.get(word.len()) == Some(&true)
            && std::str::from_utf8(word).is_ok_and(|word| wanted.contains(word))
    });
    is_there && outer_words(text).iter().any(|word| wanted.contains(word))
}

/// Whether the braces after these tokens are those of a namespace, a class or
/// `extern "C"`, rather than of a function or a value.
fn holds_declarations(statement: &[Token]) -> bool {
    let word = |name: &str| statement.contains(&Token::Word(name));
    if word("namespace") {
        return true;
    }
    if let [Token::Word("extern"), Token::Text] = statement {
        return true;
    }
    if !["class", "struct", "union"].into_iter().any(word) || statement.contains(&Token::Sign(b'='))
    {
        return false;
    }
    match statement.last() {
        Some(Token::Word(last)) => {
            !(statement.contains(&Token::Sign(b'(')) && AFTER_PARAMETERS.contains(last))
        }
        Some(Token::Sign(b')')) => false,
        _ => true,
    }
}

fn closing(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Sign(b'{') => depth += 1,
            Token::Sign(b'}') => {
                depth -= 1;
                if depth == 0 {
                    return index;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    let mut line_start = true;
    // With "#if … { #else … {" only the braces of the first part count.
    let mut skipped_parts = 0;
    let mut conditions = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        let start = at;
        match byte {
            b'\n' => {
                line_start = true;
                at += 1;
                continue;
            }
            byte if byte.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            b'#' if line_start => {
                while at < bytes.len()
                    && (bytes[at] != b'\n'
                        || bytes[at - 1] == b'\\'
                        || bytes[at - 1] == b'\r' && bytes[at - 2] == b'\\')
                {
                    at += 1;
                }
                let directive = text[start + 1..at].trim_start();
                if directive.starts_with("if") {
                    conditions += 1;
                } else if directive.starts_with("el") && skipped_parts == 0 {
                    skipped_parts = conditions;
                } else if directive.starts_with("endif") {
                    if skipped_parts == conditions {
                        skipped_parts = 0;
                    }
                    conditions -= 1;
                }
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = text[at + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| at + 2 + end + 2);
                continue;
            }
            b'"' | b'\'' => {
                at = end_of_quote(text, at, tokens.last());
                tokens.push(Token::Text);
            }
            byte if byte == b'_' || byte.is_ascii_alphanumeric() || byte >= 0x80 => {
                while at < bytes.len()
                    && (bytes[at] == b'_' || bytes[at].is_ascii_alphanumeric() || bytes[at] >= 0x80)
                {
                    at += 1;
                }
                tokens.push(Token::Word(&text[start..at]));
            }
            _ => {
                at += 1;
                if skipped_parts == 0 || !matches!(byte, b'{' | b'}') {
                    tokens.push(Token::Sign(byte));
                }
            }
        }
        line_start = false;
    }
    tokens
}

fn end_of_quote(text: &str, start: usize, before: Option<&Token>) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes[start];
    if let Some(Token::Word(prefix)) = before {
        // A digit separator, as in 1'000.
        if quote == b'\'' && prefix.starts_with(|char: char| char.is_ascii_digit()) {
            return start + 1;
        }
        // R"name( … )name"
        if quote == b'"' && prefix.ends_with('R') && prefix.len() <= 3 {
            let rest = &text[start + 1..];
            if let Some(open) = rest.find('(') {
                let end = format!("){}\"", &rest[..open]);
                return rest
                    .find(&end)
                    .map_or(text.len(), |at| start + 1 + at + end.len());
            }
        }
    }
    let mut at = start + 1;
    while at < bytes.len() && bytes[at] != quote && bytes[at] != b'\n' {
        at += if bytes[at] == b'\\' { 2 } else { 1 };
    }
    (at + 1).min(bytes.len())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{has_outer_word, outer_words};

    fn has(text: &str, yes: &[&str], no: &[&str]) {
        let words = outer_words(text);
        for word in yes {
            assert!(words.contains(word), "{word} is missing in {words:?}");
        }
        for word in no {
            assert!(!words.contains(word), "{word} should not be in {words:?}");
        }
    }

    #[test]
    fn leaves_out_what_functions_use() {
        has(
            "#include <stdio.h>\n#define SHOW(x) \\\n  puts(x)\nint count = 3, table[] = {1, two}, last;\n\
             /* old() */ // older()\nstruct point make(int a) { printf(\"}\"); return zero; }\nint end;",
            &["count", "table", "last", "make", "point", "end"],
            &["puts", "printf", "zero", "old", "older", "two", "stdio"],
        );
    }

    #[test]
    fn finds_an_outer_word() {
        let text = "int é1(int a) { return puts(\"\"); } // old";
        let has = |words: &[&str]| has_outer_word(text, &words.iter().copied().collect());
        assert!(has(&["other", "é1"]));
        assert!(!has(&["puts", "old", "é", "1", "", "operator+"]));
        assert!(!has_outer_word(text, &HashSet::new()));
    }

    #[test]
    fn looks_into_namespaces_and_classes() {
        has(
            "namespace shapes { class Circle : Shape { public: Circle() : r{one()} { init(); } \
             double area() const { return pi(); } }; }\nextern \"C\" { void plain(void) { hidden(); } }\nint end;",
            &["shapes", "Circle", "area", "plain", "end"],
            &["init", "pi", "hidden"],
        );
    }

    #[test]
    fn survives_difficult_text() {
        has(
            "#if A\nint f(int a) {\n#else\nint f(void) {\n#endif\n inner(); }\nint after;",
            &["f", "after"],
            &["inner"],
        );
        has(
            "char q = '\"'; int big = 1'000; auto r = R\"x(\" { )x\"; int after;",
            &["after"],
            &[],
        );
        has("int f() { \"open\n", &["f"], &[]);
        has("}}}} int é;", &["é"], &[]);
        has("#", &[], &[]);
        has("", &[], &[]);
    }
}
