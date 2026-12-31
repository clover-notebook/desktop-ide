//! Coding together: brings what others change to the editors and the disk, and what
//! happens here to the others. Whatever comes in is applied before anything of here goes
//! out again, so each side of the shared files always knows what the other one has.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clover_build::system::shelf;
use clover_git::program;
use clover_sync::workspaces::folder_name;
use clover_together::files::{Changed, Content, Edit, File, Files, differences, new_id};
use clover_together::folder::{self, Found, LARGEST, Own};
use clover_together::guest::{Ending, Phase};
use clover_together::link::Invitation;
use clover_words::t;
use clover_workspace::files::new_path;
use clover_workspace::save;
use gpui_kit::component::WindowExt;
use gpui_kit::{prelude::*, *};

use super::{Side, Workbench};
use crate::ask::{Answer, ask, failed, tell, warn};
use crate::document::{self, Document, Stores};
use crate::notebook::Wanted;
use crate::repository_form::{self, Question};
use crate::together::{Again, Carets, Here, Visit, is_visit, visits};
use crate::together_form::{self, Choice, ending_words};

/// How often to look for news. The others also collect for a moment.
const BETWEEN: Duration = Duration::from_millis(25);
/// Closed files are written once nobody changed one for this long.
const WRITE_AFTER: Duration = Duration::from_millis(300);
/// How long the copy of someone's folder stays after a visit.
const KEPT: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// The path of a file in the shared folder, as the others know it.
fn name_in(root: &Path, path: &Path) -> Option<String> {
    let name = path.strip_prefix(root).ok()?.to_str()?;
    let name = match cfg!(windows) {
        true => name.replace('\\', "/"),
        false => name.to_owned(),
    };
    (!name.is_empty()).then_some(name)
}

/// What Git leaves out isn't shared.
fn ignored(root: &Path) -> HashSet<String> {
    let find = || {
        let git = program::Repository::around(&program::find(&shelf())?, root)?;
        git.ignored(root).ok()
    };
    find().unwrap_or_default()
}

/// Something that belongs on the disk.
struct Job {
    id: String,
    name: String,
    file: File,
}

fn write(root: &Path, job: &Job, stores: &Stores) -> std::io::Result<()> {
    if !folder::stays_inside(root, &job.name) {
        return Err(std::io::Error::other(t(
            "a link in this folder leads to another place",
        )));
    }
    let path = root.join(&job.name);
    let mine = fs::read(&path).ok();
    let bytes = folder::to_bytes(&job.file, mine.as_deref());
    if mine.as_ref() == Some(&bytes) {
        return Ok(());
    }
    match &mine {
        Some(mine) => stores.history.keep(&path, mine)?,
        None => fs::create_dir_all(path.parent().unwrap_or(root))?,
    }
    save::write(&path, &bytes)?;
    if mine.is_some() {
        let _ = stores.history.record(&path, &bytes);
    }
    Ok(())
}

