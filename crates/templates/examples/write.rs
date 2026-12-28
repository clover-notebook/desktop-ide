//! Writes a new project into a folder, to look at it:
//!
//!     cargo run -p clover-templates --example write -- game cpp cmake /tmp/game

use std::path::PathBuf;

use clover_templates::{Kind, Wish, files, write};
use clover_toolchain::language::Language;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let has = |word: &str| words.iter().any(|given| given == word);
    let kinds = [
        ("program", Kind::Program),
        ("game", Kind::Game),
        ("app", Kind::App),
        ("library", Kind::Library),
        ("notebook", Kind::Notebook),
    ];
    let kind = kinds.iter().find(|(word, _)| has(word));
    let folder = PathBuf::from(words.last().expect("the folder comes last"));
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let wish = Wish {
        kind: kind.map_or(Kind::Program, |(_, kind)| *kind),
        name: name.into_owned(),
        language: if has("cpp") {
            Language::Cpp
        } else {
            Language::C
        },
        has_example: !has("plain"),
        has_tests: !has("untested"),
        uses_cmake: has("cmake"),
        c_standard: Default::default(),
        cpp_standard: Default::default(),
    };
    let first = write(&folder, &files(&wish)).expect("the folder has to be new");
    println!("{}", first.display());
}
