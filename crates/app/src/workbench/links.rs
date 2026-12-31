//! Links that open code, and links to what is open here.

use std::fs;
use std::path::{Path, PathBuf};

use clover_build::system::shelf;
use clover_git::program;
use clover_github::links::{self, Choice, Link, Place, Problem};
use clover_settings::commands::Command;
use clover_together::link::is_invitation;
use clover_words::{msg, t};
use gpui_kit::*;

use super::Workbench;
use crate::ask::{ask_words, failed, tell, warn};
use crate::repository_form::{self, Question};
use crate::save_file::file_name;
use crate::together::relay;

const UNREAD_GIT: &str = msg(
    "Trust this folder first, under Git in the bar on the left. Then the app can find out where the file is on GitHub.",
);

/// What a link leads to in a repository that is on this computer.
struct Found {
    choice: Choice,
    /// The branch of the link, if the files here are those of another one.
    other_branch: Option<String>,
}

/// Finds the place of a link in a copy of a repository. A new copy goes to the
/// branch of the link. One that someone works with stays as it is.
fn find(folder: &Path, is_new: bool, may_ask: bool, place: &Place) -> Found {
    let git = may_ask.then(|| program::find(&shelf())).flatten();
    let git = git.and_then(|git| program::Repository::around(&git, folder));
    let branches = git.as_ref().and_then(|git| git.branches().ok());
    let branches = branches.unwrap_or_default();
    let with_name = |name: &str| {
        branches.iter().find(|branch| match branch.is_remote {
            true => branch.name.split_once('/').map(|(_, name)| name) == Some(name),
            false => branch.name == name,
        })
    };
    let choice = place.settle(
        |name| with_name(name).is_some(),
        |file| folder.join(file).is_file(),
    );
    let is_here = choice.branch.as_deref().is_none_or(|name| {
        let wanted = with_name(name);
        let is_current = wanted.is_some_and(|branch| branch.is_current && !branch.is_remote);
        let switched = || {
            let (git, branch) = (git.as_ref()?, wanted?);
            git.switch(branch).ok()
        };
        is_current || (is_new && switched().is_some())
    });
    Found {
        other_branch: choice.branch.clone().filter(|_| !is_here),
        choice,
    }
}

/// Where a file is on GitHub.
struct Online {
    repository: String,
    branch: String,
    commit: String,
    file: String,
    /// Whether the file here is another one than the one there.
    differs: bool,
}