/// Removes the copies of visits that ended long ago.
pub(super) fn clean_visits(cx: &App) {
    cx.background_executor()
        .spawn(async {
            let entries = fs::read_dir(visits()).into_iter().flatten().flatten();
            for entry in entries {
                let changed = entry.metadata().and_then(|data| data.modified());
                let is_old = |time: std::time::SystemTime| {
                    time.elapsed().is_ok_and(|elapsed| elapsed > KEPT)
                };
                if changed.is_ok_and(is_old) {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        })
        .detach();
}

/// What to do with a name that someone else chose.
enum Name {
    Fine,
    /// Something else has it here.
    Taken,
    /// It would leave the folder through a link.
    Outside,
}

impl Workbench {
    pub(super) fn show_together(
        &mut self,
        link: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if link.is_some() && self.together.read(cx).is_on() {
            let words =
                t("You code together with someone already. Leave first, then open the link again.");
            return tell(words, window, cx);
        }
        let suggested = self.session.called.clone().or_else(|| {
            let account = self.session.github.as_ref()?;
            Some(account.login.clone())
        });
        // Someone else's folder can't be shared once more.
        let folder = self.folder.clone().filter(|folder| !is_visit(folder));
        let this = cx.entity();
        together_form::open(
            self.together.clone(),
            folder,
            link,
            suggested.unwrap_or_default(),
            move |choice, window, cx| {
                this.update(cx, |this, cx| match choice {
                    Choice::Share(name) => this.share_folder(name, window, cx),
                    Choice::Join(name, invitation) => this.join(name, invitation, window, cx),
                    Choice::GoTo(person) => this.go_to_person(person, window, cx),
                    Choice::Leave => this.leave_together(window, cx),
                });
            },
            window,
            cx,
        );
    }

    fn share_folder(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.folder.clone() else {
            return;
        };
        self.session.called = Some(name.clone());
        self.save_session(cx);
        self.together.update(cx, |together, cx| {
            together.stop();
            together.is_starting = true;
            cx.notify();
        });
        let folder = root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { folder::read(&folder, &ignored(&folder)) });
        cx.spawn_in(window, async move |this, cx| {
            let found = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let is_wanted = this.together.read(cx).is_starting;
                if !is_wanted || this.folder.as_ref() != Some(&root) {
                    return;
                }
                match found {
                    Ok(found) => this.begin_sharing(root, found, &name, window, cx),
                    Err(error) => this.together.update(cx, |together, cx| {
                        together.is_starting = false;
                        together.problem = Some(error.to_string());
                        cx.notify();
                    }),
                }
            });
        })
        .detach();
    }

    fn begin_sharing(
        &mut self,
        root: PathBuf,
        found: Found,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut here = Here::default();
        let mut files = Files::default();
        for (name, mut file) in found.files {
            let id = new_id();
            // An editor can be ahead of the disk.
            if let Some(document) = self.document_at(&root.join(&name), cx) {
                let known = file.clone();
                let content = content_of(&document, &id, Some(&known), &mut here, cx);
                file.content = content.unwrap_or(file.content);
            }
            files.put(&id, file);
            here.names.insert(id, name);
        }
        files.set_folders(&found.folders);
        let last = root.file_name().unwrap_or(root.as_os_str());
        files.set_name(&last.to_string_lossy());
        here.folders = found.folders;
        here.left_out = found.left_out;
        // Something can have happened since the disk was read.
        here.again = Some(Again::Everything);
        self.shared = here;
        let left_out = self.shared.left_out.clone();
        self.together.update(cx, |together, _| {
            together.share(root, files, name);
            together.left_out = left_out;
        });
        self.follow_together(window, cx);
    }

    fn join(
        &mut self,
        name: String,
        invitation: Invitation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session.called = Some(name.clone());
        self.save_session(cx);
        self.shared = Here::default();
        self.together
            .update(cx, |together, _| together.join(invitation, &name));
        self.follow_together(window, cx);
    }

    fn follow_together(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let running = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BETWEEN).await;
                let goes_on = this.update_in(cx, |this, window, cx| {
                    this.look_at_together(window, cx);
                    this.together.read(cx).is_on()
                });
                if !matches!(goes_on, Ok(true)) {
                    break;
                }
            }
        });
        self.together.update(cx, |together, cx| {
            together.running = Some(running);
            together.look_again(cx);
            cx.notify();
        });
    }

    fn look_at_together(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.together.update(cx, |together, _| together.hear()) {
            self.receive(window, cx);
        }
        self.tell_own_place(cx);
        self.together.update(cx, |together, cx| together.tick(cx));
        self.follow_role(cx);
        self.write_received(window, cx);
        self.read_again(window, cx);
        self.show_cursors(cx);
        let phase = self.together.read(cx).seen().phase;
        if let Some(Phase::Over(ending)) = phase {
            self.visit_is_over(ending, window, cx);
        }
    }

    /// Ends it from this side.
    pub(super) fn leave_together(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.together.read(cx).is_guest() {
            return self.visit_is_over(Ending::Left, window, cx);
        }
        self.end_together(cx);
    }

    pub(super) fn leave_before_closing(&mut self, cx: &mut Context<Self>) {
        self.finish_writing(cx);
        self.together.update(cx, |together, _| together.stop());
    }

    fn end_together(&mut self, cx: &mut Context<Self>) {
        self.finish_writing(cx);
        self.shared = Here::default();
        self.together.update(cx, |together, cx| {
            together.stop();
            cx.notify();
        });
        self.builder
            .update(cx, |builder, _| builder.is_held = false);
        self.follow_role(cx);
        Carets::show(Vec::new(), cx);
        cx.notify();
    }

    fn visit_is_over(&mut self, ending: Ending, window: &mut Window, cx: &mut Context<Self>) {
        self.end_together(cx);
        self.together
            .update(cx, |together, _| match &mut together.visit {
                Some(visit) => visit.ending = Some(ending),
                None if ending != Ending::Left => together.refusal = Some(ending),
                None => {}
            });
        let was_in = self.together.read(cx).visit.is_some();
        if was_in && ending == Ending::Left {
            return self.back_to_own_work(window, cx);
        }
        // The bar over the files or the window about it says it otherwise.
        let is_told = was_in || window.has_active_dialog(cx);
        if ending != Ending::Left && !is_told {
            warn(ending_words(ending), window, cx);
        }
    }

    /// Another folder opens, or none.
    pub(super) fn leave_folder(
        &mut self,
        next: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let together = self.together.read(cx);
        let root = together.root.as_deref();
        let is_in = together.is_on() && root.is_some() && root != next;
        let is_host = together.is_host();
        if is_in {
            self.end_together(cx);
            let words = match is_host {
                true => t("The project isn’t shared anymore, because it was closed."),
                false => t("You left."),
            };
            tell(words, window, cx);
        }
        self.together.update(cx, |together, _| {
            let visited = together.visit.as_ref().map(|visit| visit.root.as_path());
            if visited != next {
                together.visit = None;
            }
        });
    }

    pub(super) fn back_to_own_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let visit = self
            .together
            .update(cx, |together, _| together.visit.take());
        let before = visit.and_then(|visit| visit.before);
        match before.filter(|folder| folder.is_dir()) {
            Some(folder) => self.open_folder(&folder, window, cx),
            None => self.close_folder(window, cx),
        }
    }

    /// Puts the files of a visit where someone wants to keep them.
    pub(super) fn keep_visit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.folder.clone().filter(|folder| is_visit(folder)) else {
            return;
        };
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        let question = Question {
            title: t!("Keep a copy of {name}", name),
            name: name.into_owned(),
            detail: Some(t("Look at code from others before you run it.").into()),
            act: t("Keep a copy"),
        };
        let this = cx.entity();
        let done = move |folder: PathBuf, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.session.came_from_others(&folder);
                this.save_session(cx);
                let saved = this.save_all(cx);
                let (from, to) = (root.clone(), folder.clone());
                let work = cx.background_executor().spawn(async move {
                    saved.await;
                    copy(&from, &to)
                });
                cx.spawn_in(window, async move |this, cx| {
                    let copied = work.await;
                    let _ = this.update_in(cx, |this, window, cx| match copied {
                        Ok(()) if this.together.read(cx).is_on() => {
                            tell(
                                t!("The copy is in {folder}.", folder = folder.display()),
                                window,
                                cx,
                            );
                        }
                        Ok(()) => this.open_folder(&folder, window, cx),
                        Err(error) => {
                            failed(t!("It can't be saved: {error}.", error), window, cx);
                        }
                    });
                })
                .detach();
            });
        };
        repository_form::place(question, &self.projects_folder(), done, window, cx);
    }

    // What others do.

    /// Makes a place for the files of the person who let us in.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<PathBuf> {
        let (name, person) = {
            let together = self.together.read(cx);
            let members = &together.seen().members;
            let host = members.iter().find(|member| member.id == 0);
            (
                folder_name(&together.files()?.name()),
                host.map(|host| host.name.clone()).unwrap_or_default(),
            )
        };
        let root = visits().join(new_id()).join(name);
        self.session.came_from_others(&visits());
        self.save_session(cx);
        if let Err(error) = fs::create_dir_all(&root) {
            self.end_together(cx);
            failed(t!("It can't be saved: {error}.", error), window, cx);
            return None;
        }
        let before = match self.together.read(cx).visit.as_ref() {
            // Someone who joins again came from the same place.
            Some(visit) => visit.before.clone(),
            None => self.folder.clone().filter(|folder| !is_visit(folder)),
        };
        self.together.update(cx, |together, _| {
            together.root = Some(root.clone());
            together.visit = Some(Visit {
                root: root.clone(),
                person,
                before,
                is_coming: true,
                ending: None,
            });
        });
        Some(root)
    }

    fn receive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.together
            .update(cx, |together, cx| together.look_again(cx));
        let known = self.together.read(cx).root.clone();
        let Some(root) = known.or_else(|| self.enter(window, cx)) else {
            return;
        };
        let received = self
            .together
            .update(cx, |together, _| Some(together.files_mut()?.receive()));
        let Some(mut received) = received else {
            return;
        };
        // Names become free before others take them.
        let held = std::mem::take(&mut self.shared.held);
        let is_new = |it: &Changed| it.before.is_none();
        received.files.sort_by_key(|it| match &it.after {
            None => 0,
            Some(after) if it.before.as_ref().is_some_and(|it| it.name != after.name) => 1,
            _ => 2 + u8::from(is_new(it)),
        });
        self.note_other_build(&received.files, cx);
        let mut own = Vec::new();
        for change in received.files {
            self.take_change(&root, change, &mut own, window, cx);
        }
        for id in held {
            let together = self.together.read(cx);
            let after = together.files().and_then(|files| files.known().get(&id));
            if !self.shared.names.contains_key(&id)
                && let Some(after) = after.cloned()
            {
                let change = Changed {
                    id,
                    before: None,
                    after: Some(after),
                    edits: HashMap::new(),
                };
                self.take_change(&root, change, &mut own, window, cx);
            }
        }
        if received.others {
            self.take_folders(&root, cx);
        }
        self.shared.last_change = Some(Instant::now());
        self.put(own, cx);
    }

    fn take_change(
        &mut self,
        root: &Path,
        change: Changed,
        own: &mut Vec<Own>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = change.id.clone();
        let old = self.shared.names.get(&id).cloned();
        let Some(after) = change.after.clone() else {
            if let Some(name) = self.shared.forget(&id) {
                self.delete_received(&root.join(name), window, cx);
            }
            return;
        };
        let is_renamed = old.as_ref() != Some(&after.name);
        let mut name = after.name.clone();
        if is_renamed {
            match self.look_at_name(root, &id, old.as_deref(), &name) {
                Name::Fine => {}
                _ if !self.together.read(cx).is_host() => {
                    // Whoever shares gives it another name.
                    self.shared.held.insert(id.clone());
                    name = match old.clone() {
                        Some(old) => old,
                        None => return,
                    };
                }
                Name::Taken => {
                    let here = &self.shared;
                    name = folder::free_name(&name, |name| {
                        here.is_taken(name, &id) || root.join(name).symlink_metadata().is_ok()
                    });
                    let file = File {
                        name: name.clone(),
                        ..after.clone()
                    };
                    own.push(Own::Put(id.clone(), file));
                }
                Name::Outside => {
                    // What is here under its old name stays.
                    self.shared.forget(&id);
                    own.push(Own::Removed(id));
                    let words = t!(
                        "{name} can't be added by others: a link in your folder leads to another place.",
                        name
                    );
                    return warn(words, window, cx);
                }
            }
        }
        match &old {
            Some(old) if *old != name => {
                let (from, to) = (root.join(old), root.join(&name));
                self.rename_received(&id, &from, &to, name.clone(), window, cx);
            }
            Some(_) => {}
            None => {
                let here = &mut self.shared;
                here.names.insert(id.clone(), name.clone());
                here.touched.insert(name.clone());
            }
        }
        let is_other = |before: &File| before.content != after.content;
        if old.is_none() || change.before.as_ref().is_none_or(is_other) {
            self.take_text(&root.join(&name), change, window, cx);
        }
    }

    fn look_at_name(&self, root: &Path, id: &str, old: Option<&str>, name: &str) -> Name {
        let here = &self.shared;
        let is_same = old.is_some_and(|old| old.to_lowercase() == name.to_lowercase());
        if !folder::stays_inside(root, name) {
            Name::Outside
        } else if here.is_taken(name, id)
            || (!is_same && root.join(name).symlink_metadata().is_ok())
        {
            Name::Taken
        } else {
            Name::Fine
        }
    }

    fn delete_received(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let history = cx.global::<Stores>().history.clone();
        if let Ok(bytes) = fs::read(path) {
            if history.keep(path, &bytes).is_err() {
                // Nothing may get lost, so the file stays, only not shared anymore.
                return;
            }
            let _ = fs::remove_file(path);
        }
        if let Some(document) = self.document_at(path, cx)
            && document.read(cx).dirty
        {
            let _ = history.keep(path, &document.read(cx).bytes(cx));
        }
        self.deleted(path, window, cx);
    }

    fn rename_received(
        &mut self,
        id: &str,
        from: &Path,
        to: &Path,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let made = to.parent().map_or(Ok(()), fs::create_dir_all);
        let is_moved = made.and_then(|()| fs::rename(from, to)).is_ok();
        let here = &mut self.shared;
        let old = here.names.insert(id.to_owned(), name.clone());
        here.touched.extend(old);
        here.touched.insert(name);
        if !is_moved {
            here.unwritten.insert(id.to_owned());
        }
        self.move_history(from, to, cx);
        self.follow_moved(from, to, window, cx);
    }

    /// Brings a new text to the editor, or later to the disk.
    fn take_text(
        &mut self,
        path: &Path,
        change: Changed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Changed {
            id,
            before,
            after: Some(after),
            mut edits,
        } = change
        else {
            return;
        };
        let document = self.document_at(path, cx);
        let document = document.filter(|document| document.read(cx).has_text());
        let Some(document) = document else {
            self.shared.unwritten.insert(id);
            return;
        };
        let view = document.read(cx).notebook().cloned();
        match (&after.content, view) {
            (Content::Text(new), None) => {
                let old = before.as_ref().and_then(|file| file.text(None));
                let edits = edits.remove(&None).unwrap_or_default();
                let old = old.unwrap_or_default().to_owned();
                document.update(cx, |document, cx| {
                    document.take_from_others(&old, new, &edits, window, cx);
                });
            }
            (
                Content::Notebook {
                    cells,
                    mode,
                    language,
                },
                Some(view),
            ) => {
                let entity = view.entity_id();
                if !self.shared.has_cells(&id, entity) {
                    // Its cells get to know which of them are those of the others.
                    let known = before.as_ref().or(Some(&after));
                    content_of(&document, &id, known, &mut self.shared, cx);
                }
                let here = &self.shared;
                let wanted = cells.iter().map(|cell| {
                    let old = before.as_ref().and_then(|file| file.text(Some(&cell.id)));
                    let old = old.unwrap_or_default().to_owned();
                    let edits = edits.remove(&Some(cell.id.clone())).unwrap_or_default();
                    let new = cell.source.clone();
                    let lead = move |now: &str| {
                        let edits = match now == old && !edits.is_empty() {
                            true => edits,
                            false => differences(now, &new),
                        };
                        let pair = |edit: Edit| (edit.range, edit.new);
                        edits.into_iter().map(pair).collect()
                    };
                    Wanted {
                        id: here.number_of(&id, &cell.id),
                        kind: cell.kind,
                        source: cell.source.clone(),
                        edits: Box::new(lead),
                    }
                });
                let wanted: Vec<_> = wanted.collect();
                let (mode, language) = (*mode, language.clone());
                let numbers = view.update(cx, |view, cx| {
                    view.take_from_others(wanted, mode, language, window, cx)
                });
                let ids = cells.iter().map(|cell| cell.id.clone());
                let ids = numbers.into_iter().zip(ids).collect();
                self.shared.note_cells(&id, entity, ids);
            }
            // It became something else, such as a picture instead of a text.
            _ => {
                let mine = document.read(cx).bytes(cx);
                let _ = cx.global::<Stores>().history.keep(path, &mine);
                document.update(cx, |document, cx| document.discard(cx));
                self.shared.unwritten.insert(id);
            }
        }
    }

    fn take_folders(&mut self, root: &Path, cx: &mut Context<Self>) {
        let together = self.together.read(cx);
        let Some(wanted) = together.files().map(Files::folders) else {
            return;
        };
        let is_fine = |name: &&String| folder::is_path(name) && folder::stays_inside(root, name);
        for name in wanted.iter().filter(is_fine) {
            let _ = fs::create_dir_all(root.join(name));
        }
        // Inner folders come after the ones around them.
        let gone: Vec<_> = self.shared.folders.difference(&wanted).collect();
        for name in gone.into_iter().rev() {
            // Only an empty one goes.
            let _ = fs::remove_dir(root.join(name));
        }
        let here = &mut self.shared;
        here.touched.extend(wanted.iter().cloned());
        here.folders = wanted;
    }

    /// Someone else changed how the project is built. Reading that would already run code
    /// of theirs, so it waits until someone here looked at it.
    fn note_other_build(&mut self, files: &[Changed], cx: &mut Context<Self>) {
        let root = self.together.read(cx).root.clone();
        if !root.is_some_and(|root| self.session.is_trusted(&root)) {
            // Nothing is read before someone trusts it.
            return;
        }
        let is_part = |change: &&Changed| {
            let names = [&change.before, &change.after].into_iter().flatten();
            let mut names = names.map(|file| file.name.as_str());
            names.any(folder::is_about_building)
        };
        let Some(change) = files.iter().find(is_part) else {
            return;
        };
        let file = change.after.as_ref().or(change.before.as_ref());
        let name = file.map(|file| file.name.clone()).unwrap_or_default();
        self.builder.update(cx, |builder, _| builder.is_held = true);
        self.together.update(cx, |together, cx| {
            let id = &change.id;
            let writers = together.cursors().into_iter();
            let mut writers = writers.filter(|(file, ..)| file == id);
            // Two people can be there, and then nobody knows who it was.
            let writer = match (writers.next(), writers.next()) {
                (Some((_, _, caret)), None) => caret.name.to_string(),
                _ => String::new(),
            };
            together.built_by = Some((writer, name));
            cx.notify();
        });
    }

    /// Whether a build would use what someone else changed before anyone here saw it.
    pub(super) fn waits_for_look(&self, cx: &App) -> bool {
        self.builder.read(cx).is_held
    }

    pub(super) fn ask_about_build(
        &mut self,
        again: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let together = self.together.read(cx);
        let Some((_, file)) = together.built_by.clone() else {
            self.use_other_build(cx);
            return again(self, window, cx);
        };
        let path = together.root.as_ref().map(|root| root.join(&file));
        let (this, look) = (cx.entity(), cx.entity());
        let answers = vec![
            Answer::close(t("Cancel")),
            Answer::new(t("Look at it"), move |window, cx| {
                if let Some(path) = path.as_ref().filter(|path| path.is_file()) {
                    look.update(cx, |this, cx| drop(this.open_file(path, window, cx)));
                }
            }),
            Answer::new(t("Use it"), move |window, cx| {
                this.update(cx, |this, cx| {
                    this.use_other_build(cx);
                    again(this, window, cx);
                });
            })
            .main(),
        ];
        ask(
            t!("Use {file} from someone else?", file),
            t(
                "It says how the project is built, and can run commands on this computer. Look at what changed first.",
            ),
            answers,
            window,
            cx,
        );
    }

    /// Someone looked at it, or wants to build anyway.
    pub(super) fn use_other_build(&mut self, cx: &mut Context<Self>) {
        if !self.builder.read(cx).is_held {
            return;
        }
        self.together.update(cx, |together, cx| {
            together.built_by = None;
            cx.notify();
        });
        self.builder.update(cx, |builder, cx| {
            builder.is_held = false;
            builder.read_again(cx);
        });
        self.set_up_code(cx);
    }

    fn jobs(&self, root: &Path, ids: BTreeSet<String>, cx: &App) -> Vec<Job> {
        let together = self.together.read(cx);
        let jobs = ids.into_iter().filter_map(|id| {
            let name = self.shared.names.get(&id)?.clone();
            let file = together.files()?.known().get(&id)?.clone();
            let is_open = self
                .document_at(&root.join(&name), cx)
                .is_some_and(|document| document.read(cx).has_text());
            // An editor saves by itself, unless the file isn't what it shows anymore.
            let is_text = !matches!(file.content, Content::Bytes(_));
            let shows = is_open && is_text;
            (!shows || !root.join(&name).exists()).then_some(Job { id, name, file })
        });
        jobs.collect()
    }

    fn write_received(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let together = self.together.read(cx);
        let here = &self.shared;
        let is_quiet = here
            .last_change
            .is_none_or(|last| last.elapsed() > WRITE_AFTER);
        let is_coming = together.visit.as_ref().is_some_and(|visit| visit.is_coming);
        let Some(root) = together.root.clone().filter(|_| here.writing.is_empty()) else {
            return;
        };
        if here.unwritten.is_empty() {
            if is_coming && together.is_on() {
                self.show_visit(&root, window, cx);
            }
            return;
        }
        if !is_quiet && !is_coming {
            return;
        }
        let ids = std::mem::take(&mut self.shared.unwritten);
        let jobs = self.jobs(&root, ids, cx);
        self.shared.writing = jobs.iter().map(|job| job.id.clone()).collect();
        let stores = cx.global::<Stores>().clone();
        let place = root.clone();
        let work = cx.background_executor().spawn(async move {
            let written = jobs.into_iter().map(|job| {
                let done = write(&place, &job, &stores);
                (job.id, job.name, done)
            });
            written.collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let written = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.together.read(cx).root.as_ref() == Some(&root) {
                    this.was_written(&root, written, window, cx);
                }
            });
        })
        .detach();
    }

    fn was_written(
        &mut self,
        root: &Path,
        written: Vec<(String, String, std::io::Result<()>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (id, name, done) in written {
            let here = &mut self.shared;
            here.writing.remove(&id);
            here.touched.insert(name.clone());
            let now = here.names.get(&id).cloned();
            match done {
                Ok(()) => drop(here.failed.remove(&id)),
                Err(error) if here.failed.insert(id.clone()) => {
                    failed(
                        t!("{name} can't be saved: {error}", name, error),
                        window,
                        cx,
                    );
                }
                Err(_) => {}
            }
            let here = &mut self.shared;
            if now.as_ref() != Some(&name) && here.id_of(&name).is_none() {
                // It got another name or was deleted meanwhile.
                let _ = fs::remove_file(root.join(&name));
                if now.is_some() {
                    here.unwritten.insert(id);
                }
            }
        }
    }

    /// Before everything ends, what came in last goes to the disk too.
    fn finish_writing(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.together.read(cx).root.clone() else {
            return;
        };
        let here = &mut self.shared;
        let mut ids = std::mem::take(&mut here.unwritten);
        ids.append(&mut here.writing);
        let stores = cx.global::<Stores>().clone();
        for job in self.jobs(&root, ids, cx) {
            if let Err(error) = write(&root, &job, &stores) {
                eprintln!("{} can't be saved: {error}", job.name);
            }
        }
    }

    /// All files of the person are here now.
    fn show_visit(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.together.update(cx, |together, _| {
            if let Some(visit) = &mut together.visit {
                visit.is_coming = false;
            }
        });
        window.close_all_dialogs(cx);
        self.open_folder(root, window, cx);
        self.side = Some(Side::Files);
        self.together.update(cx, |together, cx| together.tick(cx));
        self.go_to_person(0, window, cx);
        cx.notify();
    }

    // What happens here.

    /// The text of an open file changed, or someone opened it.
    pub(super) fn share_document(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        let together = self.together.read(cx);
        let Some(root) = together.root.clone().filter(|_| together.may_write()) else {
            return;
        };
        let read = document.read(cx);
        if read.untitled || read.beside.is_some() || !read.has_text() {
            return;
        }
        let Some(name) = name_in(&root, &read.path) else {
            return;
        };
        let Some(id) = self.shared.id_of(&name).map(str::to_owned) else {
            // Whether it is shared at all is known once the folder was read again.
            if !self.shared.left_out.contains(&name) {
                self.shared.wants_again(Again::Files([name].into()));
            }
            return;
        };
        let known = together.files().and_then(|files| files.known().get(&id));
        let known = known.cloned();
        let content = content_of(document, &id, known.as_ref(), &mut self.shared, cx);
        let Some(content) = content else { return };
        let format = known.map(|known| known.format).unwrap_or_default();
        let file = File {
            name,
            content,
            format,
        };
        self.put(vec![Own::Put(id, file)], cx);
    }

    /// Someone opened a file. Its editor can lag behind the others.
    pub(super) fn opened_together(
        &mut self,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let together = self.together.read(cx);
        let Some(root) = together.root.clone().filter(|_| together.is_on()) else {
            return;
        };
        let (only_looks, path) = (together.only_looks(), document.read(cx).path.clone());
        let Some(name) = name_in(&root, &path) else {
            return;
        };
        document.update(cx, |document, cx| document.look_only(only_looks, cx));
        self.together
            .update(cx, |together, _| together.is_moved = true);
        let here = &self.shared;
        let id = here.id_of(&name).map(str::to_owned);
        let is_behind = id.as_ref().is_some_and(|id| {
            here.unwritten.contains(id) || here.writing.contains(id) || here.failed.contains(id)
        });
        let Some(id) = id.filter(|_| is_behind || only_looks) else {
            return self.share_document(document, cx);
        };
        self.catch_up(id, &path, window, cx);
    }

    /// Gives a file the text that the others have.
    fn catch_up(&mut self, id: String, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let files = self.together.read(cx).files();
        let Some(file) = files.and_then(|files| files.known().get(&id)).cloned() else {
            return;
        };
        let change = Changed {
            id,
            before: None,
            after: Some(file),
            edits: HashMap::new(),
        };
        self.take_text(path, change, window, cx);
    }

    fn put(&mut self, own: Vec<Own>, cx: &mut Context<Self>) {
        if own.is_empty() {
            return;
        }
        let shared = &mut self.shared;
        self.together.update(cx, |together, _| {
            if !together.may_write() {
                return;
            }
            for change in own {
                match change {
                    // It stays only here, like every file that is too large.
                    Own::Put(_, file) if file.size() as u64 > LARGEST => {}
                    Own::Put(id, file) => {
                        shared.names.insert(id.clone(), file.name.clone());
                        if let Some(files) = together.files_mut() {
                            files.put(&id, file);
                        }
                    }
                    Own::Removed(id) => {
                        shared.forget(&id);
                        if let Some(files) = together.files_mut() {
                            files.remove(&id);
                        }
                    }
                }
            }
            together.changed();
        });
    }

    /// Someone here gave a file or a folder another name.
    pub(super) fn moved_together(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let together = self.together.read(cx);
        let Some(root) = together.root.clone().filter(|_| together.may_write()) else {
            return;
        };
        let mut own = Vec::new();
        for (id, name) in &self.shared.names {
            let Some(path) = new_path(&root.join(name), from, to) else {
                continue;
            };
            let known = together.files().and_then(|files| files.known().get(id));
            let name = name_in(&root, &path).filter(|name| folder::is_path(name));
            own.push(match (name, known) {
                (Some(name), Some(known)) => Own::Put(
                    id.clone(),
                    File {
                        name,
                        ..known.clone()
                    },
                ),
                _ => Own::Removed(id.clone()),
            });
        }
        let touched = own.iter().filter_map(|change| match change {
            Own::Put(id, file) => Some([self.shared.names.get(id)?.clone(), file.name.clone()]),
            Own::Removed(_) => None,
        });
        let touched: Vec<_> = touched.flatten().collect();
        self.shared.touched.extend(touched);
        self.put(own, cx);
        self.shared.wants_again(Again::Everything);
    }

    pub(super) fn deleted_together(&mut self, path: &Path, cx: &mut Context<Self>) {
        let together = self.together.read(cx);
        let Some(root) = together.root.clone().filter(|_| together.may_write()) else {
            return;
        };
        let names = self.shared.names.iter();
        let below = names.filter(|(_, name)| root.join(name).starts_with(path));
        let own = below.map(|(id, _)| Own::Removed(id.clone())).collect();
        self.put(own, cx);
        self.shared.wants_again(Again::Everything);
    }

    /// Something in the folder changed on the disk, by anyone.
    pub(super) fn changed_together(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let together = self.together.read(cx);
        if together.only_looks() {
            return self.put_back(paths, window, cx);
        }
        let Some(root) = together.root.clone().filter(|_| together.may_write()) else {
            return;
        };
        let here = &self.shared;
        let mut files = BTreeSet::new();
        for path in paths {
            let Some(name) = name_in(&root, path) else {
                continue;
            };
            let mut around = path.ancestors().filter_map(|path| name_in(&root, path));
            if around.any(|name| here.left_out.contains(&name)) {
                continue;
            }
            if here.id_of(&name).is_none() || !path.is_file() {
                return self.shared.wants_again(Again::Everything);
            }
            files.insert(name);
        }
        if !files.is_empty() {
            self.shared.wants_again(Again::Files(files));
        }
    }

    /// For someone who may only look, the files stay as the others have them, whatever a
    /// program does to them here.
    fn put_back(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let together = self.together.read(cx);
        let Some((root, files)) = together.root.clone().zip(together.files()) else {
            return;
        };
        let here = &self.shared;
        let is_other = |id: &String, name: &String| {
            let Some(known) = files.known().get(id) else {
                return false;
            };
            let mut file = folder::read_file(&root.join(name), name).ok().flatten();
            if let Some(file) = &mut file {
                folder::keep_ids(file, known);
            }
            file.is_none_or(|file| file.content != known.content)
        };
        let names = here.names.iter().filter(|(id, name)| {
            let path = root.join(name);
            let is_coming = here.unwritten.contains(*id) || here.writing.contains(*id);
            !is_coming && paths.iter().any(|changed| path.starts_with(changed))
        });
        let others = names.filter(|(id, name)| is_other(id, name));
        let others: Vec<_> = others
            .map(|(id, name)| (id.clone(), root.join(name)))
            .collect();
        for (id, path) in others {
            if !path.exists() {
                self.shared.unwritten.insert(id.clone());
            }
            self.catch_up(id, &path, window, cx);
        }
    }

    /// Reads what may have changed on the disk.
    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let together = self.together.read(cx);
        let here = &self.shared;
        let is_busy = here.is_reading || !here.writing.is_empty() || !here.unwritten.is_empty();
        if is_busy || here.again.is_none() || !together.may_write() {
            return;
        }
        let Some(root) = together.root.clone() else {
            return;
        };
        let here = &mut self.shared;
        let Some(again) = here.again.take() else {
            return;
        };
        here.is_reading = true;
        here.touched.clear();
        let mut again = again;
        if let Again::Files(names) = &mut again {
            // An open file goes to the others from its editor.
            let open: Vec<_> = names
                .iter()
                .filter(|name| self.is_edited(&root, name, cx))
                .cloned()
                .collect();
            for name in open {
                if self.shared.id_of(&name).is_some() {
                    names.remove(&name);
                }
            }
        }
        let (place, asked) = (root.clone(), again.clone());
        let work = cx.background_executor().spawn(async move {
            match &asked {
                Again::Everything => folder::read(&place, &ignored(&place)),
                Again::Files(names) => {
                    let mut found = Found::default();
                    let ignored = match names.is_empty() {
                        true => HashSet::new(),
                        false => ignored(&place),
                    };
                    for name in names {
                        let is_ignored = Path::new(name)
                            .ancestors()
                            .any(|path| path.to_str().is_some_and(|path| ignored.contains(path)));
                        let is_fine = folder::is_path(name) && !is_ignored;
                        let file = match is_fine {
                            true => folder::read_file(&place.join(name), name)?,
                            false => None,
                        };
                        match file {
                            Some(file) => drop(found.files.insert(name.clone(), file)),
                            None => drop(found.left_out.insert(name.clone())),
                        }
                    }
                    Ok(found)
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.together.read(cx).root.as_ref() == Some(&root) {
                    this.was_read(&root, again, found, window, cx);
                }
            });
        })
        .detach();
    }

    /// Whether the text of a file is in an editor here.
    fn is_edited(&self, root: &Path, name: &str, cx: &App) -> bool {
        let document = self.document_at(&root.join(name), cx);
        document.is_some_and(|document| document.read(cx).has_text())
    }

    fn was_read(
        &mut self,
        root: &Path,
        again: Again,
        found: std::io::Result<Found>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shared.is_reading = false;
        let found = match found {
            Ok(found) => found,
            // One of a few files is gone, so all have to be compared.
            Err(_) if again != Again::Everything => {
                return self.shared.wants_again(Again::Everything);
            }
            Err(error) => {
                let words = t!("New files aren’t shared: {error}", error);
                return warn(words, window, cx);
            }
        };
        let together = self.together.read(cx);
        let Some(files) = together.files() else {
            return;
        };
        let here = &self.shared;
        let names = match &again {
            Again::Everything => here.names.clone(),
            Again::Files(asked) => {
                let known = here.names.iter().filter(|(_, name)| asked.contains(*name));
                let known = known.map(|(id, name)| (id.clone(), name.clone()));
                known.collect()
            }
        };
        let (folders, left_out) = (found.folders.clone(), found.left_out.clone());
        let is_busy = |name: &str| {
            here.is_behind(name) || (here.id_of(name).is_some() && self.is_edited(root, name, cx))
        };
        let own = folder::own_changes(found, &names, files.known(), is_busy);
        let was_touched = !here.touched.is_empty();
        let new: Vec<PathBuf> = own
            .iter()
            .filter_map(|change| match change {
                Own::Put(_, file) => Some(root.join(&file.name)),
                Own::Removed(_) => None,
            })
            .collect();
        self.put(own, cx);
        let here = &mut self.shared;
        if again == Again::Everything {
            here.left_out = left_out.clone();
            self.together.update(cx, |together, cx| {
                if together.left_out != left_out {
                    together.left_out = left_out;
                    cx.notify();
                }
            });
            if !was_touched {
                here.folders.clone_from(&folders);
                self.together.update(cx, |together, _| {
                    if let Some(files) = together.files_mut() {
                        files.set_folders(&folders);
                    }
                    together.changed();
                });
            }
        } else {
            here.left_out.extend(left_out);
        }
        if was_touched {
            self.shared.wants_again(Again::Everything);
        }
        for path in new {
            if let Some(document) = self.document_at(&path, cx) {
                self.share_document(&document, cx);
            }
        }
    }

    // Where everyone is.

    fn tell_own_place(&mut self, cx: &mut Context<Self>) {
        let own = self.own_place(cx);
        self.together.update(cx, |together, _| {
            if together.own == own {
                return;
            }
            let place = own.as_ref().and_then(|(id, cell, anchor, head)| {
                let files = together.files()?;
                Some(files.place(id, cell.as_deref(), *anchor, *head))
            });
            together.own = own;
            together.move_to(place);
        });
    }

    fn own_place(&self, cx: &App) -> Option<(String, Option<String>, usize, usize)> {
        let together = self.together.read(cx);
        let root = together.root.as_ref()?;
        let document = self.active_document()?;
        let read = document.read(cx);
        let id = self.shared.id_of(&name_in(root, &read.path)?)?;
        let cell = match read.notebook() {
            Some(view) => {
                let view = view.read(cx);
                let cell = self.shared.id_of_cell(id, view.chosen());
                Some(cell?.to_owned())
            }
            None => None,
        };
        let (anchor, head) = read.editor_in_use(cx).map_or((0, 0), |editor| {
            let editor = editor.read(cx);
            let range = editor.selected_range();
            match editor.is_selection_reversed() {
                true => (range.end, range.start),
                false => (range.start, range.end),
            }
        });
        Some((id.to_owned(), cell, anchor, head))
    }

    fn show_cursors(&mut self, cx: &mut Context<Self>) {
        let is_moved = self
            .together
            .update(cx, |together, _| std::mem::take(&mut together.is_moved));
        if !is_moved {
            return Carets::let_names_fade(cx);
        }
        let together = self.together.read(cx);
        let Some(root) = together.root.clone() else {
            return;
        };
        let mut all = Vec::new();
        for (id, cell, caret) in together.cursors() {
            let Some(name) = self.shared.names.get(&id) else {
                continue;
            };
            let Some(document) = self.document_at(&root.join(name), cx) else {
                continue;
            };
            let read = document.read(cx);
            let editors = match (read.notebook(), cell) {
                (Some(view), Some(cell)) => {
                    let number = self.shared.number_of(&id, &cell);
                    let editor = number.and_then(|number| view.read(cx).editor_of(number));
                    editor.into_iter().collect()
                }
                _ => read.editors(cx),
            };
            all.extend(editors.into_iter().map(|editor| (editor, caret.clone())));
        }
        Carets::show(all, cx);
    }

    pub(super) fn go_to_person(
        &mut self,
        person: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let together = self.together.read(cx);
        let found = together.place_of(person).cloned().and_then(|place| {
            let name = self.shared.names.get(&place.file)?;
            let range = together.files()?.find(&place);
            let path = together.root.as_ref()?.join(name);
            Some((place, path, range))
        });
        let Some((place, path, range)) = found else {
            return;
        };
        let range = range.map(|(anchor, head)| anchor.min(head)..anchor.max(head));
        self.remember_place(cx);
        let Some(document) = self.open_file(&path, window, cx) else {
            return;
        };
        let Some(view) = document.read(cx).notebook().cloned() else {
            return self.open_range(&path, range.unwrap_or(0..0), window, cx);
        };
        let here = &self.shared;
        let number = place
            .cell
            .and_then(|cell| here.number_of(&place.file, &cell));
        view.update(cx, |view, cx| {
            if let Some(index) = number.and_then(|number| view.index_of(number)) {
                match range.filter(|_| view.editor_of(number.unwrap_or_default()).is_some()) {
                    Some(range) => view.select(index, range, window, cx),
                    None => view.go_to(index, cx),
                }
            }
        });
    }

    /// Whoever may only look can't write in any file.
    fn follow_role(&mut self, cx: &mut Context<Self>) {
        let together = self.together.read(cx);
        let only_looks = together.only_looks();
        let root = together.root.clone();
        if self.explorer.read(cx).only_looks != only_looks {
            self.explorer.update(cx, |explorer, cx| {
                explorer.only_looks = only_looks;
                cx.notify();
            });
            // What a program made here meanwhile belongs to the project now.
            self.shared.wants_again(Again::Everything);
        }
        for document in self.documents() {
            let is_shared = root
                .as_ref()
                .is_some_and(|root| document.read(cx).path.starts_with(root));
            let on = only_looks && is_shared;
            if document.read(cx).only_looks() != on {
                document.update(cx, |document, cx| document.look_only(on, cx));
            }
        }
    }

    /// Whether the others have this file too, so that closing it can't take back what is
    /// in it.
    pub(super) fn is_shared(&self, path: &Path, cx: &App) -> bool {
        let together = self.together.read(cx);
        let name = together.root.as_ref().and_then(|root| name_in(root, path));
        together.is_on() && name.is_some_and(|name| self.shared.id_of(&name).is_some())
    }
}

/// The text of an open file as the others know it. `None` for what isn't text.
fn content_of(
    document: &Entity<Document>,
    id: &str,
    known: Option<&File>,
    here: &mut Here,
    cx: &App,
) -> Option<Content> {
    let read = document.read(cx);
    match &read.content {
        document::Content::Text(editor) => Some(Content::Text(editor.read(cx).text().to_string())),
        document::Content::Notebook(view) => {
            let entity = view.entity_id();
            let view = view.read(cx);
            let (mode, language) = (view.mode(), view.language_inside());
            Some(here.cells_of(id, entity, view.cell_texts(cx), mode, language, known))
        }
        _ => None,
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        match entry.file_type()?.is_dir() {
            true => copy(&from, &to)?,
            false => drop(fs::copy(from, to)?),
        }
    }
    Ok(())
}
