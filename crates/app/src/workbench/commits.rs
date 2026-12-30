//! The list of commits and what can be done with one.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use clover_git::log::Commit;
use clover_git::tidy::Tidied;
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::{Tab, Workbench};
use crate::ask::{Answer, ask, ask_words, tell};
use crate::commits::{Act, Commits, CommitsEvent, Subject};
use crate::comparison::Before;
use crate::tidy_form::{self, Own};

impl Workbench {
    /// Lists the commits of a file, or of the whole repository.
    pub(super) fn show_commits(
        &mut self,
        file: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subject = file.map(|path| self.subject(path, cx));
        if matches!(subject, Some(None)) {
            return tell(t("This file isn't in the repository."), window, cx);
        }
        let commits = self.open_commits(window, cx);
        commits.update(cx, |commits, cx| commits.show(subject.flatten(), cx));
    }

    /// Shows one commit among those of a file.
    pub(super) fn find_commit(
        &mut self,
        file: &Path,
        commit: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(subject) = self.subject(file, cx) {
            let commits = self.open_commits(window, cx);
            commits.update(cx, |commits, cx| commits.find(subject, commit, cx));
        }
    }

    fn subject(&self, path: &Path, cx: &App) -> Option<Subject> {
        let name = self.git.read(cx).repository()?.name_of(path)?;
        let path = path.to_owned();
        Some(Subject { path, name })
    }

    /// Brings the list to the front.
    fn open_commits(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Commits> {
        for (pane, tabs) in self.panes.iter().enumerate() {
            for (tab, content) in tabs.tabs.iter().enumerate() {
                if let Tab::Commits(commits) = content {
                    let commits = commits.clone();
                    self.activate(pane, tab, window, cx);
                    return commits;
                }
            }
        }
        let git = self.git.clone();
        let commits = cx.new(|cx| Commits::new(git, window, cx));
        cx.subscribe_in(&commits, window, Self::on_commits).detach();
        self.add_tab(Tab::Commits(commits.clone()), window, cx);
        commits
    }

    fn on_commits(
        &mut self,
        _: &Entity<Commits>,
        event: &CommitsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            CommitsEvent::Compare(commit, touched) => {
                let Some(repository) = self.git.read(cx).repository().cloned() else {
                    return;
                };
                let file = repository.root.join(&touched.name);
                let before = Before::Commit {
                    repository,
                    commit: commit.clone(),
                    touched: touched.clone(),
                };
                self.compare(&file, before, window, cx);
            }
            CommitsEvent::Act(commit, act) => self.act_on_commit(commit, act, window, cx),
        }
    }

    fn act_on_commit(
        &mut self,
        commit: &Arc<Commit>,
        act: &Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let commit = commit.clone();
        match act {
            Act::NewBranch => self.branch_at(commit, window, cx),
            Act::NewTag => self.tag_at(commit, window, cx),
            Act::TakeOver => self.git_work(
                t("Bringing a change"),
                t("The change can't be brought here"),
                window,
                cx,
                move |git, _| git.take_over(&commit),
                |_, (), window, cx| tell(t("This branch has the change now."), window, cx),
            ),
            Act::Undo => self.git_work(
                t("Undoing a commit"),
                t("The commit can't be undone"),
                window,
                cx,
                move |git, _| git.undo_commit(&commit),
                |_, (), window, cx| {
                    let words = t("A new commit undoes it. The old one stays in the list.");
                    tell(words, window, cx);
                },
            ),
            Act::TakeBack => self.take_back(commit, window, cx),
            Act::Tidy => self.tidy_commits(window, cx),
            Act::Visit => self.git_work(
                t("Switching"),
                t("The files stay as they are"),
                window,
                cx,
                move |git, _| git.visit(&commit.id),
                |_, (), window, cx| {
                    let words = t("The files are as they were at this commit. No branch is checked out: to work from here, make a new branch, and to go back, choose a branch in the Git panel.");
                    tell(words, window, cx);
                },
            ),
            Act::DeleteTag(name) => {
                let name = name.clone();
                self.delete_tag(name, window, cx);
            }
            Act::PushTag(name) => {
                let name = name.clone();
                self.git_work(
                    t("Pushing"),
                    t("The tag can't be pushed"),
                    window,
                    cx,
                    move |git, stop| git.push_tag(&name, stop),
                    |_, (), window, cx| tell(t("The server has the tag now."), window, cx),
                );
            }
        }
    }

