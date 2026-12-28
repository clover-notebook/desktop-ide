//! Splits a line of a shell into its commands and their words, as far as recipes of
//! Makefiles need it. Nothing is run.

/// Words that only group commands.
const GROUPING: [&str; 9] = ["{", "}", "(", ")", "then", "else", "do", "if", "!"];

/// Each command of a line, without what comes before it, such as `VALUE=1`.
pub fn commands(line: &str) -> Vec<Vec<String>> {
    let mut commands = Vec::new();
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\'' => {
                let word = word.get_or_insert_default();
                word.extend(letters.by_ref().take_while(|&letter| letter != '\''));
            }
            '"' => {
                let word = word.get_or_insert_default();
                while let Some(letter) = letters.next() {
                    match letter {
                        '"' => break,
                        '\\' if letters.peek().is_some_and(|next| "\"\\$`".contains(*next)) => {
                            word.extend(letters.next());
                        }
                        _ => word.push(letter),
                    }
                }
            }
            // On Windows, people also write backslashes between folders.
            '\\' if cfg!(windows)
                && letters
                    .peek()
                    .is_some_and(|next| next.is_alphanumeric() || *next == '.') =>
            {
                word.get_or_insert_default().push('\\');
            }
            '\\' => word.get_or_insert_default().extend(letters.next()),
            '#' if word.is_none() => break,
            ';' | '|' | '&' | '\n' => {
                words.extend(word.take());
                commands.push(std::mem::take(&mut words));
            }
            letter if letter.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    commands.push(words);
    for words in &mut commands {
        let is_before = |word: &String| GROUPING.contains(&word.as_str()) || is_value(word);
        let count = words.iter().take_while(|word| is_before(word)).count();
        words.drain(..count);
        // What goes to a file is no word of the command.
        if let Some(at) = words.iter().position(|word| is_redirection(word)) {
            words.truncate(at);
        }
    }
    commands.retain(|words| !words.is_empty());
    commands
}

/// Such as `LANG=C` before a command.
fn is_value(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
    })
}

fn is_redirection(word: &str) -> bool {
    let word = word.trim_start_matches(|letter: char| letter.is_ascii_digit());
    word.starts_with(['>', '<'])
}

/// Writes a command so that a shell would read the same words.
pub fn join(words: &[String]) -> String {
    let words = words.iter().map(|word| {
        let is_plain = |letter: char| letter.is_alphanumeric() || "-_=+./:,@%".contains(letter);
        if !word.is_empty() && word.chars().all(is_plain) {
            return word.clone();
        }
        format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
    });
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_lines_of_recipes() {
        let all = |line: &str| {
            let all = commands(line).into_iter();
            all.map(|words| words.join("|")).collect::<Vec<_>>()
        };
        assert_eq!(
            all("mkdir -p out && gcc -DNAME='\"a b\"' -c \"été 2.c\" -o out/a.o"),
            ["mkdir|-p|out", "gcc|-DNAME=\"a b\"|-c|été 2.c|-o|out/a.o"]
        );
        assert_eq!(
            all("cd lib; LANG=C cc a\\ b.c >log 2>&1"),
            ["cd|lib", "cc|a b.c", "1"]
        );
        assert_eq!(
            all("if test -d x; then cc a.c; fi # why"),
            ["test|-d|x", "cc|a.c", "fi"]
        );
        assert_eq!(all("cc -DTEXT=\"\\\"x\\\"\" a.c"), ["cc|-DTEXT=\"x\"|a.c"]);
        assert!(all("  # only words").is_empty());
    }

    #[test]
    fn joins_what_it_splits() {
        let words = ["cc", "-DA=\"b c\"", "été 2.c", "", "a\\b"].map(str::to_owned);
        assert_eq!(commands(&join(&words)), [words.to_vec()]);
    }
}
