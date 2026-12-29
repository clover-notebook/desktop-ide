//! The program that explains source files. Its translations have the texts of its
//! comments, with an `@` between them, so that the code is the same in every language.

use clover_words::Language;

const PROGRAM: &str = include_str!("../assets/tutorial.c");

fn translation(language: Language) -> Option<&'static str> {
    use Language::*;
    Some(match language {
        English => return None,
        French => include_str!("../assets/tutorial/fr.txt"),
        Spanish => include_str!("../assets/tutorial/es.txt"),
        Italian => include_str!("../assets/tutorial/it.txt"),
        German => include_str!("../assets/tutorial/de.txt"),
        Portuguese => include_str!("../assets/tutorial/pt.txt"),
        Russian => include_str!("../assets/tutorial/ru.txt"),
        Chinese => include_str!("../assets/tutorial/zh.txt"),
        Japanese => include_str!("../assets/tutorial/ja.txt"),
        Korean => include_str!("../assets/tutorial/ko.txt"),
        Arabic => include_str!("../assets/tutorial/ar.txt"),
    })
}

/// `keys` has the shortcuts that the text names, such as `("{run}", "F8")`.
pub fn program(language: Language, keys: &[(&str, &str)]) -> String {
    let mut text = translation(language).map_or_else(|| PROGRAM.to_owned(), with_code);
    for (name, keys) in keys {
        text = text.replace(name, keys);
    }
    text
}

fn with_code(translation: &str) -> String {
    let mut texts = translation.split("\n@\n");
    let mut lines: Vec<String> = Vec::new();
    let mut in_comment = false;
    for line in PROGRAM.lines() {
        let place = &line[..line.len() - line.trim_start().len()];
        match line.trim() {
            "/*" => {
                in_comment = true;
                lines.push(line.to_owned());
                for text in texts.next().unwrap_or_default().lines() {
                    let text = format!("{place}  {text}");
                    lines.push(text.trim_end().to_owned());
                }
            }
            "*/" => {
                in_comment = false;
                lines.push(line.to_owned());
            }
            _ if in_comment => {}
            _ => lines.push(line.to_owned()),
        }
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    /// The text without what is in comments.
    fn code(text: &str) -> String {
        let parts = text.split("/*").enumerate();
        let parts = parts.map(|(at, part)| match at {
            0 => part,
            _ => part.split_once("*/").expect("the comment ends").1,
        });
        parts.collect()
    }

    #[test]
    fn has_the_same_code_in_every_language() {
        for language in Language::ALL {
            let text = program(language, &[]);
            assert_eq!(code(&text), code(PROGRAM), "{language:?}");
            if let Some(translation) = translation(language) {
                let texts = translation.split("\n@\n").count();
                assert_eq!(texts, PROGRAM.matches("/*").count(), "{language:?}");
            }
            for name in ["{run}", "{stop}", "{checked}", "{search}"] {
                assert_eq!(text.matches(name).count(), 1, "{name} in {language:?}");
            }
        }
        assert_eq!(with_code("A\n@\nB").lines().nth(1), Some("  A"));
    }
}
