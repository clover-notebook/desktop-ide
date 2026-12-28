//! Who wrote each line of a file.

use std::collections::HashMap;

use crate::program::{Problem, Repository};

/// The commit that a line comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    pub commit: String,
    pub author: String,
    /// In seconds since 1970.
    pub when: i64,
    pub subject: String,
    /// The person at this computer wrote it.
    pub is_mine: bool,
}

/// The origins of all lines of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origins {
    known: Vec<Origin>,
    /// Which one each line has.
    lines: Vec<usize>,
}

impl Origins {
    pub fn of(&self, line: usize) -> Option<&Origin> {
        self.known.get(*self.lines.get(line)?)
    }
}

impl Repository {
    /// The file has this name in this commit.
    pub fn origins(&self, commit: &str, name: &str) -> Result<Origins, Problem> {
        let answer = self.run(&["blame", "--porcelain", commit, "--", name])?;
        // Without an address, nobody is recognized.
        let me = self.text(&["config", "user.email"]).unwrap_or_default();
        Ok(read(&String::from_utf8_lossy(&answer), &me))
    }
}

/// Each line comes with the id of its commit, and with the rest only the first time.
fn read(answer: &str, me: &str) -> Origins {
    let mut origins = Origins::default();
    let mut places = HashMap::new();
    let mut place = 0;
    let mut is_start = true;
    for line in answer.split('\n') {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        if is_start {
            if word.is_empty() {
                break;
            }
            place = *places.entry(word).or_insert_with(|| {
                origins.known.push(Origin {
                    commit: word.to_owned(),
                    ..Origin::default()
                });
                origins.known.len() - 1
            });
            is_start = false;
            continue;
        }
        if line.starts_with('\t') {
            origins.lines.push(place);
            is_start = true;
            continue;
        }
        let origin = &mut origins.known[place];
        match word {
            "author" => origin.author = rest.to_owned(),
            "author-mail" => {
                let address = rest.trim_matches(['<', '>']);
                origin.is_mine = !me.is_empty() && address.eq_ignore_ascii_case(me);
            }
            "author-time" => origin.when = rest.parse().unwrap_or(0),
            "summary" => origin.subject = rest.to_owned(),
            _ => {}
        }
    }
    origins
}
