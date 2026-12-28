//! The list of commits and what can be done with one.

use std::path::Path;
use std::sync::Arc;

use clover_git::log::Commit;
use gpui_kit::{prelude::*, *};

use super::{Tab, Workbench};
use crate::ask::{Answer, ask, ask_words, tell};
use crate::commits::{Act, Commits, CommitsEvent, Subject};
use crate::comparison::Before;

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
            return tell("This file isn't in the repository.", window, cx);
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
                "Bringing a change",
                "The change can't be brought here",
                window,
                cx,
                move |git, _| git.take_over(&commit),
                |_, (), window, cx| tell("This branch has the change now.", window, cx),
            ),
            Act::Undo => self.git_work(
                "Undoing a commit",
                "The commit can't be undone",
                window,
                cx,
                move |git, _| git.undo_commit(&commit),
                |_, (), window, cx| {
                    let words = "A new commit undoes it. The old one stays in the list.";
                    tell(words, window, cx);
                },
            ),
            Act::TakeBack => self.take_back(commit, window, cx),
            Act::Visit => self.git_work(
                "Switching",
                "The files stay as they are",
                window,
                cx,
                move |git, _| git.visit(&commit.id),
                |_, (), window, cx| {
                    let words = "The files are as they were at this commit. No branch is checked out: to work from here, make a new branch, and to go back, choose a branch in the Git panel.";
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
                    "Pushing",
                    "The tag can't be pushed",
                    window,
                    cx,
                    move |git, stop| git.push_tag(&name, stop),
                    |_, (), window, cx| tell("The server has the tag now.", window, cx),
                );
            }
        }
    }

    fn branch_at(&mut self, commit: Arc<Commit>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        ask_words(
            "New branch",
            format!(
                "It starts at “{}”. Your files change to how they were there.",
                commit.subject
            ),
            String::new(),
            "Create",
            move |name, window, cx| {
                let name = super::git::branch_name(&name);
                let id = commit.id.clone();
                if name.is_empty() {
                    return;
                }
                this.update(cx, |this, cx| {
                    this.git_work(
                        "Switching",
                        "No branch was made",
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
            "New tag",
            format!(
                "A name that stays at “{}”, for example for a version: v1.0",
                commit.subject
            ),
            String::new(),
            "Create",
            move |name, window, cx| {
                let name = super::git::branch_name(&name);
                let id = commit.id.clone();
                if name.is_empty() {
                    return;
                }
                this.update(cx, |this, cx| {
                    this.git_work(
                        "Making a tag",
                        "No tag was made",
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
            format!("Delete the tag “{name}”?"),
            "The commit stays. If the server has the tag too, it keeps it.",
            vec![
                Answer::close("Keep it"),
                Answer::new("Delete", move |window, cx| {
                    let name = name.clone();
                    this.update(cx, |this, cx| {
                        this.git_work(
                            "Deleting",
                            "The tag can't be deleted",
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
            "Taking back",
            "The commit can't be taken back",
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
                let words = "The commit is gone. Its changes wait in the Git panel.";
                tell(words, window, cx);
            },
        );
    }
}
