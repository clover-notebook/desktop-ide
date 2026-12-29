//! A branch in a folder of its own, and repositories inside of this one.

use std::path::Path;

use clover_git::branches::Branch;
use clover_git::status::Change;
use clover_git::submodules::State;
use clover_git::worktrees::{Wanted, Worktree};
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use super::git::branch_name;
use crate::ask::{Answer, ask, ask_words, tell};

/// More commits of a submodule than this are only counted.
const MOST_NEWS: usize = 8;

/// Where a repository inside of this one goes: `libs/raylib` for the address of raylib.
fn place_for(address: &str) -> String {
    let last = address.trim_end_matches('/').rsplit(['/', ':']).next();
    let name = last.unwrap_or_default();
    format!("libs/{}", name.strip_suffix(".git").unwrap_or(name))
}

fn news_words(news: &[String]) -> String {
    let mut lines: Vec<_> = news
        .iter()
        .take(MOST_NEWS)
        .map(|line| match line.split_at(1) {
            ("<", words) => t!("Without:{words}", words),
            (_, words) => t!("New:{words}", words),
        })
        .collect();
    if news.len() > MOST_NEWS {
        lines.push(t!("And {_NEWS} more.", _NEWS = news.len() - MOST_NEWS));
    }
    lines.join("\n")
}