impl Workbench {
    pub(super) fn ask_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        // Only what is clearly a link: words such as "and/or" look like a repository.
        let copied = copied.filter(|words| {
            words.contains("://") && (links::read(words).is_ok() || is_invitation(words))
        });
        let this = cx.entity();
        ask_words(
            t("Open a link"),
            t(
                "A link to a file or project in Clover Notebook, or an address on GitHub: a repository, a file, a pull request or an issue.",
            ),
            copied.unwrap_or_default().trim().to_owned(),
            t("Open"),
            move |words, window, cx| {
                let this = this.clone();
                // The next window may only open once this one is closed.
                window.defer(cx, move |window, cx| {
                    this.update(cx, |this, cx| this.open_link(&words, window, cx));
                });
            },
            window,
            cx,
        );
    }

    /// Opens a link that someone clicked in a browser. Without anything to open, it
    /// only brings the app to the front.
    pub(super) fn open_link_from_outside(
        &mut self,
        link: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.activate_window();
        if link.contains('#') || is_invitation(link) {
            self.open_link(link, window, cx);
        }
    }

    fn open_link(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        if is_invitation(words) && relay().is_some() {
            return self.show_together(Some(words.trim().to_owned()), window, cx);
        }
        match links::read(words) {
            Ok(Link::Repository { name, place }) => {
                let copy = self.github.read(cx).copy_of(&name).map(Path::to_owned);
                match copy.filter(|copy| copy.is_dir()) {
                    Some(copy) => self.open_copy(copy, false, place, window, cx),
                    None => self.find_repository(name, place, window, cx),
                }
            }
            Ok(Link::File { name, text }) => self.place_file(&name, text, window, cx),
            Ok(Link::Topic(id, kind)) => self.open_topic(id, kind, window, cx),
            Err(Problem::Unknown) => failed(
                t(
                    "This is no link to a project, and no address on GitHub that can be opened here.",
                ),
                window,
                cx,
            ),
            Err(Problem::Damaged) => failed(
                t("A part of this link is missing or wrong. Copy it again as a whole."),
                window,
                cx,
            ),
        }
    }

    /// Opens a repository that is on this computer, at the place of a link.
    pub(super) fn open_copy(
        &mut self,
        folder: PathBuf,
        is_new: bool,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A repository can name programs for Git to start. One that was just
        // downloaded has no such settings yet.
        let may_ask = is_new || self.session.is_trusted(&folder);
        let (root, line) = (folder.clone(), place.line);
        let work = cx
            .background_executor()
            .spawn(async move { find(&root, is_new, may_ask, &place) });
        cx.spawn_in(window, async move |this, cx| {
            let found = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.folder.as_ref() != Some(&folder) {
                    this.open_folder(&folder, window, cx);
                }
                let file = found.choice.file.as_deref();
                let path = file.map(|file| folder.join(file));
                match &path {
                    Some(path) if path.is_file() => {
                        this.go_to_place(path, line.unwrap_or(1), 1, window, cx);
                    }
                    // A link to a folder has nothing more to show.
                    Some(path) if !path.is_dir() => {
                        let file = file.unwrap_or_default();
                        let words = t!("{file} isn't in the files that you have here.", file);
                        warn(words, window, cx);
                    }
                    _ => {}
                }
                if let Some(branch) = found.other_branch.filter(|_| may_ask) {
                    let words = t!(
                        "The link is about {branch}, but the files here are from another branch.",
                        branch
                    );
                    warn(words, window, cx);
                }
            });
        })
        .detach();
    }

    /// Code from a link always gets a folder of its own, which nobody trusts yet.
    fn place_file(
        &mut self,
        name: &str,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = file_name(name.rsplit(['/', '\\']).next().unwrap_or(name), "main.c");
        let stem = Path::new(&name).file_stem().unwrap_or_default();
        let question = Question {
            title: t!("Open {name}", name),
            name: stem.to_string_lossy().into_owned(),
            detail: Some(t("The code is in the link. Look at it before you run it.").into()),
            act: t("Open"),
        };
        let (parent, this) = (self.projects_folder(), cx.entity());
        let done = move |folder: PathBuf, window: &mut Window, cx: &mut App| {
            let path = folder.join(&name);
            let made = fs::create_dir_all(&folder).and_then(|()| fs::write(&path, &text));
            if let Err(error) = made {
                return failed(t!("It can't be saved: {error}.", error), window, cx);
            }
            this.update(cx, |this, cx| {
                this.session.copies_folder = folder.parent().map(PathBuf::from);
                this.session.came_from_others(&folder);
                this.open_folder(&folder, window, cx);
                this.open_file(&path, window, cx);
            });
        };
        repository_form::place(question, &parent, done, window, cx);
    }

    pub(super) fn run_link_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.active_document() else {
            return tell(t("Open a file first."), window, cx);
        };
        let path = document.read(cx).path.clone();
        match command {
            Command::CopyPage => self.copy_page(path, window, cx),
            _ => self.copy_link(path, window, cx),
        }
    }

    /// Whether the file is in a repository that Git may not read yet.
    fn has_unread_git(&self, path: &Path) -> bool {
        program::root_around(path).is_some_and(|root| !self.session.is_trusted(root))
    }

    /// Finds a file on GitHub, without asking it: Git knows what the server has.
    fn online(&self, path: &Path, cx: &App) -> Task<Option<Online>> {
        let git = self.git.read(cx);
        let known = git
            .repository()
            .filter(|_| git.is_ready())
            .and_then(|here| {
                let upstream = git.picture().status.upstream.clone()?;
                let (server, branch) = upstream.split_once('/')?;
                let servers = &git.picture().servers;
                let (_, address) = servers.iter().find(|(name, _)| name == server)?;
                let repository = self.github.read(cx).repository_at(address)?;
                let file = here.name_of(path)?;
                Some((here.clone(), repository, branch.to_owned(), upstream, file))
            });
        let Some((git, repository, branch, upstream, file)) = known else {
            return Task::ready(None);
        };
        cx.background_executor().spawn(async move {
            git.run(&["cat-file", "-e", &format!("{upstream}:{file}")])
                .ok()?;
            let commit = git.text(&["rev-parse", &upstream]).ok()?;
            let same = git.run(&["diff", "--quiet", &upstream, "--", &file]);
            Some(Online {
                repository,
                branch,
                commit: commit.trim().to_owned(),
                file,
                differs: same.is_err(),
            })
        })
    }

    /// Copies a link that opens a file in Clover Notebook, here or on the web. A file
    /// that isn't on GitHub goes into the link itself.
    pub(super) fn copy_link(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_unread_git(&path) {
            return tell(t(UNREAD_GIT), window, cx);
        }
        let work = self.online(&path, cx);
        cx.spawn_in(window, async move |this, cx| {
            let online = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(online) = online {
                    let link = links::to_file(&online.repository, &online.branch, &online.file);
                    cx.write_to_clipboard(ClipboardItem::new_string(link));
                    let words = match online.differs {
                        true => t("The link is copied. It opens the file as it is on GitHub, which lacks your latest changes."),
                        false => t("The link is copied. It opens this file from GitHub."),
                    };
                    return tell(words, window, cx);
                }
                let open = this.document_at(&path, cx).map(|document| {
                    let document = document.read(cx);
                    document.has_text().then(|| document.source(cx))
                });
                let text = open.unwrap_or_else(|| fs::read_to_string(&path).ok());
                let Some(text) = text else {
                    return tell(t("Only files with text fit in a link."), window, cx);
                };
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                match links::to_text(&name, &text) {
                    Some(link) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(link));
                        let words = t("The link is copied. This file isn't on GitHub, so its code is in the link: everyone who gets it can read it.");
                        tell(words, window, cx);
                    }
                    None => tell(
                        t("This file is too long for a link. Put the project on GitHub, or save it as a ZIP file."),
                        window,
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    /// Copies the address of the chosen lines on GitHub, for a discussion there.
    fn copy_page(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_unread_git(&path) {
            return tell(t(UNREAD_GIT), window, cx);
        }
        let lines = self.chosen_lines(cx);
        let work = self.online(&path, cx);
        cx.spawn_in(window, async move |this, cx| {
            let online = work.await;
            let _ = this.update_in(cx, |_, window, cx| {
                let Some(online) = online else {
                    let words = t("This file isn't on GitHub yet. Commit it and push first.");
                    return tell(words, window, cx);
                };
                let page =
                    links::to_page(&online.repository, &online.commit, &online.file, lines);
                cx.write_to_clipboard(ClipboardItem::new_string(page));
                let words = match online.differs {
                    true => t("The address is copied. GitHub lacks your latest changes, so the lines can be other ones there."),
                    false => t("The address is copied."),
                };
                tell(words, window, cx);
            });
        })
        .detach();
    }

    /// The first and last line of the selection. The lines of a cell aren't those of
    /// its notebook.
    fn chosen_lines(&self, cx: &App) -> Option<(u32, u32)> {
        let document = self.active_document()?;
        let document = document.read(cx);
        if document.notebook().is_some() {
            return None;
        }
        let editor = document.editor_in_use(cx)?;
        let (text, range) = (
            editor.read(cx).text().to_string(),
            editor.read(cx).selected_range(),
        );
        Some(lines_of(&text, range))
    }
}

fn lines_of(text: &str, range: std::ops::Range<usize>) -> (u32, u32) {
    let line = |at: usize| {
        1 + text.as_bytes()[..at]
            .iter()
            .filter(|&&b| b == b'\n')
            .count() as u32
    };
    let first = line(range.start);
    // Whole lines end at the start of the next one, which nobody means.
    let last = line(range.end.saturating_sub(1).max(range.start));
    (first, last)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn counts_lines() {
        let text = "one\ntwo\nthree\n";
        assert_eq!(lines_of(text, 0..0), (1, 1));
        assert_eq!(lines_of(text, 4..4), (2, 2));
        assert_eq!(lines_of(text, 0..8), (1, 2));
        assert_eq!(lines_of(text, 5..9), (2, 3));
        assert_eq!(lines_of(text, 14..14), (4, 4));
    }
}
