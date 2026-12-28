//! Where a new file for tests goes.

use std::path::{Path, PathBuf};

/// Beside most of the other tests and called like them. `others` are their files,
/// `tested` is what the test is about, and `ending` has no dot.
pub fn new_file(root: &Path, tested: Option<&Path>, others: &[&Path], ending: &str) -> PathBuf {
    let mut folders: Vec<&Path> = others.iter().filter_map(|path| path.parent()).collect();
    folders.sort();
    let most = folders.chunk_by(|a, b| a == b).max_by_key(|it| it.len());
    let folder = most.map_or_else(|| root.join("tests"), |it| it[0].to_owned());
    let stem = |path: &Path| Some(path.file_stem()?.to_str()?.to_owned());
    let others: Vec<String> = others.iter().filter_map(|path| stem(path)).collect();
    let count = |is_so: fn(&str) -> bool| others.iter().filter(|it| is_so(it)).count();
    let after = count(|stem| stem.ends_with("_test"));
    let capital = count(|stem| stem.ends_with("Test"));
    let before = count(|stem| stem.starts_with("test_"));
    let name = match tested.and_then(stem) {
        Some(stem) if capital > after.max(before) => format!("{stem}Test"),
        Some(stem) if after > before => format!("{stem}_test"),
        Some(stem) => format!("test_{stem}"),
        None => "test".into(),
    };
    let first = folder.join(format!("{name}.{ending}"));
    let next = (2..).map(|number| folder.join(format!("{name}_{number}.{ending}")));
    let mut free = std::iter::once(first).chain(next);
    free.find(|path| !path.exists()).unwrap_or(folder)
}

/// The file whose tests are about `tested`, by its name.
pub fn of_tested<'a>(tested: &Path, others: &[&'a Path]) -> Option<&'a Path> {
    let stem = |path: &Path| Some(path.file_stem()?.to_str()?.to_ascii_lowercase());
    let wanted = stem(tested)?;
    let is_about = |path: &&&Path| {
        let Some(stem) = stem(path) else {
            return false;
        };
        let parts = [stem.strip_prefix("test"), stem.strip_suffix("test")];
        let rests = parts.into_iter().chain([stem.strip_suffix("tests")]);
        let mut names = rests.flatten().map(|it| it.trim_matches(['_', '-', '.']));
        stem == wanted || names.any(|name| name == wanted)
    };
    others.iter().find(is_about).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_other_tests() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let place = |tested: Option<&str>, others: &[&str]| {
            let others: Vec<_> = others.iter().map(|path| root.join(path)).collect();
            let others: Vec<_> = others.iter().map(PathBuf::as_path).collect();
            let place = new_file(root, tested.map(Path::new), &others, "cpp");
            let place = place.strip_prefix(root).unwrap().to_str().unwrap();
            place.replace('\\', "/")
        };
        assert_eq!(place(None, &[]), "tests/test.cpp");
        assert_eq!(place(Some("src/list.c"), &[]), "tests/test_list.cpp");
        let others = ["src/a_test.cpp", "src/b_test.cpp", "old/test_c.cpp"];
        assert_eq!(place(Some("src/list.c"), &others), "src/list_test.cpp");
        assert_eq!(
            place(Some("List.cpp"), &["unit/ATest.cpp"]),
            "unit/ListTest.cpp"
        );
        std::fs::create_dir(root.join("tests")).unwrap();
        std::fs::write(root.join("tests/test.cpp"), "").unwrap();
        assert_eq!(place(None, &[]), "tests/test_2.cpp");
    }

    #[test]
    fn finds_the_tests_of_a_file() {
        let others = ["t/test_words.c", "t/lists_test.cpp", "t/PageTests.cpp"].map(Path::new);
        let of = |tested: &str| of_tested(Path::new(tested), &others);
        assert_eq!(of("src/words.h"), Some(others[0]));
        assert_eq!(of("src/lists.cpp"), Some(others[1]));
        assert_eq!(of("Page.cpp"), Some(others[2]));
        assert_eq!(of("word.c"), None);
    }
}
