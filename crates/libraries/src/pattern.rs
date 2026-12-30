//! Names of files with `*` for a part of a name and `**` for any folders.

pub fn fits(pattern: &str, path: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = path.split('/').collect();
    folders_fit(&pattern, &path)
}

pub fn any_fits(patterns: &[String], path: &str) -> bool {
    patterns.iter().any(|pattern| fits(pattern, path))
}

/// Whether a file can fit both patterns.
pub fn may_share(one: &str, other: &str) -> bool {
    let mut letters = (one.chars(), other.chars());
    match (letters.0.next(), letters.1.next()) {
        (None, None) => true,
        (Some('*'), _) if may_share(letters.0.as_str(), other) => true,
        (_, Some('*')) if may_share(one, letters.1.as_str()) => true,
        (Some('*'), Some(_)) => may_share(one, letters.1.as_str()),
        (Some(_), Some('*')) => may_share(letters.0.as_str(), other),
        (Some(left), Some(right)) if left == right => {
            may_share(letters.0.as_str(), letters.1.as_str())
        }
        _ => false,
    }
}

fn folders_fit(pattern: &[&str], path: &[&str]) -> bool {
    match (pattern, path) {
        ([], []) => true,
        (["**"], _) => true,
        (["**", rest @ ..], _) => {
            (0..=path.len()).any(|skipped| folders_fit(rest, &path[skipped..]))
        }
        ([first, pattern @ ..], [name, path @ ..]) => {
            name_fits(first, name) && folders_fit(pattern, path)
        }
        _ => false,
    }
}

fn name_fits(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((start, rest)) => name.strip_prefix(start).is_some_and(|left| {
            // Every end that the star could reach.
            let ends = left.char_indices().map(|(at, _)| at).chain([left.len()]);
            ends.into_iter().any(|at| name_fits(rest, &left[at..]))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::fits;

    #[test]
    fn knows_stars() {
        assert!(fits("src/*.c", "src/list.c"));
        assert!(!fits("src/*.c", "src/deep/list.c"));
        assert!(!fits("src/*.c", "src/list.cpp"));
        assert!(fits("src/**/*.c", "src/list.c"));
        assert!(fits("src/**/*.c", "src/a/b/list.c"));
        assert!(fits("src/**", "src/a/é.h"));
        assert!(fits("imgui*.cpp", "imgui.cpp") && fits("*e*.h", "eye.h"));
        assert!(!fits("LICENSE", "docs/LICENSE"));
    }
}
