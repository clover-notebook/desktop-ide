//! JSON as VS Code writes it.

/// Takes out what VS Code allows in its files and JSON doesn't: comments, and commas
/// before a closing bracket.
pub fn plain(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}');
    let mut plain = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    // A comma and the space after it, until it is clear what follows.
    let mut waiting: Option<String> = None;
    let mut is_text = false;
    while let Some(letter) = letters.next() {
        if is_text {
            plain.push(letter);
            match letter {
                '\\' => plain.extend(letters.next()),
                '"' => is_text = false,
                _ => {}
            }
            continue;
        }
        if letter == '/' && letters.next_if_eq(&'/').is_some() {
            while letters.next_if(|letter| *letter != '\n').is_some() {}
            continue;
        }
        if letter == '/' && letters.next_if_eq(&'*').is_some() {
            let mut last = ' ';
            for letter in letters.by_ref() {
                if last == '*' && letter == '/' {
                    break;
                }
                last = letter;
            }
            continue;
        }
        if let Some(space) = &mut waiting {
            if letter.is_whitespace() {
                space.push(letter);
                continue;
            }
            if !matches!(letter, '}' | ']') {
                plain.push(',');
            }
            plain.push_str(space);
            waiting = None;
        }
        if letter == ',' {
            waiting = Some(String::new());
            continue;
        }
        is_text = letter == '"';
        plain.push(letter);
    }
    if waiting.is_some() {
        plain.push(',');
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_is_in_texts() {
        let text = "\u{feff}{ // one\n \"a\": \"// no, /* no */ ,}\", /* two */ \"b\": [1, 2, ], }";
        let read: serde_json::Value = serde_json::from_str(&plain(text)).unwrap();
        assert_eq!(read["a"], "// no, /* no */ ,}");
        assert_eq!(read["b"][1], 2);
    }
}
