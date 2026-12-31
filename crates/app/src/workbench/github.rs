//! What the window does with GitHub: getting a repository, and putting one there.

use std::path::PathBuf;

use clover_git::program;
use clover_github::links::Place;
use clover_github::repositories::{Repository, Wish};
use clover_settings::commands::Command;
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::{Side, Workbench};
use crate::ask::{Answer, ask, failed, tell};
use crate::github::{GitHub, GitHubEvent, State};
use crate::github_panel::{GitHubPanel, GitHubPanelEvent};
use crate::repository_form::{self, Question};

impl Workbench {
    pub(super) fn on_github(
        &mut self,
        github: &Entity<GitHub>,
        event: &GitHubEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GitHubEvent::Changed => {
                let github = github.read(cx);
                self.session.github = github.account().cloned();
                self.session.copies = github.copies.clone();
                self.save_session(cx);
            }
            GitHubEvent::Trouble(words) => failed(words.clone(), window, cx),
        }
    }

    pub(super) fn on_github_panel(
        &mut self,
        _: &Entity<GitHubPanel>,
        event: &GitHubPanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GitHubPanelEvent::Open(folder) => {
                if folder.is_dir() {
                    self.open_folder(folder, window, cx);
                } else {
                    let words = t!(
                        "{folder} isn't there anymore. A right click takes it out of the list.",
                        folder = folder.display()
                    );
                    failed(words, window, cx);
                }
            }
            GitHubPanelEvent::Get(repository) => {
                self.get_repository(repository, Place::default(), window, cx);
            }
            GitHubPanelEvent::Find(name) => {
                self.find_repository(name.clone(), Place::default(), window, cx);
            }
            GitHubPanelEvent::Forget(name) => self.github.update(cx, |github, cx| {
                github.copies.remove(name);
                cx.emit(GitHubEvent::Changed);
                cx.notify();
            }),
            GitHubPanelEvent::New => self.new_repository(window, cx),
        }
    }

    pub(super) fn run_github_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::Publish => self.publish(window, cx),
            _ if self.side == Some(Side::GitHub) && self.is_signed_in(cx) => {
                self.side = None;
                self.focus_editor(window, cx);
            }
            _ => self.show_side(Side::GitHub, cx),
        }
    }

    pub(super) fn is_signed_in(&self, cx: &App) -> bool {
        *self.github.read(cx).state() == State::SignedIn
    }

    /// Asks where the copy should be, downloads it and opens it.
    pub(super) fn get_repository(
        &mut self,
        repository: &Repository,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.git.read(cx).lacks_program() {
            let repository = repository.clone();
            return self.with_git(
                move |this, window, cx| this.get_repository(&repository, place, window, cx),
                window,
                cx,
            );
        }
        let parent = self.projects_folder();
        let (this, repository) = (cx.entity(), repository.clone());
        let full_name = &repository.name;
        let question = Question {
            title: t!("Download {name}", name = full_name),
            // With the dot of ".github", the folder would be hidden.
            name: full_name
                .rsplit('/')
                .next()
                .unwrap_or(full_name)
                .trim_start_matches('.')
                .to_owned(),
            detail: None,
            act: t("Download"),
        };
        repository_form::place(
            question,
            &parent,
            move |folder, window, cx| {
                this.update(cx, |this, cx| {
                    this.download(&repository, folder, place.clone(), window, cx);
                });
            },
            window,
            cx,
        );
    }

    fn download(
        &mut self,
        repository: &Repository,
        folder: PathBuf,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session.copies_folder = folder.parent().map(PathBuf::from);
        self.session.came_from_others(&folder);
        self.save_session(cx);
        self.show_side(Side::GitHub, cx);
        let target = folder.clone();
        let work = self
            .github
            .update(cx, |github, cx| github.download(repository, target, cx));
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(()) => {
                    this.github_panel
                        .update(cx, |panel, cx| panel.show_all(window, cx));
                    this.open_copy(folder, true, place, window, cx);
                }
                Err(program::Problem::Stopped) => tell(t("The download was stopped."), window, cx),
                Err(problem) => {
                    let words = t!("The repository can't be downloaded: {problem}", problem);
                    failed(words, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn find_repository(
        &mut self,
        name: String,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_in = self.is_signed_in(cx);
        let work = self.github.update(cx, |github, cx| {
            github.ask(
                move |keeper| {
                    let key = if is_in { Some(keeper.key()?) } else { None };
                    keeper.server.repository(&name, key.as_ref())
                },
                cx,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = work.await;
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(repository) => this.get_repository(&repository, place, window, cx),
                Err(problem) => failed(problem.to_string(), window, cx),
            });
        })
        .detach();
    }

    fn make_repository(
        &mut self,
        wish: Wish,
        then: impl FnOnce(&mut Self, Repository, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.github.read(cx).account().cloned() else {
            return;
        };
        let work = self.github.update(cx, |github, cx| {
            github.ask(
                move |keeper| {
                    let key = keeper.key()?;
                    keeper.server.new_repository(&account, &wish, &key)
                },
                cx,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let made = work.await;
            let _ = this.update_in(cx, |this, window, cx| match made {
                Ok(repository) => {
                    this.github.update(cx, |github, cx| github.load(cx));
                    then(this, repository, window, cx);
                }
                Err(problem) => {
                    let words = t!("The repository can't be created. {problem}", problem);
                    failed(words, window, cx);
                }
            });
        })
        .detach();
    }

    fn new_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (this, github) = (cx.entity(), self.github.clone());
        repository_form::new(
            None,
            github,
            move |wish, window, cx| {
                this.update(cx, |this, cx| {
                    this.make_repository(
                        wish,
                        |this, repository, window, cx| {
                            this.get_repository(&repository, Place::default(), window, cx);
                        },
                        window,
                        cx,
                    );
                });
            },
            window,
            cx,
        );
    }

    /// Makes a repository on GitHub for the open project, and pushes to it.
    pub(super) fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let git = self.git.read(cx);
        if !git.is_ready() {
            // The panel says what is missing.
            return self.show_side(Side::Git, cx);
        }
        if git.picture().has_server {
            return tell(
                t("This project is on a server already. Push your commits there."),
                window,
                cx,
            );
        }
        if git.picture().status.commit.is_none() {
            self.show_side(Side::Git, cx);
            return tell(
                t("Commit your files first. Then they can go to GitHub."),
                window,
                cx,
            );
        }
        if !self.is_signed_in(cx) {
            return self.offer_sign_in(
                t("Where should your commits go?"),
                t("GitHub keeps a copy of your project and lets others work on it with you. Sign in, then the app can make the repository there. You can also add the address of any other server."),
                window,
                cx,
            );
        }
        let folder = git.repository().and_then(|git| git.root.file_name());
        let name = folder.map(|name| name.to_string_lossy().into_owned());
        let (this, github) = (cx.entity(), self.github.clone());
        repository_form::new(
            Some(&name.unwrap_or_default()),
            github,
            move |wish, window, cx| {
                this.update(cx, |this, cx| {
                    this.make_repository(wish, Self::send_to, window, cx);
                });
            },
            window,
            cx,
        );
    }

    fn send_to(&mut self, repository: Repository, window: &mut Window, cx: &mut Context<Self>) {
        let git = self.git.read(cx);
        if let Some(root) = git.repository().map(|git| git.root.clone()) {
            let name = repository.name.clone();
            self.github.update(cx, |github, cx| {
                github.copies.insert(name, root);
                cx.emit(GitHubEvent::Changed);
            });
        }
        let (address, page) = (repository.address, repository.page);
        self.git_work(
            t("Pushing"),
            t("The repository is there, but your commits can't be pushed"),
            window,
            cx,
            move |git, stop| {
                git.add_remote(&address)?;
                git.push(&git.status()?, stop)
            },
            move |_, (), window, cx| {
                let page = page.clone();
                ask(
                    t("Your project is on GitHub"),
                    page.clone(),
                    vec![
                        Answer::new(t("Show it"), move |_, cx| cx.open_url(&page)),
                        Answer::close("OK").main(),
                    ],
                    window,
                    cx,
                );
            },
        );
    }

    /// For what needs GitHub, or another server.
    pub(super) fn offer_sign_in(
        &mut self,
        title: &'static str,
        detail: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let other = cx.entity();
        let has_server = self.git.read(cx).picture().has_server;
        let mut answers = vec![Answer::close(t("Cancel"))];
        if !has_server {
            answers.push(Answer::new(t("Other server…"), move |window, cx| {
                other.update(cx, |this, cx| this.add_server(window, cx));
            }));
        }
        answers.push(Self::sign_in_answer(cx));
        ask(title, detail, answers, window, cx);
    }

    pub(super) fn sign_in_answer(cx: &Context<Self>) -> Answer {
        let this = cx.entity();
        Answer::new(t("Sign in to GitHub"), move |_, cx| {
            this.update(cx, |this, cx| {
                this.show_side(Side::GitHub, cx);
                this.github.update(cx, |github, cx| {
                    if github.has_codes() && *github.state() == State::SignedOut {
                        github.sign_in(cx);
                    }
                });
            });
        })
        .main()
    }
}
