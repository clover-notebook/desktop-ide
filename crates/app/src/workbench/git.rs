//! What the window does with Git: committing, branches, the server and conflicts.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use clover_git::branches::{Branch, Join};
use clover_git::joining::Pulled;
use clover_git::program::{Problem, Repository, root_around};
use clover_git::status::{Change, Doing, Kind, Status};
use clover_settings::commands::Command;
use clover_words::{plural, t};
use clover_workspace::merge::has_marks;
use clover_workspace::trash;
use gpui_kit::component::input::EditorState;
use gpui_kit::{prelude::*, *};

use super::{Side, Tab, Workbench};
use crate::ask::{Answer, ask, ask_words, failed, tell};
use crate::change_marks::{ChangeMarks, ChangeMarksEvent, Source};
use crate::comparison::Before;
use crate::document::{Document, Stores};
use crate::git::{Git, GitEvent};
use crate::git_panel::{GitPanel, GitPanelEvent};
use crate::line_authors::{LineAuthors, LineAuthorsEvent};
use crate::look::{look, u};
use crate::preferences::settings;
use crate::widgets::{Reachable, hint, icon, row, text};

/// A hook can say very much. The terminal shows all of it.
const LONGEST: usize = 700;

/// So many files fit in a question.
const MOST_NAMED: usize = 5;

/// How often the server is asked for newer commits, and how soon again when someone
/// comes back to the window.
const ASK_AGAIN: Duration = Duration::from_secs(5 * 60);
const ASK_ON_RETURN: Duration = Duration::from_secs(60);

/// What the last commit needs before it can be made.
enum Committed {
    Done,
    /// Git doesn't know whose name to write.
    Nameless,
}

/// Whether Git keeps this file for itself.
pub fn is_of_git(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == ".git")
}

/// Whether a file of Git says that something changed, and not only that it works.
fn is_news(path: &Path) -> bool {
    let has = |name: &str| path.components().any(|part| part.as_os_str() == name);
    let is_lock = path
        .extension()
        .is_some_and(|extension| extension == "lock");
    !is_lock && !has("objects") && !has("logs")
}

impl Workbench {
    /// Asks the server now and then whether it has newer commits.
    pub(super) fn ask_server_again(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(ASK_AGAIN).await;
                let asked = this.update_in(cx, |this, window, cx| {
                    if window.is_window_active() {
                        this.ask_server(ASK_ON_RETURN, cx);
                    }
                });
                if asked.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn ask_server_on_return(&self, cx: &mut Context<Self>) {
        self.ask_server(ASK_ON_RETURN, cx);
    }

    fn ask_server(&self, pause: Duration, cx: &mut Context<Self>) {
        if settings(cx).files.look_for_commits {
            self.git.update(cx, |git, cx| git.ask_server(pause, cx));
        }
    }

    /// Does something that needs Git. Without one, people can get it first, and then it
    /// goes on by itself.
    pub(super) fn with_git(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.git.read(cx).lacks_program() {
            return then(self, window, cx);
        }
        let this = cx.entity();
        // An answer can be given only once, but its type doesn't say so.
        let then = std::cell::Cell::new(Some(then));
        let install = Answer::new(t("Install Git"), move |window, cx| {
            let Some(then) = then.take() else { return };
            this.update(cx, |this, cx| {
                let work = this.git.update(cx, |git, cx| git.get_program(cx));
                // How far it is shows there.
                if !matches!(this.side, Some(Side::Git | Side::GitHub)) {
                    this.show_side(Side::GitHub, cx);
                }
                cx.spawn_in(window, async move |this, cx| {
                    if work.await {
                        let _ = this.update_in(cx, |this, window, cx| then(this, window, cx));
                    }
                })
                .detach();
            });
        });
        let words = t(
            "It downloads repositories and keeps every version that you commit. Clover Notebook can install it for you, and nothing else on the computer changes.",
        );
        let answers = vec![Answer::close(t("Cancel")), install.main()];
        ask(
            t("Git isn't on this computer yet."),
            words,
            answers,
            window,
            cx,
        );
    }

    /// The open folder changed, or whether it is trusted.
    pub(super) fn follow_folder(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        // The settings of the repository count, so its whole folder has to be trusted.
        let root = folder.as_deref().map(|it| root_around(it).unwrap_or(it));
        let is_trusted = root.is_some_and(|root| self.session.is_trusted(root));
        self.git
            .update(cx, |git, cx| git.open(folder, is_trusted, cx));
    }

    pub(super) fn git_changed(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if paths.iter().any(|path| !is_of_git(path) || is_news(path)) {
            self.git.update(cx, |git, cx| git.refresh(cx));
        }
    }

    /// Marks the file in front in the panel. Runs after every change here.
    pub(super) fn trust(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.session.trust(root);
        self.set_up_code(cx);
        self.save_session(cx);
    }

    pub(super) fn follow_git(&mut self, cx: &mut Context<Self>) {
        let compared = match self.active_tab() {
            Some(Tab::Comparison(comparison)) => {
                let comparison = comparison.read(cx);
                let is_committed = comparison.before.is_committed();
                is_committed.then(|| comparison.file.clone())
            }
            _ => None,
        };
        if self.git_panel.read(cx).compared != compared {
            self.git_panel.update(cx, |panel, cx| {
                panel.compared = compared;
                cx.notify();
            });
        }
    }

    pub(super) fn on_git(
        &mut self,
        git: &Entity<Git>,
        event: &GitEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let GitEvent::Looked { other_commit } = event else {
            let words = t(
                "The server has newer commits for this branch. Choose Pull in the Git panel to get them.",
            );
            return tell(words, window, cx);
        };
        // The first time that the repository is known.
        self.ask_server(Duration::MAX, cx);
        for comparison in self.comparisons() {
            let before = &comparison.read(cx).before;
            if before.is_committed() {
                let before = self.committed(&comparison.read(cx).file.clone(), cx);
                comparison.update(cx, |comparison, cx| {
                    if let Some(before) = before.filter(|_| *other_commit) {
                        comparison.before = before;
                    }
                    comparison.look_again(cx);
                });
            }
        }
        self.follow_all_changes(window, cx);
        self.follow_conflicts(*other_commit, window, cx);
        self.show_new_conflict(window, cx);
        // Git has a message ready for a merge.
        let doing = git.read(cx).picture().status.doing;
        if self.git_panel.read(cx).doing != doing {
            let message = git
                .read(cx)
                .repository()
                .filter(|_| doing.is_some())
                .and_then(|repository| repository.prepared_message());
            self.git_panel.update(cx, |panel, cx| {
                panel.doing = doing;
                if let Some(prepared) = message
                    && panel.message.read(cx).value().trim().is_empty()
                {
                    panel.message.update(cx, |message, cx| {
                        message.set_value(prepared, window, cx);
                    });
                }
            });
        }
    }

    /// The state of a file in the last commit.
    fn committed(&self, file: &Path, cx: &App) -> Option<Before> {
        let git = self.git.read(cx);
        if let Some(folder) = git.folder_inside(file) {
            let repository = git.inside(&folder)?.repository.clone();
            let name = repository.name_of(file);
            return Some(Before::Committed { repository, name });
        }
        let repository = git.repository()?.clone();
        let status = &git.picture().status;
        let change = status.changes.iter().find(|change| change.path == file);
        let name = match change {
            Some(change) => change.committed_name().map(str::to_owned),
            None => repository.name_of(file),
        };
        let name = name.filter(|_| status.commit.is_some());
        Some(Before::Committed { repository, name })
    }

    /// The button with the branch, below the window.
    pub(super) fn render_git_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let git = self.git.read(cx);
        if !git.is_ready() {
            return None;
        }
        let status = &git.picture().status;
        let word = |words: String| text(words, 12., look.muted);
        let count = |sign: &str, count: usize| {
            (count > 0).then(|| {
                row()
                    .gap(u(2.))
                    .child(icon(sign, 11., look.muted))
                    .child(word(count.to_string()))
            })
        };
        let words = match git.busy() {
            Some(words) => format!("{words}…"),
            None => status.place(),
        };
        // How many isn't known before they are here.
        let has_news = git.has_news();
        let news = (has_news && status.behind == 0).then(|| icon("arrow-down", 12., look.accent));
        let about = if has_news {
            t("Branches. The server has newer commits.")
        } else {
            t("Branches")
        };
        let branch = row()
            .id("git-branch")
            .role(Role::Button)
            .reachable(cx)
            .aria_label(t!("Branch {place}", place = status.place()))
            .tooltip(hint(about))
            .max_w(u(260.))
            .gap(u(6.))
            .child(icon("git-branch", 12., look.muted))
            .child(word(words).truncate())
            .children(news)
            .children(count("arrow-down", status.behind))
            .children(count("arrow-up", status.ahead))
            .on_click(cx.listener(|this, _, window, cx| this.show_branches(window, cx)));
        Some(branch.into_any_element())
    }

