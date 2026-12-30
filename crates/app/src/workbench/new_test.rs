//! Writing a test for the code in front, where the tests of the project are.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_map::{Kind, Map};
use clover_tests::{find, write};
use clover_toolchain::language::{self, Language};
use clover_words::{all_of, t};
use clover_workspace::files;
use gpui_kit::*;

use super::Workbench;
use super::code_map::source;
use super::new_code::{read, targets};
use crate::ask::{failed, tell};
use crate::code_form::{Target, usual_language};
use crate::preferences::settings;
use crate::test_form::{self, Around, Made, TestFile};

/// Longer files take too long to look for the function at the cursor.
const MOST: usize = 2 * 1024 * 1024;

/// The function that someone is in or on.
fn function_at(path: &Path, text: String, cursor: usize) -> Option<String> {
    if text.len() > MOST {
        return None;
    }
    let map = Map::read(vec![source(path.to_owned(), text)]);
    let symbol = map.at(0, cursor)?;
    let functions = [symbol, map.card_of(symbol)];
    let mut functions = functions.iter().map(|symbol| &map.symbols[*symbol]);
    let function = functions.find(|it| matches!(it.kind, Kind::Function | Kind::Prototype))?;
    let name = function.name.rsplit("::").next()?;
    (name != "main").then(|| name.to_owned())
}

/// The header that has what a source file defines.
fn header_of(source: &Path, files: &[PathBuf]) -> Option<PathBuf> {
    if language::is_header(source) {
        return Some(source.to_owned());
    }
    let mut headers = files.iter().filter(|path| {
        language::is_header(path) && path.file_stem() == source.file_stem() && *path != source
    });
    let beside = headers
        .clone()
        .find(|path| path.parent() == source.parent());
    beside.or_else(|| headers.next()).cloned()
}

/// The part of a program that these libraries bring with its `main`.
fn brings_main(target: &Target) -> bool {
    let brings = [
        "gtest_main",
        "gmock_main",
        "GTest::Main",
        "Catch2WithMain",
        "doctest_with_main",
    ];
    let text = read(&target.file).unwrap_or_default();
    let has_main = |path: &PathBuf| read(path).is_some_and(|text| find::has_main(&text));
    brings.iter().any(|name| text.contains(name)) || target.files.iter().any(has_main)
}

impl Workbench {
    pub(super) fn new_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.folder.clone() else {
            return tell(t("Open a folder first."), window, cx);
        };
        let settings = settings(cx);
        let (editor, options) = (settings.editor.clone(), settings.build.options.clone());
        let active = self.active_document().and_then(|document| {
            let document = document.read(cx);
            let is_code = language::of_source(&document.path).is_some()
                || language::is_header(&document.path);
            let is_ours = is_code && document.path.starts_with(&root);
            let cursor = document
                .editor_in_use(cx)
                .map_or(0, |editor| editor.read(cx).cursor());
            is_ours.then(|| (document.path.clone(), document.source(cx), cursor))
        });
        let files = self.files.clone();
        let tests = self.find_tests(cx);
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let found = tests.await;
            let work = background.spawn(async move {
                let project = clover_project::load(&root).unwrap_or_default();
                let options = project.options(&root, &options);
                let indent = match editor.spaces {
                    true => " ".repeat(editor.tab_width.into()),
                    false => "\t".into(),
                };
                Around {
                    include_folders: options
                        .include_folders
                        .into_iter()
                        .map(Into::into)
                        .collect(),
                    indent,
                    ..around(root, &files, found, active)
                }
            });
            let around = work.await;
            let _ = this.update_in(cx, |_, window, cx| {
                let this = cx.entity();
                let done = move |made: Made, window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.make_test(made, window, cx));
                };
                test_form::open(around, done, window, cx);
            });
        })
        .detach();
    }

    fn make_test(&mut self, made: Made, window: &mut Window, cx: &mut Context<Self>) {
        match made {
            Made::Added { file, wish } => self.add_test(&file, &wish, window, cx),
            Made::File {
                files: new,
                line,
                target,
                column,
            } => {
                for (path, text) in &new {
                    if let Err(error) = files::create_file(path, text) {
                        let name = self.short_path(path);
                        return failed(
                            t!("{name} can't be made: {error}", name, error),
                            window,
                            cx,
                        );
                    }
                }
                self.files_changed(window, cx);
                let paths: Vec<PathBuf> = new.into_iter().map(|(path, _)| path).collect();
                let Some(test) = paths.first() else {
                    return;
                };
                self.go_to_place(test, line, column, window, cx);
                let names: Vec<_> = paths.iter().map(|path| self.short_path(path)).collect();
                let words = t!("Made {names}.", names = all_of(&names));
                match target {
                    Some(target) => {
                        self.add_to_target(&target, &paths[..1], words, window, cx);
                    }
                    None => tell(words, window, cx),
                }
            }
        }
    }

    fn add_test(
        &mut self,
        file: &Path,
        wish: &test_form::Words,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = std::cell::Cell::new(None);
        let new = |path: &Path, source: &str| {
            let written = write::add(path, source, &wish.as_wish())?;
            line.set(Some(written.line));
            Some(written.text)
        };
        let failures = self.change_files(&[file.to_owned()], new, window, cx);
        let name = self.short_path(file);
        if let Some(problem) = failures.first() {
            return failed(problem.clone(), window, cx);
        }
        let Some(line) = line.get() else {
            let words = t!(
                "Nothing changed: {name} isn't written in a way that shows where a new test belongs. Write it there yourself, or choose a new file.",
                name
            );
            return failed(words, window, cx);
        };
        self.go_to_place(file, line, wish.indent.len() as u32 + 1, window, cx);
    }
}

