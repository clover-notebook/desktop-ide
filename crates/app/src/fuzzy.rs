//! Finds names by a few of their letters, as in "wcpp" for `world.cpp`.

/// More than any part of a name can get.
const WHOLE: i32 = 1 << 20;

/// How well `name` fits, or `None` if a letter is missing. More is better.
pub fn score(query: &str, name: &str) -> Option<i32> {
    // Most names of a large project end here, after each letter that someone types.
    let mut rest = name.chars().map(fold);
    let mut wanted = query.chars().filter(|it| !it.is_whitespace()).map(fold);
    if !wanted.all(|letter| rest.any(|it| it == letter)) {
        return None;
    }
    let letters: Vec<char> = name.chars().collect();
    let lower: Vec<char> = letters.iter().map(|&letter| fold(letter)).collect();
    let query: Vec<char> = query
        .chars()
        .filter(|letter| !letter.is_whitespace())
        .map(fold)
        .collect();
    if query.is_empty() {
        return Some(0);
    }
    // Who writes a whole name means it, also if another one has its letters closer.
    let whole = if query
        .iter()
        .eq(lower.iter().filter(|it| !it.is_whitespace()))
    {
        WHOLE
    } else {
        0
    };
    // The best start is rarely the first one: "main" in "domain/main.c".
    let starts = (0..lower.len()).filter(|&at| lower[at] == query[0]);
    starts
        .filter_map(|start| from(start, &query, &letters, &lower))
        .max()
        .map(|score| score + whole)
}

fn fold(letter: char) -> char {
    match letter {
        '\\' => '/',
        letter if letter.is_ascii() => letter.to_ascii_lowercase(),
        letter => letter.to_lowercase().next().unwrap_or(letter),
    }
}

fn from(start: usize, query: &[char], letters: &[char], lower: &[char]) -> Option<i32> {
    let (mut score, mut at) = (0, start);
    let mut before = None;
    for &wanted in query {
        let found = (at..lower.len()).find(|&index| lower[index] == wanted)?;
        let begins_word = found == 0
            || !letters[found - 1].is_alphanumeric()
            || letters[found].is_uppercase() && letters[found - 1].is_lowercase();
        score += 1;
        if begins_word {
            score += 8;
        }
        if before.is_some_and(|before| before + 1 == found) {
            score += 10;
        }
        before = Some(found);
        at = found + 1;
    }
    // Of two equal ones, the shorter name is meant.
    Some(score * 16 - lower.len().min(200) as i32)
}

/// The best ones first.
pub fn sort<T>(query: &str, items: impl Iterator<Item = T>, name: impl Fn(&T) -> &str) -> Vec<T> {
    sort_by(items, |item| score(query, name(item)))
}

/// The same for things with a score of their own.
pub fn sort_by<T>(items: impl Iterator<Item = T>, score: impl Fn(&T) -> Option<i32>) -> Vec<T> {
    let mut found: Vec<(i32, T)> = items
        .filter_map(|item| Some((score(&item)?, item)))
        .collect();
    found.sort_by_key(|(score, _)| -score);
    found.into_iter().map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn finds_what_is_meant() {
        let names = [
            "src/domain/list.c",
            "src/main.c",
            "src/world.cpp",
            "été/Zoom.h",
        ];
        let best = |query| {
            sort(query, names.iter(), |name| name)
                .first()
                .copied()
                .copied()
        };
        assert_eq!(best("main"), Some("src/main.c"));
        assert_eq!(best("wcpp"), Some("src/world.cpp"));
        assert_eq!(best("ÉTÉ zoom"), Some("été/Zoom.h"));
        assert_eq!(best("src\\w"), Some("src/world.cpp"));
        assert_eq!(best("xyz"), None);
        assert!(score("to do", "To do") > score("to do", "xcb/TODO_v1.md"));
        assert_eq!(sort("", names.iter(), |name| name).len(), names.len());
    }
}
