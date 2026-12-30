//! Words behind a value that turn it into something else: `list.for` becomes a loop over
//! the list, and `x > 0.if` a condition.

use clover_words::{msg, t};

use crate::Snippet;

/// Where a word belongs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    Both,
    C,
    /// C with declarations in a loop, and C++.
    Newer,
    /// C from before 1999.
    Older,
    Cpp,
}

/// What a word makes of a value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Makes {
    /// Only where a statement can start.
    Statement,
    /// Another value.
    Value,
    /// Another value, where one of several parts needs parentheses.
    Joined,
}

use For::{Both, C, Cpp, Newer, Older};
use Makes::{Joined, Statement, Value};

/// `$V` is the value.
#[rustfmt::skip]
const ALL: &[(For, Makes, &str, &str, &str)] = &[
    (Both, Statement, "if", msg("Condition"), "if ($V) {\n\t$0\n}"),
    (Both, Statement, "ifn", msg("If it isn't true"), "if (!$P) {\n\t$0\n}"),
    (C, Statement, "null", msg("If it is empty"), "if ($V == NULL) {\n\t$0\n}"),
    (Cpp, Statement, "null", msg("If it is empty"), "if ($V == nullptr) {\n\t$0\n}"),
    (C, Statement, "nn", msg("If it isn't empty"), "if ($V != NULL) {\n\t$0\n}"),
    (Cpp, Statement, "nn", msg("If it isn't empty"), "if ($V != nullptr) {\n\t$0\n}"),
    (Both, Statement, "while", msg("Loop"), "while ($V) {\n\t$0\n}"),
    (Cpp, Statement, "for", msg("Loop over all items"), "for (const auto &${1:item} : $V) {\n\t$0\n}"),
    (C, Statement, "for", msg("Loop that counts up"), ""),
    (Newer, Statement, "fori", msg("Loop that counts up"), "for (int ${1:i} = 0; $1 < $V; $1++) {\n\t$0\n}"),
    (Older, Statement, "fori", msg("Loop that counts up"), "for (${1:i} = 0; $1 < $V; $1++) {\n\t$0\n}"),
    (Newer, Statement, "forr", msg("Loop that counts down"), "for (int ${1:i} = $P - 1; $1 >= 0; $1--) {\n\t$0\n}"),
    (Older, Statement, "forr", msg("Loop that counts down"), "for (${1:i} = $P - 1; $1 >= 0; $1--) {\n\t$0\n}"),
    (Both, Statement, "switch", msg("Choice between values"), "switch ($V) {\ncase ${1:first}:\n\t$0\n\tbreak;\ndefault:\n\tbreak;\n}"),
    (Both, Statement, "return", msg("Return it"), "return $V;$0"),
    (C, Statement, "var", msg("Keep it in a variable"), "${1:int} ${2:name} = $V;$0"),
    (Cpp, Statement, "var", msg("Keep it in a variable"), "auto ${1:name} = $V;$0"),
    (C, Statement, "print", msg("Print a line"), "printf(\"${1:%d}\\\\n\", $V);$0"),
    (Cpp, Statement, "print", msg("Print a line"), "std::cout << $P << '\\\\n';$0"),
    (C, Statement, "free", msg("Give its memory back"), "free($V);$0"),
    (Both, Statement, "assert", msg("Stop if it isn't true"), "assert($V);$0"),
    (Both, Joined, "not", msg("The opposite"), "!$P$0"),
    (Both, Value, "par", msg("In parentheses"), "($V)$0"),
    (Both, Value, "sizeof", msg("How large it is"), "sizeof($V)$0"),
    (C, Joined, "cast", msg("As another type"), "(${1:int})$P$0"),
    (Cpp, Value, "cast", msg("As another type"), "static_cast<${1:int}>($V)$0"),
    (Cpp, Value, "move", msg("Give it away"), "std::move($V)$0"),
];

/// A word that someone is writing behind a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written<'a> {
    /// Where a snippet that needs all of the value starts, in the line.
    pub start: usize,
    pub value: &'a str,
    pub word: &'a str,
    /// Whether a new statement starts with the value.
    is_statement: bool,
}