/// What the files say. The settings of the project aren't in it.
fn around(
    root: PathBuf,
    files: &Arc<Vec<PathBuf>>,
    found: Vec<(PathBuf, find::Found)>,
    active: Option<(PathBuf, String, usize)>,
) -> Around {
    let tests: Vec<TestFile> = found
        .into_iter()
        .filter(|(_, found)| {
            !found.framework.is_listed() && found.framework != clover_tests::Framework::Inputs
        })
        .map(|(path, found)| TestFile {
            start: read(&path).and_then(|text| write::start_of(&text)),
            found,
            path,
        })
        .collect();
    let is_test = |path: &Path| tests.iter().any(|test| test.path == path);
    let here = active.as_ref().map(|(path, ..)| path.clone());
    let tested = here.clone().filter(|path| !is_test(path));
    let function = active
        .filter(|(path, ..)| !is_test(path))
        .and_then(|(path, text, cursor)| function_at(&path, text, cursor));
    let language = here
        .as_ref()
        .and_then(|path| {
            let text = || read(path).unwrap_or_default();
            let is_header = language::is_header(path);
            language::of_source(path)
                .or_else(|| is_header.then(|| language::of_header(path, &text())))
        })
        .unwrap_or_else(|| usual_language(files));
    let holds_tests = |target: &Target| target.files.iter().any(|file| is_test(file));
    let targets = targets(&root, files).into_iter().filter(holds_tests);
    let check = files.iter().find(|path| {
        path.file_name().is_some_and(|name| name == "check.h")
            && read(path).is_some_and(|text| text.contains("end_of_checks"))
    });
    // A header of C is as often about C++, where nothing else tells it.
    let is_cpp = language == Language::Cpp;
    Around {
        header: tested.as_ref().and_then(|path| header_of(path, files)),
        endings: clover_templates::code::Style::of(
            Language::Cpp,
            &files
                .iter()
                .filter_map(|path| path.to_str())
                .collect::<Vec<_>>(),
            &[],
        )
        .source,
        targets: targets
            .map(|target| (brings_main(&target), target))
            .collect(),
        include_folders: Vec::new(),
        check: check.cloned(),
        here,
        tested,
        function,
        is_cpp,
        tests,
        indent: String::new(),
        root,
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn finds_the_function_at_the_cursor() {
        let text = "int add(int a, int b) {\n    return a + b;\n}\nint main(void) {\n    return add(1, 2);\n}\n";
        let at = |part: &str| {
            let cursor = text.find(part).unwrap() + 1;
            function_at(Path::new("a.c"), text.into(), cursor)
        };
        assert_eq!(at("add(int").as_deref(), Some("add"));
        assert_eq!(at("a + b").as_deref(), Some("add"));
        assert_eq!(at("add(1").as_deref(), Some("add"));
        assert_eq!(at("main"), None);
        let method = "struct List { int size(); };\nint List::size() {\n    return 1;\n}\n";
        let found = function_at(
            Path::new("a.cpp"),
            method.into(),
            method.find("1;").unwrap(),
        );
        assert_eq!(found.as_deref(), Some("size"));
    }

    #[test]
    fn finds_the_header() {
        let files = [
            "include/list.h",
            "src/list.c",
            "src/list.h",
            "other/page.hpp",
        ]
        .map(PathBuf::from);
        let of = |path: &str| header_of(Path::new(path), &files);
        assert_eq!(of("src/list.c"), Some("src/list.h".into()));
        assert_eq!(of("lib/list.c"), Some("include/list.h".into()));
        assert_eq!(of("other/page.hpp"), Some("other/page.hpp".into()));
        assert_eq!(of("src/main.c"), None);
    }
}
