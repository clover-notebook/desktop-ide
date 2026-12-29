//! Pull requests and issues: their tabs, new ones, and the way from a pull request
//! to its branch here.

use std::fs;
use std::path::Path;

use clover_git::pulls::Message;
use clover_github::topics::{Id, Kind, NewPull};
use clover_settings::commands::Command;
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::{Side, Tab, Workbench};
use crate::ask::{Answer, ask, failed, tell};
use crate::github::State;
use crate::topics::forms::{self, Start};
use crate::topics::page::{PageEvent, TopicPage};
use crate::topics::{Topics, TopicsEvent, own_repository};

/// Where people put the text that every pull request starts with.
const TEMPLATES: [&str; 6] = [
    ".github/pull_request_template.md",
    ".github/PULL_REQUEST_TEMPLATE.md",
    "pull_request_template.md",
    "PULL_REQUEST_TEMPLATE.md",
    "docs/pull_request_template.md",
    "docs/PULL_REQUEST_TEMPLATE.md",
];

/// A pull request whose files someone wants to have here.
#[derive(Clone)]
struct Visit {
    number: u64,
    /// Its branch, if that is in the repository and not in someone's copy.
    branch: Option<String>,
    /// Its name in this repository, or its address.
    server: String,
    is_known: bool,
}