/// The value and the word at the end of a line.
pub fn read(before: &str) -> Option<Written<'_>> {
    let is_letter = |letter: char| letter.is_alphanumeric() || letter == '_';
    let start = before.trim_end_matches(is_letter).len();
    let (rest, word) = before.split_at(start);
    let rest = rest.strip_suffix('.')?;
    if !word.starts_with(|first: char| first.is_ascii_alphabetic()) {
        return None;
    }
    let term = term(rest)?;
    let value = &rest[term..];
    // `2.f` is a number.
    let is_number = value.bytes().all(|digit| digit.is_ascii_digit());
    if is_number && matches!(word, "f" | "F" | "l" | "L" | "e") {
        return None;
    }
    let whole = whole(rest);
    let statement = whole.filter(|&whole| whole <= term);
    // `ok = a == b.not` is about the comparison.
    let is_wide = ["not", "par"].iter().any(|one| one.starts_with(word));
    let side = is_wide.then(|| side(rest)).flatten();
    let start = statement.or(side).unwrap_or(term);
    Some(Written {
        start,
        value: &rest[start..],
        word,
        is_statement: statement.is_some() || starts_statement(&rest[..term]),
    })
}

/// Where the last name, call or number starts, with everything that belongs to it, such
/// as `list` in `ship.list[2].name`.
fn term(code: &str) -> Option<usize> {
    let bytes = code.as_bytes();
    let is_letter = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80;
    let mut at = bytes.len();
    loop {
        let end = at;
        // Calls and places, from the last one.
        while at > 0 && matches!(bytes[at - 1], b')' | b']') {
            at = opening(code, at)?;
        }
        let has_brackets = at != end;
        if at > 0 && bytes[at - 1] == b'"' {
            at = code[..at - 1].rfind('"')?;
        } else {
            let start = at;
            while at > 0 && is_letter(bytes[at - 1]) {
                at -= 1;
            }
            let word = &code[at..start];
            if is_keyword(word) {
                // `return (x)`, `if (a) (b)`
                return has_brackets.then_some(start);
            }
            if at == end {
                return None;
            }
        }
        let before = &code[..at];
        let joined = [".", "->", "::"]
            .iter()
            .find_map(|join| before.strip_suffix(join));
        match joined {
            // `::name` can also stand alone.
            Some(rest)
                if before.ends_with("::") && !rest.ends_with(|c: char| is_letter(c as u8)) =>
            {
                return Some(rest.len());
            }
            Some(rest) => at = rest.len(),
            None => return Some(at),
        }
    }
}

