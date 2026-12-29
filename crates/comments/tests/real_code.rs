//! Which words of real code are marked, to see whether the marks are worth something:
//!   CLOVER_CODE=folder cargo test -p clover-comments --test real_code -- --ignored --nocapture

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use clover_comments::spelling::{Language, Speller};
use clover_project::todos::Comments;

fn files(folder: &Path, all: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, all);
        } else {
            all.push(path);
        }
    }
}

#[test]
#[ignore = "needs a folder with code"]
fn lists_what_it_marks() {
    let start = Instant::now();
    let speller = Speller::new(&[Language::English, Language::British]);
    println!("dictionaries: {:?}", start.elapsed());
    let mut all = Vec::new();
    files(Path::new(&std::env::var("CLOVER_CODE").unwrap()), &mut all);
    let mut found: HashMap<String, (usize, String)> = HashMap::new();
    let (mut bytes, mut slowest) = (0, Default::default());
    for path in all {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let start = Instant::now();
        let marks = match Comments::of(&path) {
            Some(comments) => speller.in_comments(&text, &comments.ranges(&text), &HashSet::new()),
            None if path.extension().is_some_and(|it| it == "md") => {
                speller.in_markdown(&text, &HashSet::new())
            }
            None => continue,
        };
        slowest = std::cmp::max(slowest, (start.elapsed(), text.len()));
        bytes += text.len();
        for mark in marks {
            let line = text[..mark.start].matches('\n').count() + 1;
            let place = format!("{}:{line}", path.display());
            found.entry(text[mark].to_owned()).or_insert((0, place)).0 += 1;
        }
    }
    println!("{bytes} bytes, the slowest file {slowest:?}");
    let mut found: Vec<_> = found.into_iter().collect();
    found.sort_by_key(|(word, (count, _))| (std::cmp::Reverse(*count), word.clone()));
    println!("{} different words", found.len());
    for (word, (count, place)) in found {
        println!("{count} {word} {place}");
    }
}