impl Workbench {
    pub(super) fn run_topic_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = match command {
            Command::PullRequests | Command::NewPullRequest => Kind::Pull,
            _ => Kind::Issue,
        };
        if matches!(command, Command::PullRequests | Command::Issues) {
            let topics = self.open_topics(kind, window, cx);
            return topics.update(cx, |topics, cx| topics.show(kind, cx));
        }
        let known = self.topics().and_then(|topics| {
            let topics = topics.read(cx);
            topics.repository().cloned()
        });
        match known.or_else(|| own_repository(&self.git, &self.github, cx)) {
            Some(repository) => self.new_topic(kind, repository, window, cx),
            None => tell(t("This project isn't on GitHub yet."), window, cx),
        }
    }

    fn topics(&self) -> Option<Entity<Topics>> {
        let mut tabs = self.panes.iter().flat_map(|pane| pane.tabs.iter());
        tabs.find_map(|tab| match tab {
            Tab::Topics(topics) => Some(topics.clone()),
            _ => None,
        })
    }

    /// Brings the list to the front.
    fn open_topics(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Topics> {
        if let Some(topics) = self.topics() {
            self.show_tab(&topics.clone().into(), window, cx);
            return topics;
        }
        let (github, git) = (self.github.clone(), self.git.clone());
        let topics = cx.new(|cx| Topics::new(kind, github, git, window, cx));
        cx.subscribe_in(&topics, window, |this, _, event, window, cx| match event {
            TopicsEvent::Open(id, kind) => this.open_topic(id.clone(), *kind, window, cx),
            TopicsEvent::New(kind, repository) => {
                this.new_topic(*kind, repository.clone(), window, cx);
            }
            TopicsEvent::Trust(root) => this.trust(root, cx),
            TopicsEvent::SignIn => this.show_side(Side::GitHub, cx),
        })
        .detach();
        self.add_tab(Tab::Topics(topics.clone()), window, cx);
        topics
    }

    /// Goes to the tab with this view, if there is one.
    fn show_tab(&mut self, view: &AnyEntity, window: &mut Window, cx: &mut Context<Self>) -> bool {
        for (pane, tabs) in self.panes.iter().enumerate() {
            for (tab, content) in tabs.tabs.iter().enumerate() {
                let id = match content {
                    Tab::Topics(topics) => topics.entity_id(),
                    Tab::Topic(page) => page.entity_id(),
                    _ => continue,
                };
                if id == view.entity_id() {
                    self.activate(pane, tab, window, cx);
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn open_topic(
        &mut self,
        id: Id,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = self.topic_pages.iter().find(|page| page.read(cx).id == id);
        if let Some(page) = known.cloned() {
            if self.show_tab(&page.clone().into(), window, cx) {
                return;
            }
            page.update(cx, |page, cx| page.read(cx));
            return self.add_tab(Tab::Topic(page), window, cx);
        }
        let github = self.github.clone();
        let page = cx.new(|cx| TopicPage::new(id, kind, github, window, cx));
        cx.subscribe_in(&page, window, Self::on_topic_page).detach();
        self.topic_pages.push(page.clone());
        self.add_tab(Tab::Topic(page), window, cx);
    }

    /// A page with words that nobody sent stays, so that they are there when it is
    /// opened again.
    pub(super) fn topic_closed(&mut self, page: &Entity<TopicPage>, cx: &App) {
        if !page.read(cx).has_words(cx) {
            self.topic_pages.retain(|known| known != page);
        }
    }

    fn on_topic_page(
        &mut self,
        page: &Entity<TopicPage>,
        event: &PageEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PageEvent::Changed => self.topics_changed(cx),
            PageEvent::SignIn => self.show_side(Side::GitHub, cx),
            PageEvent::Visit => self.visit_topic(page, window, cx),
            PageEvent::Merge => {
                let read = page.read(cx);
                let pull = read.page().and_then(|page| page.pull.as_ref());
                let Some(into) = pull.map(|pull| pull.into.branch.clone()) else {
                    return;
                };
                let (number, ways) = (read.id.number, read.rights().ways.clone());
                let page = page.clone();
                forms::merge(
                    number,
                    into,
                    ways,
                    move |way, window, cx| {
                        page.update(cx, |page, cx| page.merge(way, window, cx));
                    },
                    window,
                    cx,
                );
            }
        }
    }

    fn topics_changed(&self, cx: &mut Context<Self>) {
        if let Some(topics) = self.topics() {
            topics.update(cx, |topics, cx| topics.look_again(cx));
        }
    }

    /// Gets the branch of a pull request and switches to it.
    fn visit_topic(
        &mut self,
        page: &Entity<TopicPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = page.read(cx);
        let Some(pull) = page.page().and_then(|page| page.pull.clone()) else {
            return;
        };
        let id = page.id.clone();
        let github = self.github.read(cx);
        let picture = self.git.read(cx).picture().clone();
        let mut servers = picture.servers.iter();
        let server = servers.find(|(_, address)| {
            let place = github.repository_at(address);
            place.is_some_and(|place| place.eq_ignore_ascii_case(&id.repository))
        });
        let address = github.page_of(&format!("{}.git", id.repository));
        let visit = Visit {
            number: id.number,
            branch: (!pull.is_from_a_copy()).then_some(pull.from.branch),
            is_known: server.is_some(),
            server: server.map_or(address, |(name, _)| name.clone()),
        };
        if visit.branch.is_some() {
            return self.visit(visit, window, cx);
        }
        let from = pull.from.repository.unwrap_or_else(|| "a copy".into());
        let this = cx.entity();
        ask(
            t("Open someone else's code?"),
            t!(
                "These changes come from {from}. They replace your files until you switch back to your branch. Look at them before you run anything: a program can do on your computer whatever you can.",
                from
            ),
            vec![
                Answer::close(t("Cancel")).main(),
                Answer::new(t("Open its branch"), move |window, cx| {
                    let visit = visit.clone();
                    this.update(cx, |this, cx| this.visit(visit, window, cx));
                }),
            ],
            window,
            cx,
        );
    }

    fn visit(&mut self, visit: Visit, window: &mut Window, cx: &mut Context<Self>) {
        self.git_work(
            t("Getting the branch"),
            t("The branch can't be opened here"),
            window,
            cx,
            move |git, stop| match &visit.branch {
                Some(branch) if visit.is_known => git.visit_branch_of(&visit.server, branch, stop),
                _ => git.visit_pull(&visit.server, visit.number, stop),
            },
            |_, (), window, cx| {
                tell(
                    t("Your files are those of the pull request now."),
                    window,
                    cx,
                );
            },
        );
    }

    fn new_topic(
        &mut self,
        kind: Kind,
        repository: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *self.github.read(cx).state() != State::SignedIn {
            return self.offer_sign_in(
                t("Sign in to write something"),
                t("Everybody can read public pull requests and issues. To open one, GitHub has to know who you are."),
                window,
                cx,
            );
        }
        match kind {
            Kind::Issue => {
                let start = Start {
                    kind,
                    repository,
                    title: String::new(),
                    text: String::new(),
                    from: String::new(),
                    into: String::new(),
                    branches: Vec::new(),
                };
                self.ask_topic(start, window, cx);
            }
            Kind::Pull => self.prepare_pull(repository, window, cx),
        }
    }

    /// Finds out what a pull request for this branch would say.
    fn prepare_pull(&mut self, repository: String, window: &mut Window, cx: &mut Context<Self>) {
        let git = self.git.read(cx);
        let picture = git.picture().clone();
        let Some(branch) = picture.status.branch.clone() else {
            return tell(t("Go to the branch with your changes first."), window, cx);
        };
        let Some(own) = own_repository(&self.git, &self.github, cx) else {
            return tell(t("This project isn't on GitHub yet."), window, cx);
        };
        let place = repository.clone();
        let asked = self.github.update(cx, |github, cx| {
            github.ask(
                move |keeper| {
                    let key = keeper.key()?;
                    let main = keeper.server.rights(&place, Some(&key))?.main_branch;
                    Ok((main, keeper.server.branches(&place, &key)?))
                },
                cx,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let (main, branches) = match asked.await {
                Ok(found) => found,
                Err(problem) => {
                    let _ = this.update_in(cx, |_, window, cx| {
                        failed(problem.to_string(), window, cx);
                    });
                    return;
                }
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if own == repository && branch == main {
                    return ask(
                        t("Your changes need a branch"),
                        t!("You are on {main}, where they would go. Make a branch for them first, and commit there.", main),
                        vec![Answer::close(t("Cancel")), {
                            let this = cx.entity();
                            Answer::new(t("New branch…"), move |window, cx| {
                                this.update(cx, |this, cx| this.new_branch(window, cx));
                            })
                            .main()
                        }],
                        window,
                        cx,
                    );
                }
                let from = if own == repository {
                    branch.clone()
                } else {
                    let owner = own.split('/').next().unwrap_or_default();
                    format!("{owner}:{branch}")
                };
                let base = main.clone();
                this.git_work(
                    t("Reading the commits"),
                    t("The commits can't be read"),
                    window,
                    cx,
                    move |git, _| {
                        // The server's branch is the right one to compare with. A new
                        // copy may not have it yet.
                        let mut bases = Vec::new();
                        for remote in git.remotes()? {
                            bases.push(format!("refs/remotes/{remote}/{base}"));
                        }
                        bases.push(format!("refs/heads/{base}"));
                        let found = bases.iter().find_map(|base| git.messages_since(base).ok());
                        let template = TEMPLATES.iter().find_map(|name| {
                            fs::read_to_string(git.root.join(Path::new(name))).ok()
                        });
                        Ok((found, template))
                    },
                    move |this, (messages, template), window, cx| {
                        if messages.as_ref().is_some_and(Vec::is_empty) {
                            let words = t!("{branch} has no commit that {main} doesn't have. Commit your changes first.", branch, main);
                            return tell(words, window, cx);
                        }
                        let (title, text) =
                            first_words(&messages.unwrap_or_default(), &branch, template);
                        let start = Start {
                            kind: Kind::Pull,
                            repository,
                            title,
                            text,
                            from,
                            into: main,
                            branches,
                        };
                        this.ask_topic(start, window, cx);
                    },
                );
            });
        })
        .detach();
    }

    fn ask_topic(&mut self, start: Start, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let (kind, repository) = (start.kind, start.repository.clone());
        forms::new(
            start,
            move |new, window, cx| {
                let repository = repository.clone();
                this.update(cx, |this, cx| match kind {
                    Kind::Issue => this.send_topic(kind, repository, new, window, cx),
                    Kind::Pull => this.push_topic(repository, new, window, cx),
                });
            },
            window,
            cx,
        );
    }

    /// GitHub needs the commits before it can compare them.
    fn push_topic(
        &mut self,
        repository: String,
        new: NewPull,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_work(
            t("Pushing"),
            t("The pull request wasn't opened, because your commits can't be pushed"),
            window,
            cx,
            |git, stop| {
                let status = git.status()?;
                if status.is_sent() {
                    return Ok(());
                }
                git.push(&status, stop)
            },
            move |this, (), window, cx| {
                this.send_topic(Kind::Pull, repository, new, window, cx);
            },
        );
    }

    fn send_topic(
        &mut self,
        kind: Kind,
        repository: String,
        new: NewPull,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (place, sent) = (repository.clone(), new.clone());
        let work = self.github.update(cx, |github, cx| {
            github.ask(
                move |keeper| {
                    let key = keeper.key()?;
                    match kind {
                        Kind::Pull => keeper.server.new_pull(&place, &sent, &key),
                        Kind::Issue => {
                            keeper
                                .server
                                .new_issue(&place, &sent.title, &sent.text, &key)
                        }
                    }
                },
                cx,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let made = work.await;
            let _ = this.update_in(cx, |this, window, cx| match made {
                Ok(number) => {
                    this.topics_changed(cx);
                    this.open_topic(Id { repository, number }, kind, window, cx);
                }
                Err(problem) => {
                    // What was written must not be lost.
                    let start = Start {
                        kind,
                        repository,
                        title: new.title,
                        text: new.text,
                        from: new.from,
                        branches: vec![new.into.clone()],
                        into: new.into,
                    };
                    this.ask_topic(start, window, cx);
                    failed(problem.to_string(), window, cx);
                }
            });
        })
        .detach();
    }
}

/// The title and the text that a pull request starts with.
fn first_words(messages: &[Message], branch: &str, template: Option<String>) -> (String, String) {
    let (title, text) = match messages {
        [only] => (only.title.clone(), only.text.clone()),
        messages => {
            // The oldest first, as someone tells it.
            let lines = messages.iter().rev().map(|it| format!("- {}", it.title));
            let name = branch.rsplit('/').next().unwrap_or(branch);
            let name = name.replace(['-', '_'], " ");
            let mut letters = name.chars();
            let title = letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect())
                .unwrap_or_default();
            (title, lines.collect::<Vec<_>>().join("\n"))
        }
    };
    (title, template.unwrap_or(text))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn starts_with_the_commits() {
        let message = |title: &str, text: &str| Message {
            title: title.into(),
            text: text.into(),
        };
        let one = [message("Fix the list", "It lost its end.")];
        let both = |title: &str, text: &str| (title.to_owned(), text.to_owned());
        assert_eq!(
            first_words(&one, "fix/list", None),
            both("Fix the list", "It lost its end.")
        );
        assert_eq!(
            first_words(&one, "fix/list", Some("## Why".into())),
            both("Fix the list", "## Why")
        );
        let two = [message("Second", ""), message("First", "")];
        assert_eq!(
            first_words(&two, "ada/faster-lists", None),
            both("Faster lists", "- First\n- Second")
        );
    }
}
