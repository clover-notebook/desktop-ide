//! What the window does with sync: showing its window, getting a project from another
//! computer, and using what came in.

use clover_sync::run::{Other, Report};
use clover_sync::state::Synced;
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::{Side, Workbench};
use crate::ask::{Answer, ask, failed, tell, warn};
use crate::repository_form::{self, Question};
use crate::sync::{Sync, SyncEvent, Wanted};
use crate::sync_form::{self, Choice};
use crate::{preferences, snippets};

impl Workbench {
    pub(super) fn show_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_signed_in(cx) {
            return ask(
                t("Where should your projects meet?"),
                t(
                    "A private repository on your own GitHub account brings your projects and settings to all your computers, and to Clover Notebook in the browser. Sign in first.",
                ),
                vec![Answer::close(t("Cancel")), Self::sign_in_answer(cx)],
                window,
                cx,
            );
        }
        let this = cx.entity();
        sync_form::open(
            self.sync.clone(),
            self.folder.clone(),
            move |choice, window, cx| {
                this.update(cx, |this, cx| match choice {
                    Choice::Get(other) => this.get_synced(other, window, cx),
                    Choice::Open(folder) if folder.is_dir() => {
                        this.open_folder(&folder, window, cx);
                    }
                    Choice::Open(folder) => {
                        failed(
                            t!("{folder} isn't there.", folder = folder.display()),
                            window,
                            cx,
                        );
                    }
                });
            },
            window,
            cx,
        );
    }

    fn get_synced(&mut self, other: Other, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.projects_folder();
        let question = Question {
            title: t!("Get {name}", name = other.name),
            name: clover_sync::workspaces::folder_name(&other.name),
            detail: Some(
                t("From now on, what you change here goes to your other computers.").into(),
            ),
            act: t("Get it"),
        };
        let this = cx.entity();
        repository_form::place(
            question,
            &parent,
            move |folder, window, cx| {
                if let Err(error) = std::fs::create_dir_all(&folder) {
                    let words = t!(
                        "{folder} can't be made: {error}",
                        folder = folder.display(),
                        error
                    );
                    return failed(words, window, cx);
                }
                let synced = Synced {
                    folder: folder.clone(),
                    id: other.id.clone(),
                    name: other.name.clone(),
                    ..Synced::default()
                };
                this.update(cx, |this, cx| {
                    this.session.copies_folder = folder.parent().map(Into::into);
                    this.open_folder(&folder, window, cx);
                    this.show_side(Side::Files, cx);
                    this.sync
                        .update(cx, |sync, cx| sync.want(Wanted::Share(synced), cx));
                });
            },
            window,
            cx,
        );
    }

    pub(super) fn on_sync(
        &mut self,
        _: &Entity<Sync>,
        event: &SyncEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SyncEvent::Done(report) = event;
        let Report {
            received,
            both,
            settings,
            ..
        } = report;
        if settings.contains(&"settings.json") {
            for problem in preferences::reload(cx) {
                failed(t!("Your settings file: {problem}", problem), window, cx);
            }
        }
        if settings.contains(&"snippets.json") {
            snippets::all(cx).update(cx, |all, cx| all.read_again(cx));
        }
        if !received.is_empty() || !settings.is_empty() {
            self.files_changed(window, cx);
        }
        let name = |path: &std::path::Path| {
            let name = path.file_name().unwrap_or(path.as_os_str());
            name.to_string_lossy().into_owned()
        };
        match &both[..] {
            [] => {}
            [it] => warn(
                t!(
                    "{name} changed on two computers. Yours stays, and the other version is beside it as {other}.",
                    name = name(&it.mine),
                    other = name(&it.theirs)
                ),
                window,
                cx,
            ),
            all => warn(
                t!(
                    "{all} files changed on two computers. Yours stay, and the other versions are beside them, such as {name}.",
                    all = all.len(),
                    name = name(&all[0].theirs)
                ),
                window,
                cx,
            ),
        }
        // A text that changes by itself needs a word. The others just are there.
        let open = self
            .documents()
            .into_iter()
            .map(|it| it.read(cx).path.clone());
        let mut changed = open.filter(|path| received.contains(path));
        if let Some(path) = changed.next() {
            tell(
                t!(
                    "{name} is now as on your other computer.",
                    name = name(&path)
                ),
                window,
                cx,
            );
        }
    }
}