impl Workbench {
    pub(super) fn new_branch_beside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let place = self.git.read(cx).picture().status.place();
        ask_words(
            t("New branch in a folder of its own"),
            t!(
                "It starts at the last commit of “{place}”, in a new folder beside this project. Your open changes stay here, so you can work on both.",
                place
            ),
            String::new(),
            t("Create and open"),
            move |name, window, cx| {
                let name = branch_name(&name);
                if !name.is_empty() {
                    this.update(cx, |this, cx| {
                        this.add_folder(Wanted::New(name), window, cx);
                    });
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn open_branch_beside(
        &mut self,
        branch: Branch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_folder(Wanted::Known(branch), window, cx);
    }

    fn add_folder(&mut self, wanted: Wanted, window: &mut Window, cx: &mut Context<Self>) {
        let name = wanted.name().to_owned();
        self.git_work(
            t("Making a folder"),
            t("The branch can't get a folder"),
            window,
            cx,
            move |git, _| git.add_worktree(&wanted),
            move |this, folder, window, cx| {
                this.open_same_repository(&folder, window, cx);
                let place = folder.display();
                tell(t!("“{name}” is open in {place}.", name, place), window, cx);
            },
        );
    }

    /// Opens a folder of this repository. It has the same settings and the same people
    /// wrote it, so nobody is asked about trust again.
    pub(super) fn open_same_repository(
        &mut self,
        folder: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session.trust(folder);
        self.open_folder(folder, window, cx);
    }

    pub(super) fn remove_folder(
        &mut self,
        folder: &Worktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let path = folder.folder.clone();
        let branch = match &folder.branch {
            Some(branch) => t!("The branch “{branch}” and its commits stay.", branch),
            None => t("Its commits stay.").to_owned(),
        };
        ask(
            t!("Remove the folder {path}?", path = path.display()),
            t!(
                "{branch} Files that Git ignores, such as built programs, are deleted with the folder. Nothing happens if it has changes that are in no commit.",
                branch
            ),
            vec![
                Answer::close(t("Cancel")),
                Answer::new(t("Remove"), move |window, cx| {
                    let path = path.clone();
                    this.update(cx, |this, cx| {
                        this.git_work(
                            t("Removing a folder"),
                            t("The folder stays"),
                            window,
                            cx,
                            move |git, _| git.remove_worktree(&path),
                            |_, (), window, cx| tell(t("The folder is removed."), window, cx),
                        );
                    });
                })
                .main(),
            ],
            window,
            cx,
        );
    }

    pub(super) fn forget_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.git_work(
            t("Tidying up"),
            t("Git still knows the deleted folder"),
            window,
            cx,
            move |git, _| git.forget_lost_worktrees(),
            |_, (), _, _| {},
        );
    }

    /// Downloads repositories inside of this one, or brings them to the noted commit.
    pub(super) fn bring_submodules(
        &mut self,
        names: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_work(
            t("Getting repositories"),
            t("This doesn't work"),
            window,
            cx,
            move |git, stop| {
                let names: Vec<_> = names.iter().map(String::as_str).collect();
                git.bring_submodules(&names, stop)
            },
            |_, (), _, _| {},
        );
    }

    /// Says what is different about one, which has no text that could be compared.
    pub(super) fn show_submodule(
        &mut self,
        change: &Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (name, folder) = (change.name.clone(), change.path.clone());
        let known = &self.git.read(cx).picture().submodules;
        let state = known.iter().find(|it| it.name == name);
        let state = state.map_or(State::AsNoted, |it| it.state);
        let inside = change.submodule.unwrap_or_default();
        let asked = name.clone();
        self.git_work(
            t("Looking"),
            t("Git can't say what is different"),
            window,
            cx,
            move |git, _| git.submodule_news(&asked),
            move |_, news, window, cx| {
                let mut words = vec![t("This is another repository. A commit here only notes which commit of it belongs to the project.").to_owned()];
                if !news.is_empty() {
                    words.push(news_words(&news));
                }
                if inside.has_changes {
                    words.push(
                        t("It also has changes that are in no commit. Open it to commit them there.")
                            .to_owned(),
                    );
                }
                let mut answers = vec![Answer::close(t("Close"))];
                let this = cx.entity();
                if state == State::Elsewhere {
                    let (this, name) = (this.clone(), name.clone());
                    answers.push(Answer::new(t("Back to the noted commit"), move |window, cx| {
                        this.update(cx, |this, cx| {
                            this.bring_submodules(vec![name.clone()], window, cx);
                        });
                    }));
                }
                answers.push(
                    Answer::new(t("Open it"), move |window, cx| {
                        this.update(cx, |this, cx| {
                            this.open_same_repository(&folder, window, cx);
                        });
                    })
                    .main(),
                );
                ask(name, words.join("\n\n"), answers, window, cx);
            },
        );
    }

    pub(super) fn add_submodule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        ask_words(
            t("Add a repository inside this one"),
            t(
                "Paste its address, such as https://github.com/raysan5/raylib. The project then notes which commit of it belongs to each of yours.",
            ),
            String::new(),
            t("Next"),
            move |address, window, cx| {
                let address = address.trim().to_owned();
                if address.is_empty() {
                    return;
                }
                let this = this.clone();
                let place = place_for(&address);
                ask_words(
                    t("Where should it go?"),
                    t("A new folder in this project."),
                    place,
                    t("Download"),
                    move |place, window, cx| {
                        let place = place.trim().trim_matches('/').replace('\\', "/");
                        let address = address.clone();
                        if place.is_empty() {
                            return;
                        }
                        this.update(cx, |this, cx| {
                            this.git_work(
                                t("Getting repositories"),
                                t("It can't be added"),
                                window,
                                cx,
                                move |git, stop| git.add_submodule(&address, &place, stop),
                                |_, (), window, cx| {
                                    tell(
                                        t("It is here. Commit to keep it in the project."),
                                        window,
                                        cx,
                                    );
                                },
                            );
                        });
                    },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn proposes_a_folder_for_an_address() {
        for address in [
            "https://github.com/raysan5/raylib",
            "https://github.com/raysan5/raylib.git/",
            "git@github.com:raylib.git",
        ] {
            assert_eq!(place_for(address), "libs/raylib");
        }
    }

    #[test]
    fn says_what_came_and_what_went() {
        let news: Vec<_> = (0..10).map(|number| format!("> {number}")).collect();
        let words = news_words(&news);
        assert!(words.starts_with("New: 0\n") && words.ends_with("\nAnd 2 more."));
        assert_eq!(news_words(&["< Old".to_owned()]), "Without: Old");
    }
}