/// The bracket that belongs to the one before this place.
fn opening(code: &str, end: usize) -> Option<usize> {
    let mut depth = 0;
    let mut in_text = None;
    for (at, byte) in code.bytes().enumerate().take(end).rev() {
        let is_escaped = at > 0 && code.as_bytes()[at - 1] == b'\\';
        match (in_text, byte) {
            (Some(sign), byte) if byte == sign && !is_escaped => in_text = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => in_text = Some(byte),
            (None, b')' | b']' | b'}') => depth += 1,
            (None, b'(' | b'[' | b'{') => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "return"
            | "if"
            | "while"
            | "for"
            | "switch"
            | "else"
            | "do"
            | "case"
            | "goto"
            | "sizeof"
            | "throw"
            | "new"
            | "delete"
            | "co_return"
            | "co_await"
            | "co_yield"
    )
}

fn starts_statement(before: &str) -> bool {
    let before = before.trim_end();
    let last_word = before
        .rsplit(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
        .next();
    before.is_empty()
        || before.ends_with(['{', '}', ';'])
        || (before.ends_with(')') && starts_with_condition(before))
        || matches!(last_word, Some("else" | "do"))
}

fn starts_with_condition(line: &str) -> bool {
    let line = line.trim_start().trim_start_matches("} ");
    let line = line.trim_start_matches("else ");
    ["if", "while", "for"].iter().any(|word| {
        line.strip_prefix(word)
            .is_some_and(|rest| rest.trim_start().starts_with('('))
    })
}

/// Where the statement starts, if all of it so far is one value, such as `a > 0 && b`.
fn whole(code: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut in_text = None;
    let mut start = 0;
    let bytes = code.as_bytes();
    for (at, &byte) in bytes.iter().enumerate() {
        let before = at.checked_sub(1).map_or(b' ', |at| bytes[at]);
        match (in_text, byte) {
            (Some(sign), byte) if byte == sign && before != b'\\' => in_text = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => in_text = Some(byte),
            (None, b'(' | b'[') => depth += 1,
            (None, b')' | b']') => depth -= 1,
            (None, b';' | b'{' | b'}') if depth == 0 => start = at + 1,
            _ => {}
        }
    }
    let statement = &code[start..];
    let start = start + (statement.len() - statement.trim_start().len());
    let statement = statement.trim();
    (depth == 0 && in_text.is_none() && is_value(statement)).then_some(start)
}

/// Where everything starts that is on the same side of an assignment, or in the same
/// place of a call.
fn side(code: &str) -> Option<usize> {
    let bytes = code.as_bytes();
    let mut at = bytes.len();
    while at > 0 {
        let byte = bytes[at - 1];
        match byte {
            b')' | b']' => {
                at = opening(code, at)?;
                continue;
            }
            b'"' => {
                at = code[..at - 1].rfind('"')?;
                continue;
            }
            b'(' | b'[' | b'{' | b',' | b';' | b'?' => break,
            b'=' => {
                let before = at.checked_sub(2).map_or(b' ', |at| bytes[at]);
                if !matches!(before, b'=' | b'!' | b'<' | b'>') {
                    break;
                }
                at -= 1;
            }
            _ => {}
        }
        at -= 1;
    }
    let after = code[at..].trim_start();
    let value = after.strip_prefix("return ").unwrap_or(after);
    is_value(value.trim_end()).then_some(code.len() - value.len())
}

/// Whether it has no keyword, no assignment and no two words after each other, which
/// would be a declaration.
fn is_value(code: &str) -> bool {
    let bytes = code.as_bytes();
    let is_letter = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80;
    let ends_value = |byte: u8| is_letter(byte) || matches!(byte, b')' | b']' | b'"');
    let mut depth = 0i32;
    let mut in_text = None;
    let mut last = None;
    let mut had_space = false;
    for (at, &byte) in bytes.iter().enumerate() {
        let before = at.checked_sub(1).map_or(b' ', |at| bytes[at]);
        if let Some(sign) = in_text {
            if byte == sign && before != b'\\' {
                in_text = None;
            }
            continue;
        }
        if byte.is_ascii_whitespace() {
            had_space = true;
            continue;
        }
        let starts_word = is_letter(byte) && (had_space || !is_letter(before));
        if starts_word && depth == 0 {
            let word = code[at..].split(|c: char| !(c.is_alphanumeric() || c == '_'));
            let is_after_value = had_space && last.is_some_and(ends_value);
            if word.into_iter().next().is_some_and(is_keyword) || is_after_value {
                return false;
            }
        }
        match byte {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'"' | b'\'' => in_text = Some(byte),
            b',' | b'#' if depth == 0 => return false,
            b'=' if depth == 0 => {
                let next = bytes.get(at + 1);
                let compares = next == Some(&b'=') || matches!(before, b'=' | b'!' | b'<' | b'>');
                if !compares {
                    return false;
                }
            }
            _ => {}
        }
        last = Some(byte);
        had_space = false;
    }
    !code.is_empty()
}

/// What can follow this value, with the code in which the value already stands.
pub fn all(written: &Written, is_cpp: bool, year: u32) -> Vec<Snippet> {
    let fits = |place: For| match place {
        Both => true,
        C => !is_cpp,
        Newer => is_cpp || year >= 1999,
        Older => !is_cpp && year < 1999,
        Cpp => is_cpp,
    };
    let value = written.value;
    let is_simple = term(value) == Some(0);
    let enclosed = match is_simple {
        true => value.to_owned(),
        false => format!("({value})"),
    };
    let escape = |code: &str| {
        code.replace('\\', "\\\\")
            .replace('$', "\\$")
            .replace('}', "\\}")
    };
    let counting = |word: &str| {
        let mut all = ALL.iter();
        all.find(|(place, _, name, ..)| fits(*place) && *name == word)
            .map_or("", |(.., body)| body)
    };
    ALL.iter()
        .filter(|(place, makes, ..)| fits(*place) && (written.is_statement || *makes != Statement))
        .map(|(_, _, word, name, body)| {
            // In C, there is nothing to loop over but numbers.
            let body = if body.is_empty() {
                counting("fori")
            } else {
                body
            };
            Snippet {
                name: t(name).to_owned(),
                words: vec![(*word).to_owned()],
                body: body
                    .replace("$V", &escape(value))
                    .replace("$P", &escape(&enclosed)),
                languages: Vec::new(),
                is_statement: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::body::{Context, expand};

    fn value(before: &str) -> Option<(&str, bool)> {
        read(before).map(|it| (it.value, it.is_statement))
    }

    #[test]
    fn finds_the_value() {
        assert_eq!(value("    list.for"), Some(("list", true)));
        assert_eq!(
            value("  x > 0 && is_on(a, \") \").if"),
            Some(("x > 0 && is_on(a, \") \")", true))
        );
        assert_eq!(value("x > 0.i"), Some(("x > 0", true)));
        assert_eq!(
            value("a->b[i + 1].c().for"),
            Some(("a->b[i + 1].c()", true))
        );
        assert_eq!(value("std::sort(a).x"), Some(("std::sort(a)", true)));
        assert_eq!(value("::sort(a).x"), Some(("::sort(a)", true)));
        assert_eq!(value("int y = a + b.par"), Some(("a + b", false)));
        assert_eq!(value("int y = a + b.cast"), Some(("b", false)));
        assert_eq!(value("y = f(a, b == 2.not"), Some(("b == 2", false)));
        assert_eq!(value("return a == (b).not"), Some(("a == (b)", false)));
        assert_eq!(value("return ok.not"), Some(("ok", false)));
        assert_eq!(value("return (a || b).not"), Some(("(a || b)", false)));
        assert_eq!(value("if (a) b.print"), Some(("b", true)));
        assert_eq!(value("} else b.print"), Some(("b", true)));
        assert_eq!(value("f(); g().print"), Some(("g()", true)));
        assert_eq!(value("\"a b\".print"), Some(("\"a b\"", true)));
        assert_eq!(value("été.if"), Some(("été", true)));
        assert_eq!(value("!done.while"), Some(("!done", true)));
        assert_eq!(value("float x = 2.f"), None);
        assert_eq!(value("list."), None);
        assert_eq!(value("list for"), None);
        assert_eq!(value(".for"), None);
        assert_eq!(value(").for"), None);
        assert_eq!(value("x = .5.for"), None);
    }

    fn written(before: &str, is_cpp: bool, year: u32) -> String {
        let read = read(before).unwrap();
        let all = all(&read, is_cpp, year);
        let one = all.iter().find(|it| it.words[0] == read.word).unwrap();
        let context = Context {
            step: "    ".into(),
            indent: String::new(),
            selection: String::new(),
            variables: HashMap::new(),
        };
        let new = expand(&one.body, &context).text;
        format!("{}{new}", &before[..read.start])
    }

    #[test]
    fn writes_code() {
        assert_eq!(
            written("list.for", true, 2023),
            "for (const auto &item : list) {\n    \n}"
        );
        assert_eq!(
            written("n.for", false, 2023),
            "for (int i = 0; i < n; i++) {\n    \n}"
        );
        assert_eq!(
            written("n.for", false, 1990),
            "for (i = 0; i < n; i++) {\n    \n}"
        );
        assert_eq!(
            written("a + 1.forr", false, 2023),
            "for (int i = (a + 1) - 1; i >= 0; i--) {\n    \n}"
        );
        assert_eq!(written("a > b.if", false, 2023), "if (a > b) {\n    \n}");
        assert_eq!(
            written("a > b.ifn", false, 2023),
            "if (!(a > b)) {\n    \n}"
        );
        assert_eq!(written("x = is(a).not", false, 2023), "x = !is(a)");
        assert_eq!(written("x.print", false, 2023), "printf(\"%d\\n\", x);");
        assert_eq!(
            written("a & b.print", true, 2023),
            "std::cout << (a & b) << '\\n';"
        );
        assert_eq!(
            written("puts(\"$1 \\\\ }\").return", false, 2023),
            "return puts(\"$1 \\\\ }\");"
        );
        assert_eq!(
            written("p.null", true, 2023),
            "if (p == nullptr) {\n    \n}"
        );
    }

    #[test]
    fn offers_only_what_fits() {
        let words = |before: &str, is_cpp| -> Vec<String> {
            let read = read(before).unwrap();
            let all = all(&read, is_cpp, 2023).into_iter();
            all.flat_map(|it| it.words).collect()
        };
        assert_eq!(words("x = a.x", false), ["not", "par", "sizeof", "cast"]);
        assert_eq!(
            words("x = a.x", true),
            ["not", "par", "sizeof", "cast", "move"]
        );
        assert!(words("a.x", false).contains(&"free".to_owned()));
        assert!(!words("a.x", true).contains(&"free".to_owned()));
    }
}
