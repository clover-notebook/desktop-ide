/// Splits arguments as a terminal does, with quotes and backslashes. A backslash
/// only escapes a quote, a space or itself, so that paths of Windows survive.
use clover_words::t;
pub fn split(text: &str) -> Result<Vec<String>, String> {
    let mut arguments = Vec::new();
    let mut current: Option<String> = None;
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        match (char, quote) {
            (char, Some(open)) if char == open => quote = None,
            ('\'' | '"', None) => {
                quote = Some(char);
                current.get_or_insert_default();
            }
            ('\\', None | Some('"')) if matches!(chars.peek(), Some('"' | '\\' | '\'' | ' ')) => {
                current.get_or_insert_default().extend(chars.next());
            }
            (char, None) if char.is_whitespace() => arguments.extend(current.take()),
            (char, _) => current.get_or_insert_default().push(char),
        }
    }
    if let Some(quote) = quote {
        return Err(t!(
            "The arguments have a {quote} that is never closed.",
            quote
        ));
    }
    arguments.extend(current);
    Ok(arguments)
}

/// The opposite of `split`.
pub fn join<'a>(arguments: impl IntoIterator<Item = &'a str>) -> String {
    let quote = |argument: &str| {
        let plain = |char: char| !char.is_whitespace() && !"'\"\\".contains(char);
        if !argument.is_empty() && argument.chars().all(plain) {
            argument.to_owned()
        } else {
            let argument = argument.replace('\\', r"\\").replace('"', "\\\"");
            format!("\"{argument}\"")
        }
    };
    arguments
        .into_iter()
        .map(quote)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::{join, split};

    #[test]
    fn splits_like_a_terminal() {
        let cases: [(&str, &[&str]); 6] = [
            ("", &[]),
            ("  --size 20\t", &["--size", "20"]),
            (r#"'a b' "c \"d\"" e\ f"#, &["a b", "c \"d\"", "e f"]),
            (r#"'' x"y"z"#, &["", "xyz"]),
            (r"C:\Users\me\file.txt", &[r"C:\Users\me\file.txt"]),
            (r"'a\b'", &[r"a\b"]),
        ];
        for (text, expected) in cases {
            assert_eq!(split(text).unwrap(), expected, "{text}");
        }
        assert!(split("'open").is_err());
    }

    #[test]
    fn joins_what_it_splits() {
        let arguments = [
            "plain",
            "",
            "a b",
            "it's",
            r#"say "hi""#,
            r"C:\x\",
            r"\ \' é",
        ];
        assert_eq!(split(&join(arguments)).unwrap(), arguments);
        assert_eq!(join(["-n", "3"]), "-n 3");
    }
}
