//! Which values are shown beside which lines of code.

use std::collections::HashSet;

/// Further up in a long function, values help less than they distract.
const MOST_LINES: usize = 200;
/// More on one line would run out of the window.
const MOST_ON_A_LINE: usize = 3;
const LONGEST_LINE: usize = 70;
const LONGEST_VALUE: usize = 40;

/// A variable and its value, as they are shown.
pub struct Known<'a> {
    pub name: &'a str,
    pub value: String,
    pub declared_at: Option<u32>,
}

/// Whether a line is about to give a variable its first value, so that what it
/// has now means nothing. Loops come back to such a line, and a parameter has its
/// value from the start.
pub fn is_being_made(line: &str, name: &str) -> bool {
    let words = line.trim_start();
    let is_loop = ["for", "while", "if", "switch"].iter().any(|word| {
        let after = words.strip_prefix(word);
        after.is_some_and(|rest| !rest.starts_with(|next: char| next.is_alphanumeric()))
    });
    let is_of_name = |letter: char| letter.is_alphanumeric() || letter == '_';
    !is_loop
        && line.match_indices(name).any(|(at, _)| {
            let rest = &line[at + name.len()..];
            let is_whole = !line[..at].ends_with(is_of_name) && !rest.starts_with(is_of_name);
            let next = rest.trim_start();
            is_whole && next.starts_with(['=', '{', '(', ';', '[']) && !next.starts_with("==")
        })
}

/// The words beside each line, with lines counted from 1. The program stopped at
/// `line`, so later lines have not run yet and get none.
pub fn beside(source: &str, line: u32, known: &[Known]) -> Vec<(u32, String)> {
    let lines: Vec<_> = source.lines().take(line as usize).collect();
    // Above its first variable, the code belongs to another function.
    let first = known.iter().filter_map(|known| known.declared_at).min();
    let first = first.unwrap_or(line).min(line) as usize;
    let first = first.max(lines.len().saturating_sub(MOST_LINES)).max(1);
    let mut found = Vec::new();
    let mut in_comment = false;
    for (index, text) in lines.iter().enumerate() {
        let names = names(text, &mut in_comment);
        let number = index + 1;
        if number < first {
            continue;
        }
        let mut seen = HashSet::new();
        let values = names
            .into_iter()
            .filter(|name| seen.insert(*name))
            .filter_map(|name| {
                // The last one with a name is the innermost, which the code means.
                let mut all = known.iter().rev().filter(|known| known.name == name);
                all.find(|known| known.declared_at.is_none_or(|at| at as usize <= number))
            })
            .filter(|known| {
                known.declared_at != Some(line)
                    || !is_being_made(lines[line as usize - 1], known.name)
            })
            .take(MOST_ON_A_LINE)
            .map(|known| format!("{} = {}", known.name, short(&known.value)))
            .scan(0, |length, value| {
                let is_first = *length == 0;
                *length += value.chars().count();
                (is_first || *length <= LONGEST_LINE).then_some(value)
            })
            .collect::<Vec<_>>();
        if !values.is_empty() {
            found.push((number as u32, values.join("   ")));
        }
    }
    found
}

fn short(value: &str) -> String {
    let value = value.replace('\n', " ");
    match value.char_indices().nth(LONGEST_VALUE) {
        Some((end, _)) => format!("{}…", &value[..end]),
        None => value,
    }
}

/// The names in a line that can be variables: not in texts or comments, and not
/// the parts of something else, as `x` is in `point.x`.
fn names<'a>(line: &'a str, in_comment: &mut bool) -> Vec<&'a str> {
    let bytes = line.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    let mut before = "";
    while at < bytes.len() {
        let rest = &line[at..];
        if *in_comment {
            match rest.find("*/") {
                Some(end) => {
                    *in_comment = false;
                    at += end + 2;
                }
                None => return found,
            }
            continue;
        }
        if rest.starts_with("//") {
            return found;
        }
        if rest.starts_with("/*") {
            *in_comment = true;
            at += 2;
            continue;
        }
        let Some(letter) = rest.chars().next() else {
            break;
        };
        if letter == '"' || letter == '\'' {
            at += 1;
            while at < bytes.len() && bytes[at] != letter as u8 {
                at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
            // Behind a backslash can be a letter of several bytes.
            at = (at + 1).min(bytes.len());
            while !line.is_char_boundary(at) {
                at += 1;
            }
            before = "";
            continue;
        }
        if letter.is_alphanumeric() || letter == '_' {
            let length = rest
                .find(|letter: char| !letter.is_alphanumeric() && letter != '_')
                .unwrap_or(rest.len());
            let is_part = before.ends_with('.') || before.ends_with("->") || before.ends_with("::");
            let is_number = letter.is_ascii_digit();
            if !is_part && !is_number {
                found.push(&rest[..length]);
            }
            at += length;
            before = "";
            continue;
        }
        if !letter.is_whitespace() {
            let start = at - before.len();
            before = &line[start..at + letter.len_utf8()];
        }
        at += letter.len_utf8();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_a_line_is_about_to_make() {
        assert!(is_being_made("    double far = root(x);", "far"));
        assert!(is_being_made("std::vector<int> list{1, 2};", "list"));
        assert!(is_being_made("int marks[4], sum;", "marks"));
        assert!(is_being_made("int marks[4], sum;", "sum"));
        // It comes back here with a value.
        assert!(!is_being_made("for (int i = 0; i < 5; i++) {", "i"));
        assert!(is_being_made("format f = 1;", "f"));
        // A parameter.
        assert!(!is_being_made("int twice(int a) { return a * 2; }", "a"));
        assert!(!is_being_made("return a == b;", "a"));
    }

    #[test]
    fn finds_names() {
        let mut comment = false;
        assert_eq!(
            names("p.x += été * v->y; // z", &mut comment),
            ["p", "été", "v"]
        );
        assert_eq!(names("f(\"a \\\" b\", 'é', 3x) /* c", &mut comment), ["f"]);
        assert!(comment);
        assert_eq!(names("d */ e = std::f", &mut comment), ["e", "std"]);
        assert!(!comment);
        assert_eq!(names("\"\\é", &mut comment), [""; 0]);
    }

    #[test]
    fn shows_values_beside_their_lines() {
        let source =
            "int n;\nint twice(int n) {\n    int r = n * 2;\n    r = r + r;\n    return r;\n}";
        let known = |name, value: &str, at| Known {
            name,
            value: value.into(),
            declared_at: Some(at),
        };
        let all = [known("n", "4", 2), known("r", "8", 3)];
        assert_eq!(
            beside(source, 4, &all),
            [
                (2, "n = 4".into()),
                (3, "r = 8   n = 4".into()),
                (4, "r = 8".into())
            ]
        );
        assert_eq!(beside(source, 4, &[]), []);
        // One that hides another, and a long value.
        let long = "x".repeat(50);
        let all = [known("n", "1", 2), known("n", &long, 3)];
        let found = beside(source, 3, &all);
        assert_eq!(found[0], (2, "n = 1".into()));
        assert!(found[1].1.ends_with("x…"));
    }
}
