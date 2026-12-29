//! Advice of Clang-Tidy: which rules a project follows, and checking all of its files.

use std::path::{Path, PathBuf};

use clover_language::advice::{FILE_NAME, Rules, Topic, own_file};
use clover_toolchain::diagnostics::Severity;
use clover_toolchain::language;
use clover_words::{plural, t};
use clover_workspace::save;
use gpui_kit::{prelude::*, *};

use super::testing::is_of_others;
use super::{Panel, Workbench};
use crate::ask::{failed, tell};

/// Only a few words are worth reading when the list has the rest.
fn summary(files: usize, counts: [usize; 3]) -> String {
    let checked = plural(files, "{count} file checked", "{count} files checked", &[]);
    let [mistakes, warnings, advice] = counts;
    let found: Vec<String> = [
        (
            mistakes,
            plural(mistakes, "{count} mistake", "{count} mistakes", &[]),
        ),
        (
            warnings,
            plural(warnings, "{count} warning", "{count} warnings", &[]),
        ),
        (advice, pieces_of_advice(advice)),
    ]
    .into_iter()
    .filter_map(|(count, words)| (count > 0).then_some(words))
    .collect();
    match found.is_empty() {
        true => t!("{checked}, and nothing found.", checked),
        false => format!("{checked}: {}.", found.join(", ")),
    }
}

pub(super) fn pieces_of_advice(count: usize) -> String {
    plural(
        count,
        "{count} piece of advice",
        "{count} pieces of advice",
        &[],
    )
}

/// What a project chose. `None` when only a person can change its file.
pub(super) fn topics(folder: &Path) -> Option<Vec<Topic>> {
    let text = std::fs::read_to_string(folder.join(FILE_NAME)).unwrap_or_default();
    let rules = Rules::read(&text)?;
    let chosen = Topic::ALL.into_iter().filter(|&topic| rules.has(topic));
    Some(chosen.collect())
}

impl Workbench {
    pub(super) fn choose_topics(
        &mut self,
        chosen: &[Topic],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let change = |rules: &mut Rules| {
            for topic in Topic::ALL {
                rules.choose(topic, chosen.contains(&topic));
            }
        };
        self.change_rules(folder.join(FILE_NAME), change, window, cx);
    }

    /// The file is the one with the code that has this advice.
    pub(super) fn turn_off_rule(
        &mut self,
        rule: &str,
        code: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self.folder.clone().filter(|it| code.starts_with(it));
        let project = project.or_else(|| Some(code.parent()?.to_owned()));
        let Some(project) = project else {
            return;
        };
        let file = match own_file(code) {
            // It can be for more than this project.
            Some(file) if !file.starts_with(&project) => {
                let words = t!(
                    "The rules come from {file}. Change them there.",
                    file = file.display()
                );
                return failed(words, window, cx);
            }
            Some(file) => file,
            None => project.join(FILE_NAME),
        };
        if self.change_rules(file, |rules| rules.turn_off(rule), window, cx) {
            tell(
                t!("{rule} is off in {FILE_NAME}.", rule, FILE_NAME),
                window,
                cx,
            );
        }
    }

    fn change_rules(
        &mut self,
        file: PathBuf,
        change: impl FnOnce(&mut Rules),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = self.document_at(&file, cx);
        let text = match &open {
            Some(document) => document.read(cx).source(cx),
            None => std::fs::read_to_string(&file).unwrap_or_default(),
        };
        let Some(mut rules) = Rules::read(&text) else {
            let words = t!(
                "{FILE_NAME} has comments or a form that would get lost. Change it by hand.",
                FILE_NAME
            );
            failed(words, window, cx);
            return false;
        };
        change(&mut rules);
        let new = rules.put(&text);
        if new == text {
            return true;
        }
        let problems = if file.exists() || open.is_some() {
            self.change_files(
                std::slice::from_ref(&file),
                |_, _| Some(new.clone()),
                window,
                cx,
            )
        } else {
            let made = save::write(&file, new.as_bytes());
            made.err()
                .map(|error| error.to_string())
                .into_iter()
                .collect()
        };
        if !problems.is_empty() {
            let words = t!(
                "The rules can't be saved. {names}",
                names = problems.join(", ")
            );
            failed(words, window, cx);
            return false;
        }
        if let Some(document) = open {
            document
                .update(cx, |document, cx| document.save(false, cx))
                .detach();
        }
        self.list_files(cx);
        self.code
            .update(cx, |code, cx| code.changed_on_disk(vec![file], cx));
        true
    }

    /// Checks all files of the project, or stops doing so.
    pub(super) fn check_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.code.read(cx).survey().is_some() {
            self.code.update(cx, |code, cx| code.stop_checking(cx));
            return tell(t("The check was stopped."), window, cx);
        }
        let Some(root) = self.folder.clone() else {
            return tell(t("Open the folder of your project first."), window, cx);
        };
        let is_code = |path: &&PathBuf| {
            let is_code = language::of_source(path).is_some() || language::is_header(path);
            is_code && !is_of_others(path, &root)
        };
        let files: Vec<_> = self.files.iter().filter(is_code).cloned().collect();
        if files.is_empty() {
            return tell(t("There is no C or C++ in this folder."), window, cx);
        }
        if !self.code.update(cx, |code, cx| code.check(files, cx)) {
            self.explain_code(window, cx);
        }
    }

    pub(super) fn project_checked(
        &mut self,
        files: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let problems = self.problems(cx);
        let count = |severity| {
            let same = problems.iter().filter(|it| it.severity == severity);
            same.count()
        };
        let counts = [Severity::Error, Severity::Warning, Severity::Note].map(count);
        if !problems.is_empty() {
            self.show_panel(Panel::Problems, cx);
        }
        tell(summary(files, counts), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::summary;

    #[test]
    fn counts_in_words() {
        assert_eq!(summary(1, [0; 3]), "1 file checked, and nothing found.");
        assert_eq!(
            summary(12, [1, 0, 3]),
            "12 files checked: 1 mistake, 3 pieces of advice."
        );
    }
}
