//! Opens the page for a file that both sides changed, writes what is decided there and
//! goes on with the next file.

use std::path::Path;
use std::time::Duration;

use clover_git::status::Change;
use clover_words::t;
use gpui_kit::*;

use super::{Tab, Workbench};
use crate::ask::{failed, tell};
use crate::merge_page::{MergeEvent, MergePage};

impl Workbench {
    fn merge_pages(&self) -> Vec<(usize, usize, Entity<MergePage>)> {
        let mut pages = Vec::new();
        for (pane, tabs) in self.panes.iter().enumerate() {
            for (tab, content) in tabs.tabs.iter().enumerate() {
                if let Tab::Merge(page) = content {
                    pages.push((pane, tab, page.clone()));
                }
            }
        }
        pages
    }

    pub(super) fn conflicts(&self, cx: &App) -> Vec<Change> {
        let changes = self.git.read(cx).picture().status.changes.iter();
        changes.filter(|it| it.is_conflict()).cloned().collect()
    }

    /// The file in front if it has a conflict, or else the one that someone was at.
    pub(super) fn solve_conflicts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let conflicts = self.conflicts(cx);
        let front = self.active_document();
        let front = front.map(|document| document.read(cx).path.clone());
        let in_front = conflicts
            .iter()
            .find(|change| Some(&change.path) == front.as_ref());
        if in_front.is_none()
            && let Some((pane, tab, _)) = self.merge_pages().first()
        {
            return self.activate(*pane, *tab, window, cx);
        }
        match in_front.or(conflicts.first()).cloned() {
            Some(change) => self.show_conflict(&change, window, cx),
            None => tell(t("No file has a conflict."), window, cx),
        }
    }

    pub(super) fn show_conflict(
        &mut self,
        change: &Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pages = self.merge_pages();
        let is_it = |page: &Entity<MergePage>| page.read(cx).change.path == change.path;
        if let Some((pane, tab, _)) = pages.iter().find(|(_, _, page)| is_it(page)) {
            return self.activate(*pane, *tab, window, cx);
        }
        // Looking at one file after the other doesn't leave a tab for each.
        if let Some((pane, tab, page)) = pages.first() {
            self.fill(page, change.clone(), cx);
            return self.activate(*pane, *tab, window, cx);
        }
        let git = self.git.read(cx);
        let Some(repository) = git.repository().cloned() else {
            return;
        };
        let doing = git.picture().status.doing;
        let document = self.document_at(&change.path, cx);
        let page = cx.new(|cx| {
            let mut page = MergePage::new(change.clone(), repository, doing, cx);
            page.follow(document, cx);
            page
        });
        cx.subscribe_in(&page, window, Self::on_merge_page).detach();
        self.add_tab(Tab::Merge(page), window, cx);
    }

    fn fill(&self, page: &Entity<MergePage>, change: Change, cx: &mut Context<Self>) {
        let document = self.document_at(&change.path, cx);
        let doing = self.git.read(cx).picture().status.doing;
        page.update(cx, |page, cx| {
            page.show(change, doing);
            page.follow(document, cx);
            cx.notify();
        });
    }

    /// A file was opened.
    pub(super) fn follow_in_merge_pages(&self, file: &Path, cx: &mut Context<Self>) {
        for (_, _, page) in self.merge_pages() {
            if page.read(cx).change.path == file {
                let document = self.document_at(file, cx);
                page.update(cx, |page, cx| page.follow(document, cx));
            }
        }
    }

    /// Runs when Git was asked again: the page of a file that has no conflict anymore
    /// goes on with the next one, or closes.
    pub(super) fn follow_conflicts(
        &mut self,
        other_commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let conflicts = self.conflicts(cx);
        let is_busy = self.git.read(cx).picture().status.doing.is_some();
        for (pane, tab, page) in self.merge_pages().into_iter().rev() {
            let path = page.read(cx).change.path.clone();
            let same = conflicts.iter().find(|change| change.path == path);
            if let Some(change) = same.filter(|_| other_commit) {
                // The next step of a rebase can have a conflict in the same file.
                self.fill(&page, change.clone(), cx);
            } else if same.is_some() {
                page.update(cx, |page, cx| page.look_again(Duration::ZERO, cx));
            } else if let Some(next) = conflicts.first() {
                self.fill(&page, next.clone(), cx);
            } else {
                self.close_tab(pane, tab, window, cx);
                // Nothing is said after giving up.
                if is_busy {
                    tell(
                        t("All conflicts are solved. Finish it in the list of changes."),
                        window,
                        cx,
                    );
                }
            }
        }
    }

    fn on_merge_page(
        &mut self,
        page: &Entity<MergePage>,
        event: &MergeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            MergeEvent::Write(file, new) => {
                let change = |_: &Path, now: &str| (now != new).then(|| new.clone());
                let failures = self.change_files(std::slice::from_ref(file), change, window, cx);
                if !failures.is_empty() {
                    page.update(cx, |page, cx| page.look_again(Duration::ZERO, cx));
                    failed(failures.join("\n"), window, cx);
                }
            }
            MergeEvent::Edit(file, line) => self.go_to_place(file, *line, 1, window, cx),
            MergeEvent::Solved(change) => self.choose(vec![change.clone()], true, window, cx),
            MergeEvent::Take(change, mine) => self.take(change.clone(), *mine, window, cx),
        }
    }
}
