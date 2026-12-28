//! Reads C and C++ as words, without knowing what they mean.

use std::iter::Peekable;
use std::str::Chars;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Word {
    Name(String),
    Text(String),
    Sign(char),
    /// What follows `#`, without line breaks that were taken back.
    Order(String),
}

/// The words with their lines, counted from 1.
pub fn read(code: &str) -> Vec<(Word, u32)> {
    let mut reader = Reader {
        rest: code.chars().peekable(),
        line: 1,
    };
    let mut words = Vec::new();
    let mut is_start = true;
    while let Some(letter) = reader.next() {
        let line = reader.line;
        let word = match letter {
            '\n' => {
                is_start = true;
                continue;
            }
            letter if letter.is_whitespace() => continue,
            '/' if reader.rest.peek() == Some(&'/') => {
                reader.until_line_ends();
                continue;
            }
            '/' if reader.rest.peek() == Some(&'*') => {
                reader.next();
                let mut last = ' ';
                while let Some(letter) = reader.next() {
                    if (last, letter) == ('*', '/') {
                        break;
                    }
                    last = letter;
                }
                continue;
            }
            '#' if is_start => Word::Order(reader.until_line_ends()),
            '"' => Word::Text(reader.text('"')),
            '\'' => {
                reader.text('\'');
                Word::Sign('\'')
            }
            letter if letter == '_' || letter.is_alphanumeric() => {
                let mut name = String::from(letter);
                while let Some(&next) = reader.rest.peek() {
                    let is_part = next == '_' || next.is_alphanumeric();
                    // 1'000'000 is one number.
                    let is_gap = next == '\'' && letter.is_ascii_digit();
                    if !is_part && !is_gap {
                        break;
                    }
                    name.push(next);
                    reader.next();
                }
                if name.ends_with('R') && name.len() < 4 && reader.rest.peek() == Some(&'"') {
                    reader.next();
                    Word::Text(reader.raw_text())
                } else {
                    Word::Name(name)
                }
            }
            sign => Word::Sign(sign),
        };
        is_start = false;
        match (words.last_mut(), word) {
            // Texts beside each other are one.
            (Some((Word::Text(first), _)), Word::Text(second)) => first.push_str(&second),
            (_, word) => words.push((word, line)),
        }
    }
    words
}

struct Reader<'a> {
    rest: Peekable<Chars<'a>>,
    line: u32,
}

impl Reader<'_> {
    fn next(&mut self) -> Option<char> {
        let letter = self.rest.next()?;
        if letter == '\n' {
            self.line += 1;
        }
        Some(letter)
    }

    /// Leaves the end of the line there.
    fn until_line_ends(&mut self) -> String {
        let mut text = String::new();
        while let Some(&letter) = self.rest.peek() {
            if letter == '\n' {
                if !text.trim_end_matches('\r').ends_with('\\') {
                    break;
                }
                text.truncate(text.trim_end_matches('\r').len() - 1);
            }
            self.next();
            text.push(letter);
        }
        text
    }

    fn text(&mut self, end: char) -> String {
        let mut text = String::new();
        // A text can't go over the end of its line.
        while let Some(&letter) = self.rest.peek() {
            if letter == '\n' {
                break;
            }
            self.next();
            if letter == end {
                break;
            }
            if letter != '\\' {
                text.push(letter);
                continue;
            }
            match self.next() {
                Some('n') => text.push('\n'),
                Some('t') => text.push('\t'),
                Some('\n') | None => {}
                Some('\r') => {
                    self.next();
                }
                Some(letter) => text.push(letter),
            }
        }
        text
    }

    fn raw_text(&mut self) -> String {
        let mut end = String::from(")");
        while let Some(letter) = self.next() {
            if letter == '(' {
                break;
            }
            end.push(letter);
            if end.len() > 20 {
                return String::new();
            }
        }
        end.push('"');
        let mut text = String::new();
        while let Some(letter) = self.next() {
            text.push(letter);
            if text.ends_with(&end) {
                text.truncate(text.len() - end.len());
                break;
            }
        }
        text
    }
}
