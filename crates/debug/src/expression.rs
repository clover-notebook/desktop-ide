//! What someone points at in the code, as a question for the debugger.

/// The expression that ends with the word at a byte of the line: `list->first.x`
/// when the pointer is at `x`, and `list->first` when it is at `first`.
///
/// Calls are left out, because asking must not run anything.
pub fn at(line: &str, column: usize) -> Option<&str> {
    if !line.is_char_boundary(column) || in_text(line, column) {
        return None;
    }
    let mut start = word_start(line, column);
    let end = column + line[column..].find(is_other).unwrap_or(line.len() - column);
    if start == end || line[start..].starts_with(|first: char| first.is_ascii_digit()) {
        return None;
    }
    loop {
        let before = line[..start].trim_end();
        let Some(owner) = ["->", "::", "."]
            .iter()
            .find_map(|joint| before.strip_suffix(joint))
        else {
            return Some(&line[start..end]);
        };
        let mut owner = owner.trim_end();
        while let Some(inside) = owner.strip_suffix(']') {
            let open = opening(inside)?;
            if inside[open + 1..].contains(['(', '=']) || changes(&inside[open + 1..]) {
                return None;
            }
            owner = inside[..open].trim_end();
        }
        let begin = word_start(owner, owner.len());
        if begin == owner.len() {
            // `::name` is the global one. Everything else is a call or a cast.
            let is_global = before.ends_with("::") && !owner.ends_with([')', '>']);
            return is_global.then(|| &line[before.len() - 2..end]);
        }
        start = begin;
    }
}

fn is_other(letter: char) -> bool {
    !letter.is_alphanumeric() && letter != '_'
}

fn word_start(line: &str, at: usize) -> usize {
    line[..at]
        .char_indices()
        .rev()
        .take_while(|(_, letter)| !is_other(*letter))
        .last()
        .map_or(at, |(start, _)| start)
}

fn changes(index: &str) -> bool {
    index.contains("++") || index.contains("--")
}

/// The `[` that belongs to a `]` just after this text.
fn opening(text: &str) -> Option<usize> {
    let mut depth = 0;
    for (at, letter) in text.char_indices().rev() {
        match letter {
            ']' => depth += 1,
            '[' if depth == 0 => return Some(at),
            '[' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Whether this place is in a string or a comment.
fn in_text(line: &str, column: usize) -> bool {
    let mut quote = None;
    let mut letters = line[..column].chars().peekable();
    while let Some(letter) = letters.next() {
        match (quote, letter) {
            (Some(_), '\\') => drop(letters.next()),
            (Some(open), _) if open == letter => quote = None,
            (None, '"' | '\'') => quote = Some(letter),
            (None, '/') if letters.peek() == Some(&'/') => return true,
            _ => {}
        }
    }
    quote.is_some()
}

#[cfg(test)]
mod tests {
    /// `|` is the pointer.
    fn at(marked: &str) -> Option<String> {
        let column = marked.find('|').unwrap();
        super::at(&marked.replace('|', ""), column).map(str::to_owned)
    }

    #[test]
    fn finds_what_someone_points_at() {
        let some = |marked, wanted: &str| assert_eq!(at(marked).as_deref(), Some(wanted));
        some("  to|tal = 1;", "total");
        some("list->first.|x + 1", "list->first.x");
        some("list->fir|st.x", "list->first");
        some("a = grid[i + b[0]][2].h|é;", "grid[i + b[0]][2].hé");
        some("f(co|unt)", "count");
        some("std::n|pos", "std::npos");
        some("x = ::to|tal", "::total");
        some("\"a\" + na|me", "name");
    }

    #[test]
    fn leaves_the_rest_alone() {
        for marked in [
            "a = 4|2;",
            " | ",
            "\"in te|xt\"",
            "x; // no|te",
            "get().si|ze",
            "a[i++].x|y",
            "a[f(1)].x|y",
        ] {
            assert_eq!(at(marked), None, "{marked}");
        }
    }
}
