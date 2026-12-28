//! What the app has to know when it builds a program of a Makefile by itself: for the
//! checks, the safe box, or a debugger that the Makefile didn't think of.

use std::path::Path;

use clover_cmake::model::{Model, Target};
use clover_toolchain::options::{CStandard, CppStandard, Options, Ready};
use clover_toolchain::paths::joined;

use crate::shell;

/// Adds what the commands for the files of `target` say about the code. How much is
/// optimized or warned about stays as someone chose it in the app.
pub fn add_options(model: &Model, target: &Target, options: &mut Options) {
    for source in &target.sources {
        let is_it = |entry: &&serde_json::Value| {
            entry["file"]
                .as_str()
                .is_some_and(|it| Path::new(it) == source)
        };
        let Some(entry) = model.commands.iter().find(is_it) else {
            continue;
        };
        let folder = Path::new(entry["directory"].as_str().unwrap_or_default());
        let command = shell::commands(entry["command"].as_str().unwrap_or_default());
        for words in command {
            add(&words, folder, options);
        }
    }
    let own = target.sources.iter().filter(|source| source.is_file());
    options.parts.extend(own.cloned());
    if !target.links.is_empty() {
        options.ready.push(Ready {
            links: target.links.clone(),
            ..Ready::default()
        });
    }
}

fn add(words: &[String], folder: &Path, options: &mut Options) {
    let add = |list: &mut Vec<String>, word: String| {
        if !list.contains(&word) {
            list.push(word);
        }
    };
    let place = |path: &str| joined(folder, path).display().to_string();
    let mut rest = words.iter().skip(1);
    while let Some(word) = rest.next() {
        match word.as_str() {
            "-I" | "-isystem" | "-iquote" | "-idirafter" => {
                if let Some(path) = rest.next() {
                    add(&mut options.include_folders, place(path));
                }
            }
            "-D" => {
                if let Some(define) = rest.next() {
                    add(&mut options.defines, define.clone());
                }
            }
            "-include" => {
                if let Some(path) = rest.next() {
                    add(&mut options.extra, format!("-include{}", place(path)));
                }
            }
            _ => {
                if let Some(path) = word.strip_prefix("-I") {
                    add(&mut options.include_folders, place(path));
                } else if let Some(define) = word.strip_prefix("-D") {
                    add(&mut options.defines, define.to_owned());
                } else if let Some(id) = word.strip_prefix("-std=") {
                    set_standard(id, options);
                } else if ["-f", "-m", "-pthread", "-U"]
                    .iter()
                    .any(|start| word.starts_with(start))
                {
                    add(&mut options.extra, word.clone());
                }
            }
        }
    }
}

fn set_standard(id: &str, options: &mut Options) {
    let id = id
        .replace("++2b", "++23")
        .replace("++2c", "++26")
        .replace("c2x", "c23")
        .replace("gnu2x", "gnu23");
    if let Some(standard) = CStandard::ALL.iter().find(|it| it.id() == id) {
        options.c_standard = *standard;
    }
    if let Some(standard) = CppStandard::ALL.iter().find(|it| it.id() == id) {
        options.cpp_standard = *standard;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::Goals;

    #[test]
    fn takes_what_the_code_needs() {
        let root = std::env::temp_dir().join("été 2");
        let text = "gcc -std=gnu2x -O3 -Wall -Iinclude -D NAME='\"a b\"' -DX=1 -fopenmp -c main.c\n\
             g++ -std=c++20 -Iinclude -c b.cpp -isystem /usr/x\n\
             g++ main.o b.o -o app -lm -lcurl\n";
        let model = crate::steps::read(text, &root, &Goals::default());
        let mut options = Options::default();
        let target = model.configurations[0].target("app").unwrap();
        add_options(&model, target, &mut options);
        assert_eq!(options.c_standard, CStandard::Gnu23);
        assert_eq!(options.cpp_standard, CppStandard::Cpp20);
        let folders = [
            root.join("include").display().to_string(),
            joined(&root, "/usr/x").display().to_string(),
        ];
        assert_eq!(options.include_folders, folders);
        assert_eq!(options.defines, ["NAME=\"a b\"", "X=1"]);
        assert_eq!(options.extra, ["-fopenmp"]);
        assert_eq!(options.ready[0].links, ["-lm", "-lcurl"]);
    }
}