    fn show_branches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_side(Side::Git, cx);
        if self.git.read(cx).is_ready() {
            self.git_panel
                .update(cx, |panel, cx| panel.show_branches(window, cx));
        }
    }

    pub(super) fn follow_all_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let documents = self.views();
        let is_open = |id: &EntityId| documents.iter().any(|it| it.entity_id() == *id);
        self.changes.retain(|id, _| is_open(id));
        self.test_signs.retain(|id, _| is_open(id));
        self.sticky.retain(|id, _| is_open(id));
        self.authors.retain(|id, _| is_open(id));
        for document in documents {
            self.follow_changes(&document, window, cx);
        }
    }

    /// Marks beside the lines of a document what changed since the last commit, and
    /// says who wrote them.
    pub(super) fn follow_changes(
        &mut self,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = document.entity_id();
        let Some(editor) = document.read(cx).editor().cloned() else {
            return;
        };
        let folder = self.git.read(cx).folder_inside(&document.read(cx).path);
        if let Some(folder) = folder {
            self.git.update(cx, |git, cx| git.look_inside(folder, cx));
        }
        let source = self.committed_source(document, cx);
        self.follow_authors(id, editor.clone(), source.clone(), window, cx);
        let source = source.filter(|_| settings(cx).editor.change_marks);
        // A file that is renamed can get a new editor, with other colors.
        let known = self.changes.get(&id);
        let known = known.filter(|marks| *marks.read(cx).editor() == editor);
        let marks = match known {
            Some(marks) => marks.clone(),
            None if source.is_none() => {
                self.changes.remove(&id);
                return;
            }
            None => {
                let marks = cx.new(|cx| ChangeMarks::new(document, editor, cx));
                cx.subscribe_in(&marks, window, Self::on_change_marks)
                    .detach();
                self.changes.insert(id, marks.clone());
                marks
            }
        };
        marks.update(cx, |marks, cx| marks.follow(source, cx));
    }

    fn follow_authors(
        &mut self,
        id: EntityId,
        editor: Entity<EditorState>,
        source: Option<Source>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = source else {
            self.authors.remove(&id);
            return;
        };
        let known = self.authors.get(&id);
        let authors = match known.filter(|it| *it.read(cx).editor() == editor) {
            Some(authors) => authors.clone(),
            None => {
                let authors = cx.new(|cx| LineAuthors::new(editor, cx));
                cx.subscribe_in(&authors, window, Self::on_line_authors)
                    .detach();
                self.authors.insert(id, authors.clone());
                authors
            }
        };
        authors.update(cx, |authors, cx| authors.follow(source, cx));
    }

    fn on_line_authors(
        &mut self,
        authors: &Entity<LineAuthors>,
        event: &LineAuthorsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let LineAuthorsEvent::Open(commit) = event;
        let editor = authors.read(cx).editor().clone();
        let documents = self.documents();
        let document = documents
            .iter()
            .find(|it| it.read(cx).editor() == Some(&editor));
        if let Some(document) = document {
            let path = document.read(cx).path.clone();
            if let Some(folder) = self.git.read(cx).folder_inside(&path) {
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                let words = t!("Open the folder {name} by itself to see its commits.", name);
                return tell(words, window, cx);
            }
            self.find_commit(&path, commit.clone(), window, cx);
        }
    }

    /// Shows or hides the column with the author of each line.
    fn toggle_line_authors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return tell(t("Open a file first."), window, cx);
        };
        let Some(authors) = self.authors.get(&document.entity_id()) else {
            return tell(t("The last commit doesn't have this file."), window, cx);
        };
        authors.update(cx, |authors, cx| {
            authors.every_line = !authors.every_line;
            cx.notify();
        });
    }

    fn committed_source(&self, document: &Entity<Document>, cx: &App) -> Option<Source> {
        let document = document.read(cx);
        if document.untitled {
            return None;
        }
        let git = self.git.read(cx);
        if let Some(folder) = git.folder_inside(&document.path) {
            let inside = git.inside(&folder)?;
            let name = inside.repository.name_of(&document.path)?;
            return Some(Source {
                repository: inside.repository.clone(),
                commit: inside.commit.clone(),
                committed_name: name.clone(),
                name,
                has_chosen: false,
                can_choose: false,
            });
        }
        let status = &git.picture().status;
        let change = status.changes.iter().find(|it| it.path == document.path);
        let Before::Committed { repository, name } = self.committed(&document.path, cx)? else {
            return None;
        };
        Some(Source {
            commit: status.commit.clone()?,
            committed_name: name?,
            name: match change {
                Some(change) => change.name.clone(),
                None => repository.name_of(&document.path)?,
            },
            has_chosen: change.is_some_and(|change| change.chosen.is_some()),
            can_choose: !change.is_some_and(Change::is_conflict),
            repository,
        })
    }

    fn on_change_marks(
        &mut self,
        _: &Entity<ChangeMarks>,
        event: &ChangeMarksEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ChangeMarksEvent::Choose(choice) = event;
        let choice = choice.clone();
        self.git_work(
            t("Choosing"),
            t("The choice can't be changed"),
            window,
            cx,
            move |git, _| choice.apply(git),
            |_, (), _, _| {},
        );
    }

    /// Does something with one change in the file in front.
    fn run_change_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_forward = command == Command::NextChange;
        let is_step = is_forward || command == Command::PreviousChange;
        if let Some(Tab::Comparison(comparison)) = self.active_tab().filter(|_| is_step) {
            return comparison.update(cx, |comparison, cx| comparison.go(is_forward, cx));
        }
        if let Some(Tab::Merge(page)) = self.active_tab().filter(|_| is_step) {
            return page.update(cx, |page, cx| page.go(is_forward, cx));
        }
        let Some(document) = self.active_document() else {
            return tell(t("Open a file first."), window, cx);
        };
        let Some(marks) = self.changes.get(&document.entity_id()).cloned() else {
            return tell(t("The last commit doesn't have this file."), window, cx);
        };
        let done = marks.update(cx, |marks, cx| match command {
            Command::ChooseChange => marks.choose(cx),
            Command::UndoChange => marks.undo(window, cx),
            _ => marks.go(is_forward, window, cx),
        });
        if !done {
            let words = if is_step {
                t("This file is as in the last commit.")
            } else {
                t("Put the cursor in a change first.")
            };
            tell(words, window, cx);
        }
    }

    pub(super) fn run_git_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if command == Command::GitPanel {
            if self.side == Some(Side::Git) {
                self.side = None;
                self.focus_editor(window, cx);
            } else {
                self.show_side(Side::Git, cx);
            }
            return;
        }
        if !self.git.read(cx).is_ready() {
            // The panel says what is missing.
            return self.show_side(Side::Git, cx);
        }
        match command {
            Command::Commit => self.commit(false, window, cx),
            Command::CommitAndPush => self.commit(true, window, cx),
            Command::Pull => self.pull(window, cx),
            Command::Push => self.push(window, cx),
            Command::Fetch => self.fetch(window, cx),
            Command::Branches => self.show_branches(window, cx),
            Command::Commits => self.show_commits(None, window, cx),
            Command::TidyCommits => self.tidy_commits(window, cx),
            Command::NewBranch => self.new_branch(window, cx),
            Command::NewBranchBeside => self.new_branch_beside(window, cx),
            Command::AddSubmodule => self.add_submodule(window, cx),
            Command::PutAside => self.put_aside(window, cx),
            Command::SolveConflicts => self.solve_conflicts(window, cx),
            Command::LineAuthors => self.toggle_line_authors(window, cx),
            Command::NextChange
            | Command::PreviousChange
            | Command::ChooseChange
            | Command::UndoChange => self.run_change_command(command, window, cx),
            Command::CompareCommitted | Command::UndoFile | Command::FileCommits => {
                let file = match self.active_tab() {
                    Some(Tab::Document(document)) => document.read(cx).path.clone(),
                    Some(Tab::Comparison(comparison)) => comparison.read(cx).file.clone(),
                    Some(Tab::Merge(page)) => page.read(cx).change.path.clone(),
                    _ => return tell(t("Open a file first."), window, cx),
                };
                if command == Command::FileCommits {
                    self.show_commits(Some(&file), window, cx);
                } else if command == Command::UndoFile {
                    self.undo_file(&file, window, cx);
                } else if let Some(before) = self.committed(&file, cx) {
                    self.compare(&file, before, window, cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn on_git_panel(
        &mut self,
        _: &Entity<GitPanel>,
        event: &GitPanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GitPanelEvent::Trust(root) => {
                self.trust(root, cx);
            }
            GitPanelEvent::Create => {
                self.with_git(Self::create_repository, window, cx);
            }
            GitPanelEvent::LookAgain => {
                self.git.update(cx, |git, cx| git.look_from_the_start(cx));
            }
            GitPanelEvent::Compare(change) if change.is_conflict() => {
                self.show_conflict(change, window, cx);
            }
            GitPanelEvent::Compare(change) if change.submodule.is_some() => {
                self.show_submodule(change, window, cx);
            }
            GitPanelEvent::Compare(change) => {
                if let Some(before) = self.committed(&change.path, cx) {
                    self.compare(&change.path, before, window, cx);
                }
            }
            GitPanelEvent::Open(path) => {
                self.open_file(path, window, cx);
            }
            GitPanelEvent::Choose(changes, on) => self.choose(changes.clone(), *on, window, cx),
            GitPanelEvent::Undo(changes) => self.undo_changes(changes.clone(), window, cx),
            GitPanelEvent::Take(change, mine) => self.take(change.clone(), *mine, window, cx),
            GitPanelEvent::Commit => self.commit(false, window, cx),
            GitPanelEvent::Amend(on) => self.amend(*on, window, cx),
            GitPanelEvent::GiveUp(doing) => self.give_up(*doing, window, cx),
            GitPanelEvent::Switch(branch) => self.switch(branch.clone(), window, cx),
            GitPanelEvent::RenameBranch(name) => self.rename_branch(name.clone(), window, cx),
            GitPanelEvent::DeleteBranch(name) => {
                self.delete_branch(name.clone(), false, window, cx);
            }
            GitPanelEvent::Merge(name) => self.merge(name.clone(), window, cx),
            GitPanelEvent::BringBack(entry) => {
                let entry = *entry;
                self.git_work(
                    t("Bringing back"),
                    t("Your changes can't be brought back. They are still put aside"),
                    window,
                    cx,
                    move |git, _| git.bring_back(entry),
                    |_, (), _, _| {},
                );
            }
            GitPanelEvent::DropAside(entry, name) => self.drop_aside(*entry, name, window, cx),
            GitPanelEvent::OpenBeside(branch) => {
                self.open_branch_beside(branch.clone(), window, cx);
            }
            GitPanelEvent::OpenFolder(folder) => self.open_same_repository(folder, window, cx),
            GitPanelEvent::RemoveFolder(folder) => self.remove_folder(folder, window, cx),
            GitPanelEvent::ForgetFolders => self.forget_folders(window, cx),
            GitPanelEvent::BringSubmodules(names) => {
                self.bring_submodules(names.clone(), window, cx);
            }
            GitPanelEvent::Stop => self.git.update(cx, |git, cx| git.stop(cx)),
        }
    }

    /// Saves all files and lets Git do something. `then` runs if it worked. If it
    /// didn't, people see `trouble` and what Git said.
    pub(super) fn git_work<T: Send + 'static>(
        &mut self,
        words: &'static str,
        trouble: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce(&Repository, &AtomicBool) -> Result<T, Problem> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.git_try(
            words,
            window,
            cx,
            job,
            move |this, result, window, cx| match result {
                Ok(value) => then(this, value, window, cx),
                Err(problem) => this.git_failed(trouble, &problem, window, cx),
            },
        );
    }

    /// The same, for work whose problems need an answer of their own.
    fn git_try<T: Send + 'static>(
        &mut self,
        words: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce(&Repository, &AtomicBool) -> Result<T, Problem> + Send + 'static,
        then: impl FnOnce(&mut Self, Result<T, Problem>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let saved = self.save_all(cx);
        cx.spawn_in(window, async move |this, cx| {
            // A failed save already said why.
            if !saved.await {
                return;
            }
            let Ok((there, work)) = this.update(cx, |this, cx| {
                let paths = this.documents().into_iter();
                let paths = paths.map(|document| document.read(cx).path.clone());
                let there: Vec<_> = paths.filter(|path| path.is_file()).collect();
                (
                    there,
                    this.git.update(cx, |git, cx| git.work(words, job, cx)),
                )
            }) else {
                return;
            };
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.after_git(&there, window, cx);
                then(this, result, window, cx);
            });
        })
        .detach();
    }

    /// The files may be others now. Tabs of files that are gone close.
    fn after_git(&mut self, there: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        self.files_changed(window, cx);
        for document in self.documents() {
            let read = document.read(cx);
            if !read.dirty && there.contains(&read.path) && !read.path.exists() {
                self.remove_document(&document, window, cx);
            }
        }
    }

    fn git_failed(
        &mut self,
        trouble: &str,
        problem: &Problem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *problem == Problem::Stopped {
            return tell(t("Git was stopped."), window, cx);
        }
        if problem.is_conflict() {
            self.show_side(Side::Git, cx);
            let words = t(
                "Both sides changed the same places. The files with “!” in the Git panel wait for your decision.",
            );
            return tell(words, window, cx);
        }
        if problem.is_locked_out() {
            let advice = t(
                "If this is a repository on GitHub, sign in here. For another server, open a terminal and run “git push” once: Git asks there who you are and remembers it.",
            );
            if self.github.read(cx).account().is_none() {
                return self.offer_sign_in(t("The server doesn't let you in"), advice, window, cx);
            }
            let advice = t(
                "The server doesn't let you in. Your account may not have the right to do this, or this isn't a repository on GitHub. For another server, open a terminal and run “git push” once: Git asks there who you are and remembers it.",
            );
            return failed(advice, window, cx);
        }
        if problem.needs_a_commit() {
            let advice = t("Commit your changes or put them aside first.");
            return failed(format!("{trouble}. {advice}"), window, cx);
        }
        let mut words = problem.to_string();
        if let Some((end, _)) = words.char_indices().nth(LONGEST) {
            words.truncate(end);
            words.push('…');
        }
        failed(format!("{trouble}: {words}"), window, cx);
    }

    pub(super) fn create_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // It is new, so nobody else wrote its settings.
        if let Some(folder) = self.folder.clone() {
            self.session.trust(&folder);
            self.save_session(cx);
            self.set_up_code(cx);
        }
        let work = self.git.update(cx, |git, cx| git.create(cx));
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(problem) = result {
                    this.git_failed(t("No repository was made"), &problem, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn choose(
        &mut self,
        changes: Vec<Change>,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unsolved = changes.iter().find(|change| {
            on && change.is_conflict()
                && std::fs::read_to_string(&change.path).is_ok_and(|text| has_marks(&text))
        });
        if let Some(change) = unsolved {
            let name = change.name.clone();
            let this = cx.entity();
            let unsolved = change.clone();
            return ask(
                t!("{name} still has both sides in it", name),
                t(
                    "The lines between <<<<<<< and >>>>>>> come from both sides. Keep what is right and remove the marks. The program can't be built with them.",
                ),
                vec![
                    Answer::new(t("Take it as it is"), {
                        let this = this.clone();
                        move |window, cx| {
                            this.update(cx, |this, cx| {
                                this.choose_now(changes.clone(), true, window, cx);
                            });
                        }
                    }),
                    Answer::new(t("Solve it"), move |window, cx| {
                        this.update(cx, |this, cx| this.show_conflict(&unsolved, window, cx));
                    })
                    .main(),
                ],
                window,
                cx,
            );
        }
        self.choose_now(changes, on, window, cx);
    }

    fn choose_now(
        &mut self,
        changes: Vec<Change>,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_work(
            t("Choosing"),
            t("The choice can't be changed"),
            window,
            cx,
            move |git, _| {
                let changes: Vec<_> = changes.iter().collect();
                if on {
                    git.choose(&changes)
                } else {
                    git.leave_out(&changes)
                }
            },
            |_, (), _, _| {},
        );
    }

    pub(super) fn take(
        &mut self,
        change: Change,
        mine: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doing = self.git.read(cx).picture().status.doing;
        if !self.keep_versions(std::slice::from_ref(&change), window, cx) {
            return;
        }
        self.git_work(
            t("Solving"),
            t("This side can't be taken"),
            window,
            cx,
            move |git, _| git.take(&change, mine, doing),
            |_, (), _, _| {},
        );
    }

    pub(super) fn undo_file(&mut self, file: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let git = self.git.read(cx);
        if let Some(folder) = git.folder_inside(file) {
            let repository = git.inside(&folder).map(|inside| inside.repository.clone());
            let Some((repository, name)) =
                repository.and_then(|it| Some((it.clone(), it.name_of(file)?)))
            else {
                return;
            };
            let change = Change {
                path: file.to_owned(),
                name,
                before: None,
                chosen: None,
                open: Some(Kind::Changed),
                submodule: None,
            };
            return self.undo_now(vec![change], Some(repository), window, cx);
        }
        let changes = &git.picture().status.changes;
        match changes.iter().find(|change| change.path == file).cloned() {
            Some(change) => self.undo_changes(vec![change], window, cx),
            None => tell(t("This file is as in the last commit."), window, cx),
        }
    }

    /// Puts what is about to go into the history of each file. Without that,
    /// nothing may be undone.
    fn keep_versions(
        &mut self,
        changes: &[Change],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let history = cx.global::<Stores>().history.clone();
        for change in changes.iter().filter(|change| change.path.is_file()) {
            let open = self.document_at(&change.path, cx);
            let open = open.filter(|document| document.read(cx).editor().is_some());
            let kept = match open {
                Some(document) => Ok(document.read(cx).bytes(cx)),
                None => std::fs::read(&change.path),
            };
            if let Err(error) = kept.and_then(|bytes| history.keep(&change.path, &bytes)) {
                let name = &change.name;
                let words = t!(
                    "Nothing was changed, because {name} can't be kept in the history: {error}",
                    name,
                    error
                );
                failed(words, window, cx);
                return false;
            }
        }
        true
    }

    fn undo_changes(&mut self, changes: Vec<Change>, window: &mut Window, cx: &mut Context<Self>) {
        // Another repository keeps its own work, so only a person who sees what is there
        // brings it back.
        let is_file = |change: &Change| change.submodule.is_none();
        let (changes, inside): (Vec<_>, Vec<_>) = changes.into_iter().partition(is_file);
        if changes.is_empty() {
            if let Some(change) = inside.first() {
                self.show_submodule(change, window, cx);
            }
            return;
        }
        let new = changes
            .iter()
            .filter(|change| change.is_only_here())
            .count();
        if changes.len() == 1 && new == 0 {
            return self.undo_now(changes, None, window, cx);
        }
        let what = match (&changes[..], new) {
            ([change], _) => t!("Remove {name}?", name = change.name),
            (all, _) => t!("Undo the changes of {all} files?", all = all.len()),
        };
        let trash = match (changes.len(), new) {
            (_, 0) => "",
            (1, _) => t("The file isn't in a commit yet. It goes to the trash. "),
            _ => t("New files go to the trash. "),
        };
        let this = cx.entity();
        ask(
            what,
            t!(
                "{trash}The history of each file keeps the text as it is now.",
                trash
            ),
            vec![
                Answer::close(t("Cancel")),
                Answer::new(
                    if changes.len() == 1 {
                        t("Remove")
                    } else {
                        t("Undo")
                    },
                    move |window, cx| {
                        this.update(cx, |this, cx| {
                            this.undo_now(changes.clone(), None, window, cx);
                        });
                    },
                )
                .main(),
            ],
            window,
            cx,
        );
    }

    /// `inside` is the repository of the files if it isn't the open one.
    fn undo_now(
        &mut self,
        changes: Vec<Change>,
        inside: Option<Arc<Repository>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.keep_versions(&changes, window, cx) {
            return;
        }
        let message = match &changes[..] {
            [change] if change.is_only_here() => None,
            [change] => {
                let name = change.name.rsplit('/').next().unwrap_or(&change.name);
                Some(t!(
                    "{name} is as in the last commit. Its history has the text from before.",
                    name
                ))
            }
            _ => None,
        };
        self.git_work(
            t("Undoing"),
            t("The changes can't be undone"),
            window,
            cx,
            move |git, _| {
                let git = inside.as_deref().unwrap_or(git);
                undo(git, &changes)
            },
            move |_, (), window, cx| {
                if let Some(message) = message {
                    tell(message, window, cx);
                }
            },
        );
    }

    fn amend(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.git_panel.read(cx).message.clone();
        let git = self.git.read(cx);
        let last = git.repository().and_then(|git| git.last_message().ok());
        let last = last.unwrap_or_default();
        let is_empty = message.read(cx).value().trim().is_empty();
        let is_last = message.read(cx).value() == last;
        // Someone changes the last message, or goes on with their own.
        let value = match on {
            true if is_empty => Some(last),
            false if is_last => Some(String::new()),
            _ => None,
        };
        if let Some(value) = value {
            message.update(cx, |message, cx| message.set_value(value, window, cx));
        }
        self.git_panel.update(cx, |panel, cx| {
            panel.amend = on;
            cx.notify();
        });
    }

    fn commit(&mut self, then_push: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.show_side(Side::Git, cx);
        let status = self.git.read(cx).picture().status.clone();
        let panel = self.git_panel.read(cx);
        let (amend, input) = (panel.amend, panel.message.clone());
        let message = input.read(cx).value().trim().to_owned();
        if status.has_conflicts() {
            return tell(t("Solve the conflicts in the list first."), window, cx);
        }
        if let Some(doing) = status.doing.filter(|doing| *doing != Doing::Merge) {
            return self.git_work(
                t("Going on"),
                t("This can't go on yet"),
                window,
                cx,
                move |git, _| git.go_on(doing),
                |_, (), _, _| {},
            );
        }
        if status.changes.is_empty() && status.doing.is_none() && !amend {
            return tell(t("There is nothing to commit."), window, cx);
        }
        if message.is_empty() {
            input.update(cx, |input, cx| input.focus(window, cx));
            return tell(t("Write what changes first."), window, cx);
        }
        if amend && status.is_sent() {
            let this = cx.entity();
            return ask(
                t("Replace a commit that is on the server?"),
                t(
                    "Others may already work with the last commit. If you replace it here, the server doesn't take your branch anymore until you pull and join both. A new commit is safer.",
                ),
                vec![
                    Answer::new(t("Replace it"), {
                        let this = this.clone();
                        let message = message.clone();
                        move |window, cx| {
                            this.update(cx, |this, cx| {
                                this.commit_now(message.clone(), true, then_push, window, cx);
                            });
                        }
                    }),
                    Answer::new(t("Make a new commit"), move |window, cx| {
                        this.update(cx, |this, cx| {
                            this.commit_now(message.clone(), false, then_push, window, cx);
                        });
                    })
                    .main(),
                ],
                window,
                cx,
            );
        }
        self.commit_now(message, amend, then_push, window, cx);
    }

    fn commit_now(
        &mut self,
        message: String,
        amend: bool,
        then_push: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = message.clone();
        self.git_work(
            t("Committing"),
            t("Nothing was committed"),
            window,
            cx,
            move |git, _| {
                if !git.knows_me() {
                    return Ok(Committed::Nameless);
                }
                // Choices that were still on their way count too.
                let status = git.status()?;
                if !amend && !status.has_chosen() {
                    git.choose(&status.changes.iter().collect::<Vec<_>>())?;
                }
                git.commit(&words, amend)?;
                Ok(Committed::Done)
            },
            move |this, committed, window, cx| match committed {
                Committed::Nameless => this.ask_name(message, amend, then_push, window, cx),
                Committed::Done => {
                    this.git_panel.update(cx, |panel, cx| {
                        panel.amend = false;
                        panel.message.update(cx, |message, cx| {
                            message.set_value("", window, cx);
                        });
                        cx.notify();
                    });
                    if then_push {
                        this.push(window, cx);
                    }
                }
            },
        );
    }

    /// Git writes a name and an address into each commit.
    fn ask_name(
        &mut self,
        message: String,
        amend: bool,
        then_push: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        // GitHub knows both already.
        let account = self.github.read(cx).account().cloned();
        let address = account.as_ref().map(|account| account.address());
        let known = account.map(|account| account.name.unwrap_or(account.login));
        ask_words(
            t("Your name for commits"),
            t(
                "Git writes it into every commit. Everyone who can see the repository can read it. It is only asked once on this computer.",
            ),
            known.unwrap_or_default(),
            t("Next"),
            move |name, window, cx| {
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                let (this, message) = (this.clone(), message.clone());
                ask_words(
                    t("Your email address for commits"),
                    t(
                        "Git writes this into every commit too. GitHub uses it to find your account, and offers one that hides your real address: github.com/settings/emails.",
                    ),
                    address.clone().unwrap_or_default(),
                    t("Commit"),
                    move |email, window, cx| {
                        let (name, email) = (name.clone(), email.trim().to_owned());
                        if email.is_empty() {
                            return;
                        }
                        let message = message.clone();
                        this.update(cx, |this, cx| {
                            this.git_work(
                                t("Committing"),
                                t("Git can't remember your name"),
                                window,
                                cx,
                                move |git, _| git.introduce(&name, &email),
                                move |this, (), window, cx| {
                                    this.commit_now(message, amend, then_push, window, cx);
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

    fn give_up(&mut self, doing: Doing, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let changes = self.git.read(cx).picture().status.changes.clone();
        ask(
            t("Give up and go back?"),
            t(
                "Everything is as it was before you started this. The app keeps the text as it is now in the history of each file.",
            ),
            vec![
                Answer::close(t("Cancel")),
                Answer::new(t("Give up"), move |window, cx| {
                    this.update(cx, |this, cx| {
                        if this.keep_versions(&changes, window, cx) {
                            this.git_work(
                                t("Going back"),
                                t("This can't be given up"),
                                window,
                                cx,
                                move |git, _| git.give_up(doing),
                                |_, (), _, _| {},
                            );
                        }
                    });
                })
                .main(),
            ],
            window,
            cx,
        );
    }

    fn switch(&mut self, branch: Branch, window: &mut Window, cx: &mut Context<Self>) {
        self.git_work(
            t("Switching"),
            t("The branch can't be changed"),
            window,
            cx,
            move |git, _| git.switch(&branch),
            |_, (), _, _| {},
        );
    }

    pub(super) fn new_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let place = self.git.read(cx).picture().status.place();
        ask_words(
            t("New branch"),
            t!(
                "It starts where “{place}” is now. Your open changes come along.",
                place
            ),
            String::new(),
            t("Create"),
            move |name, window, cx| {
                let name = branch_name(&name);
                if name.is_empty() {
                    return;
                }
                this.update(cx, |this, cx| {
                    this.git_work(
                        t("Switching"),
                        t("No branch was made"),
                        window,
                        cx,
                        move |git, _| git.new_branch(&name),
                        |_, (), _, _| {},
                    );
                });
            },
            window,
            cx,
        );
    }

    fn rename_branch(&mut self, from: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        ask_words(
            t("Rename branch"),
            t("Only the branch on this computer gets the new name."),
            from.clone(),
            t("Rename"),
            move |to, window, cx| {
                let (from, to) = (from.clone(), branch_name(&to));
                if to.is_empty() || from == to {
                    return;
                }
                this.update(cx, |this, cx| {
                    this.git_work(
                        t("Renaming"),
                        t("The branch keeps its name"),
                        window,
                        cx,
                        move |git, _| git.rename_branch(&from, &to),
                        |_, (), _, _| {},
                    );
                });
            },
            window,
            cx,
        );
    }

    fn delete_branch(
        &mut self,
        name: String,
        anyway: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let deleted = name.clone();
        self.git_try(
            t("Deleting"),
            window,
            cx,
            move |git, _| git.delete_branch(&deleted, anyway),
            move |this, result, window, cx| match result {
                Ok(()) => tell(t!("The branch “{name}” is deleted.", name), window, cx),
                Err(problem) if problem.would_lose_commits() => {
                    let this = cx.entity();
                    let words = t!("“{name}” has commits that no other branch has", name);
                    ask(
                        words,
                        t("If you delete it, these commits are lost, unless they are on a server."),
                        vec![
                            Answer::new(t("Delete it with its commits"), move |window, cx| {
                                this.update(cx, |this, cx| {
                                    this.delete_branch(name.clone(), true, window, cx);
                                });
                            }),
                            Answer::close(t("Keep it")).main(),
                        ],
                        window,
                        cx,
                    );
                }
                Err(problem) => {
                    this.git_failed(t("The branch can't be deleted"), &problem, window, cx);
                }
            },
        );
    }

    fn merge(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let merged = name.clone();
        self.git_work(
            t("Merging"),
            t("The branch can't be merged"),
            window,
            cx,
            move |git, _| git.merge(&merged),
            move |_, (), window, cx| {
                tell(
                    t!("This branch has everything of “{name}” now.", name),
                    window,
                    cx,
                );
            },
        );
    }

    fn put_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.git.read(cx).picture().status.changes.is_empty() {
            return tell(t("There are no changes to put aside."), window, cx);
        }
        let this = cx.entity();
        ask_words(
            t("Put all changes aside"),
            t(
                "Your files go back to the last commit, and the changes wait in the Git panel until you bring them back. A name helps to find them again.",
            ),
            t("Unfinished work").into(),
            t("Put aside"),
            move |name, window, cx| {
                this.update(cx, |this, cx| {
                    this.git_work(
                        t("Putting aside"),
                        t("Your changes can't be put aside"),
                        window,
                        cx,
                        move |git, _| git.put_aside(name.trim()),
                        |_, (), _, _| {},
                    );
                });
            },
            window,
            cx,
        );
    }

    fn drop_aside(
        &mut self,
        entry: usize,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        ask(
            t!("Delete “{name}”?", name),
            t("The changes that you put aside are lost."),
            vec![
                Answer::new(t("Delete"), move |window, cx| {
                    this.update(cx, |this, cx| {
                        this.git_work(
                            t("Deleting"),
                            t("These changes can't be deleted"),
                            window,
                            cx,
                            move |git, _| git.drop_aside(entry),
                            |_, (), _, _| {},
                        );
                    });
                }),
                Answer::close(t("Keep")).main(),
            ],
            window,
            cx,
        );
    }

    pub(super) fn add_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        ask_words(
            t("Add a server"),
            t(
                "The address of an empty repository, for example from GitHub: https://github.com/name/project.git",
            ),
            String::new(),
            t("Add"),
            move |address, window, cx| {
                let address = address.trim().to_owned();
                if address.is_empty() {
                    return;
                }
                this.update(cx, |this, cx| {
                    this.git_work(
                        t("Adding a server"),
                        t("The server can't be added"),
                        window,
                        cx,
                        move |git, _| git.add_remote(&address),
                        |_, (), window, cx| {
                            tell(
                                t("The server is added. Push to put your commits there."),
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
    }

    fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.git_work(
            t("Looking at the server"),
            t("The server can't be reached"),
            window,
            cx,
            |git, stop| {
                git.fetch(stop)?;
                git.status()
            },
            |_, status, window, cx| tell(news(&status), window, cx),
        );
    }

    fn pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let status = &self.git.read(cx).picture().status;
        if status.upstream.is_none() {
            let words = t("This branch isn't on a server yet, so there is nothing to pull.");
            return tell(words, window, cx);
        }
        self.git_work(
            t("Pulling"),
            t("The new commits can't be pulled"),
            window,
            cx,
            |git, stop| {
                git.fetch(stop)?;
                let status = git.status()?;
                let mut pulled = Pulled::Done;
                if status.behind > 0 && status.ahead == 0 {
                    pulled = git.join_if_clear(&status, Join::Forward, stop)?;
                }
                Ok((status, pulled))
            },
            |this, (status, pulled), window, cx| match (status.behind, status.ahead, pulled) {
                (.., Pulled::Clashes(clashes)) => {
                    this.ask_about_clashes(clashes, Join::Forward, window, cx);
                }
                (behind, 0, _) if behind > 0 => tell(
                    t!("Pulled {commits}.", commits = commits(behind)),
                    window,
                    cx,
                ),
                (0, ..) => tell(news(&status), window, cx),
                _ => this.ask_how_to_join(&status, window, cx),
            },
        );
    }

    /// Changes that aren't in a commit are in the way of the new commits.
    fn ask_about_clashes(
        &mut self,
        clashes: Vec<Change>,
        join: Join,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, taken) = (cx.entity(), clashes.clone());
        let other = this.clone();
        let names = clashes.iter().take(MOST_NAMED).map(|it| &it.name[..]);
        let mut names = names.collect::<Vec<_>>().join(", ");
        if clashes.len() > MOST_NAMED {
            names.push_str(", …");
        }
        ask(
            t("The server has a newer version"),
            t!(
                "You and the new commits changed the same place, and your changes aren't in a commit yet: {names}. You can look at both versions and choose, or use the one of the server. Yours stays in the history of the file. If you ignore it, nothing changes until you pull again.",
                names
            ),
            vec![
                Answer::close(t("Ignore for now")),
                Answer::new(t("Use the server's version"), move |window, cx| {
                    this.update(cx, |this, cx| {
                        this.pull_over(taken.clone(), join, window, cx);
                    });
                }),
                Answer::new(t("See the conflict"), move |window, cx| {
                    other.update(cx, |this, cx| {
                        this.pull_with_conflicts(clashes.clone(), join, window, cx);
                    });
                })
                .main(),
            ],
            window,
            cx,
        );
    }

    /// Takes these files as they are on the server.
    fn pull_over(
        &mut self,
        clashes: Vec<Change>,
        join: Join,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.keep_versions(&clashes, window, cx) {
            return;
        }
        self.git_work(
            t("Pulling"),
            t("The new commits can't be pulled"),
            window,
            cx,
            move |git, stop| {
                undo(git, &clashes)?;
                git.join_with_changes(&git.status()?, join, stop)
            },
            |_, (), window, cx| {
                let words = t("Pulled. The history of each file still has your version.");
                tell(words, window, cx);
            },
        );
    }

    /// The pull that someone asked for has left conflicts.
    fn show_new_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shows_next_conflict || self.conflicts(cx).is_empty() {
            return;
        }
        self.shows_next_conflict = false;
        self.show_side(Side::Git, cx);
        let words = match self.git.read(cx).picture().status.doing {
            None => t(
                "Choose what to keep in the files with “!”. Until you delete them, your changes are also put aside in the Git panel.",
            ),
            Some(_) => t(
                "Your commits and the new ones changed the same places. Solve that first. Your open changes are put aside in the Git panel until you bring them back.",
            ),
        };
        tell(words, window, cx);
        self.solve_conflicts(window, cx);
    }

    /// Puts both versions into these files.
    fn pull_with_conflicts(
        &mut self,
        clashes: Vec<Change>,
        join: Join,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.keep_versions(&clashes, window, cx) {
            return;
        }
        self.git_try(
            t("Pulling"),
            window,
            cx,
            move |git, stop| git.join_with_changes(&git.status()?, join, stop),
            move |this, result, window, cx| match result {
                Ok(()) => tell(t("Pulled. Your changes are still here."), window, cx),
                // Only the next picture of the repository names the files.
                Err(problem) if problem.is_conflict() => this.shows_next_conflict = true,
                Err(problem) => {
                    let trouble = t("The new commits can't be pulled");
                    this.git_failed(trouble, &problem, window, cx);
                }
            },
        );
    }

    fn ask_how_to_join(&mut self, status: &Status, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let answer = |words: &'static str, join: Join| {
            let this = this.clone();
            Answer::new(words, move |window, cx| {
                this.update(cx, |this, cx| {
                    this.git_work(
                        t("Pulling"),
                        t("The new commits can't be joined with yours"),
                        window,
                        cx,
                        move |git, stop| git.join_if_clear(&git.status()?, join, stop),
                        move |this, pulled, window, cx| match pulled {
                            Pulled::Clashes(clashes) => {
                                this.ask_about_clashes(clashes, join, window, cx);
                            }
                            Pulled::Done => {
                                tell(t("Both are joined. Push to share the result."), window, cx);
                            }
                        },
                    );
                });
            })
        };
        ask(
            t("Both sides have new commits"),
            t!(
                "The server has {commits}, and you have {own} that it lacks. Merge keeps both as they were and adds a commit that joins them. Rebase puts yours on top, as if you had started from the newest.",
                commits = commits(status.behind),
                own = commits(status.ahead)
            ),
            vec![
                Answer::close(t("Cancel")),
                answer(t("Rebase"), Join::Rebase),
                answer(t("Merge"), Join::Merge).main(),
            ],
            window,
            cx,
        );
    }

    fn push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.git.read(cx).picture().has_server {
            return self.publish(window, cx);
        }
        self.git_try(
            t("Pushing"),
            window,
            cx,
            |git, stop| {
                let status = git.status()?;
                if status.is_sent() {
                    return Ok(0);
                }
                git.push(&status, stop)?;
                Ok(status.ahead.max(1))
            },
            |this, result, window, cx| match result {
                Ok(0) => tell(t("The server has all your commits."), window, cx),
                Ok(_) => tell(t("Pushed. The server has all your commits now."), window, cx),
                Err(problem) if problem.is_behind() => {
                    let this = cx.entity();
                    ask(
                        t("The server has newer commits"),
                        t("Someone else pushed to this branch, or you did from another computer. Pull their commits first, then push again."),
                        vec![
                            Answer::close(t("Cancel")),
                            Answer::new(t("Pull"), move |window, cx| {
                                this.update(cx, |this, cx| this.pull(window, cx));
                            })
                            .main(),
                        ],
                        window,
                        cx,
                    );
                }
                Err(problem) => {
                    this.git_failed(t("Your commits can't be pushed"), &problem, window, cx);
                }
            },
        );
    }
}

/// Files that no commit has go to the trash.
fn undo(git: &Repository, changes: &[Change]) -> Result<(), Problem> {
    git.undo(&changes.iter().collect::<Vec<_>>())?;
    // A renamed file is back under its old name.
    let left = changes
        .iter()
        .filter(|change| change.is_only_here() || change.before.is_some())
        .filter(|change| change.path.exists());
    for change in left {
        trash::move_to_trash(&change.path).map_err(|error| {
            Problem::Refused(t!(
                "{name} is still there: {error}",
                name = change.name,
                error
            ))
        })?;
    }
    Ok(())
}

fn commits(count: usize) -> String {
    plural(count, "{count} commit", "{count} commits", &[])
}

/// What someone wants to know after looking at the server.
fn news(status: &Status) -> String {
    match (&status.upstream, status.behind) {
        (None, _) => t("This branch isn't on the server yet.").into(),
        (_, 0) => t("The server has no new commits for this branch.").into(),
        (_, count) => t!(
            "The server has {commits} for this branch.",
            commits = commits(count)
        ),
    }
}

/// People write "new idea", but a branch can't have spaces.
pub(super) fn branch_name(typed: &str) -> String {
    typed.split_whitespace().collect::<Vec<_>>().join("-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn knows_what_belongs_to_git() {
        assert!(is_of_git(Path::new("/a/.git/HEAD")));
        assert!(!is_of_git(Path::new("/a/.gitignore")));
        assert!(is_news(Path::new("/a/.git/refs/heads/main")));
        assert!(!is_news(Path::new("/a/.git/index.lock")));
        assert!(!is_news(Path::new("/a/.git/objects/ab/cdef")));
    }

    #[test]
    fn makes_names_for_branches() {
        assert_eq!(branch_name("  my new idea "), "my-new-idea");
    }
}