    /// Opens the window that puts the commits which no server has in order.
    pub(super) fn tidy_commits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.git_work(
            t("Reading the commits"),
            t("The commits can't be put in order"),
            window,
            cx,
            |git, _| {
                let commits = git.own_commits()?;
                let mut messages = HashMap::new();
                for commit in &commits {
                    messages.insert(commit.id.clone(), git.message_of(&commit.id)?);
                }
                Ok((git.clone(), Own { commits, messages }))
            },
            |_, (git, own), window, cx| {
                if own.commits.is_empty() {
                    let words = t("A server has all commits already, or the last one is a merge. Both have to stay as they are.");
                    return tell(words, window, cx);
                }
                let this = cx.entity();
                let done = move |tidied: Tidied, window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.use_tidied(tidied, true, window, cx));
                };
                tidy_form::open(git, own, done, window, cx);
            },
        );
    }

    fn use_tidied(
        &mut self,
        tidied: Tidied,
        can_go_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let back = tidied.undone();
        self.git_work(
            t("Tidying up"),
            t("The commits stay as they are"),
            window,
            cx,
            move |git, _| git.use_tidied(&tidied),
            move |_, (), window, cx| {
                if !can_go_back {
                    return tell(t("All commits are as they were."), window, cx);
                }
                let this = cx.entity();
                ask(
                    t("Your commits are in order"),
                    t("Have a look at them in the list of commits. As long as you don't make another one, you can go back here."),
                    vec![
                        Answer::new(t("Put them back"), move |window, cx| {
                            let back = back.clone();
                            this.update(cx, |this, cx| this.use_tidied(back, false, window, cx));
                        }),
                        Answer::close(t("Done")).main(),
                    ],
                    window,
                    cx,
                );
            },
        );
    }

    fn branch_at(&mut self, commit: Arc<Commit>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        ask_words(
            t("New branch"),
            t!(
                "It starts at “{subject}”. Your files change to how they were there.",
                subject = commit.subject
            ),
            String::new(),
            t("Create"),
            move |name, window, cx| {
                let name = super::git::branch_name(&name);
                let id = commit.id.clone();
                if name.is_empty() {
                    return;
                }
                this.update(cx, |this, cx| {
                    this.git_work(
                        t("Switching"),
                        t("No branch was made"),
                        window,
                        cx,
                        move |git, _| git.new_branch_at(&name, &id),
                        |_, (), _, _| {},
                    );
                });
            },
            window,
            cx,
        );
    }

    fn tag_at(&mut self, commit: Arc<Commit>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        ask_words(
            t("New tag"),
            t!(
                "A name that stays at “{subject}”, for example for a version: v1.0",
                subject = commit.subject
            ),
            String::new(),
            t("Create"),
            move |name, window, cx| {
                let name = super::git::branch_name(&name);
                let id = commit.id.clone();
                if name.is_empty() {
                    return;
                }
                this.update(cx, |this, cx| {
                    this.git_work(
                        t("Making a tag"),
                        t("No tag was made"),
                        window,
                        cx,
                        move |git, _| git.new_tag(&name, &id),
                        |_, (), _, _| {},
                    );
                });
            },
            window,
            cx,
        );
    }

    fn delete_tag(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        ask(
            t!("Delete the tag “{name}”?", name),
            t("The commit stays. If the server has the tag too, it keeps it."),
            vec![
                Answer::close(t("Keep it")),
                Answer::new(t("Delete"), move |window, cx| {
                    let name = name.clone();
                    this.update(cx, |this, cx| {
                        this.git_work(
                            t("Deleting"),
                            t("The tag can't be deleted"),
                            window,
                            cx,
                            move |git, _| git.delete_tag(&name),
                            |_, (), _, _| {},
                        );
                    });
                })
                .main(),
            ],
            window,
            cx,
        );
    }

    fn take_back(&mut self, commit: Arc<Commit>, window: &mut Window, cx: &mut Context<Self>) {
        self.git_work(
            t("Taking back"),
            t("The commit can't be taken back"),
            window,
            cx,
            move |git, _| {
                let message = git.last_message()?;
                git.take_back(&commit.id)?;
                Ok(message)
            },
            |this, last, window, cx| {
                let message = this.git_panel.read(cx).message.clone();
                message.update(cx, |message, cx| {
                    if message.value().trim().is_empty() {
                        message.set_value(last, window, cx);
                    }
                });
                let words = t("The commit is gone. Its changes wait in the Git panel.");
                tell(words, window, cx);
            },
        );
    }
}
