//! Moving functions, types and macros to another file.

use std::fs;
use std::path::Path;
use std::rc::Rc;

use clover_language::lsp_types::{Range, TextEdit, WorkspaceEdit};
use clover_language::{clangd, convert, format};
use clover_templates::code::Style;
use clover_toolchain::language::{self, Language};
use clover_words::{plural, t};
use clover_workspace::files;
use gpui_kit::*;

use super::Workbench;
use super::code::{Doubt, explain, still_there};
use super::new_code::{HEADERS, read, targets};
use crate::ask::{failed, tell};
use crate::code::moving::Found;
use crate::code_form::{likely, short};
use crate::moving_form::{self, Around, Chosen};

impl Workbench {
    pub(super) fn move_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let document = document.read(cx);
        let is_code = matches!(document.language, "c" | "cpp") && document.notebook().is_none();
        let editor = document.editor_in_use(cx).filter(|_| is_code);
        let Some(editor) = editor else {
            let words = t("This works in source files and headers, not in notebooks yet.");
            return tell(words, window, cx);
        };
        let path = document.path.clone();
        let selection = editor.read(cx).selected_range();
        let texts = self.code.update(cx, |code, cx| code.texts(cx));
        let asked = self
            .code
            .update(cx, |code, cx| code.at(&path, selection.start, cx));
        let Some(asked) = asked else {
            let status = self.code.read(cx).status.clone();
            return tell(explain(&status), window, cx);
        };
        let open = self.open_texts(cx);
        let folders = self.include_folders(cx);
        let graph = (self.includes(folders.clone(), cx), folders);
        let root = self.folder.clone();
        let place = (path.clone(), selection);
        let found = self.code.update(cx, |code, cx| {
            code.moving(asked, place, open.clone(), root, graph, cx)
        });
        let mut paths: Vec<_> = self.files.iter().chain(open.keys()).cloned().collect();
        paths.retain(|path| language::of_source(path).is_some() || language::is_header(path));
        paths.sort();
        paths.dedup();
        let root = self.folder.clone();
        let root = root.or_else(|| path.parent().map(Path::to_owned));
        let around = cx.background_executor().spawn(async move {
            let headers = paths.iter().filter(|path| language::is_header(path));
            let headers: Vec<_> = headers
                .take(HEADERS)
                .filter_map(|path| read(path))
                .collect();
            let root = root.unwrap_or_default();
            let names: Vec<_> = paths.iter().map(|path| short(&root, path)).collect();
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            Around {
                style: Style::of(Language::C, &names, &headers),
                files: paths,
                open,
                root,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let (found, around) = (found.await, around.await);
            let _ = this.update_in(cx, |_, window, cx| match found {
                Ok(found) => {
                    let (this, found) = (cx.entity(), Rc::new(found));
                    let known = found.clone();
                    let done = move |chosen: Chosen, window: &mut Window, cx: &mut App| {
                        this.update(cx, |this, cx| {
                            this.check_moving(known.clone(), chosen, texts, window, cx);
                        });
                    };
                    moving_form::open(found, around, done, window, cx);
                }
                Err(why) => failed(why, window, cx),
            });
        })
        .detach();
    }

    fn check_moving(
        &mut self,
        found: Rc<Found>,
        chosen: Chosen,
        texts: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (names, _) = found.moving.names();
        let Some(name) = names.first().map(|name| (*name).to_owned()) else {
            return;
        };
        let doubt = Doubt {
            title: t!("Move “{name}” without all of its uses?", name),
            anyway: t("Move anyway"),
            name: name.rsplit("::").next().unwrap_or_default().to_owned(),
            again: None,
        };
        let what = match names.len() {
            1 => format!("“{name}”"),
            count => plural(count, "{count} thing", "{count} things", &[]),
        };
        let seen = seen(&found, &doubt.name);
        let done = move |this: &mut Self, left, window: &mut Window, cx: &mut Context<Self>| {
            this.finish_moving(&found, &chosen, &what, (texts, left), window, cx);
        };
        self.look_for_more(doubt, seen, done, window, cx);
    }

    fn finish_moving(
        &mut self,
        found: &Found,
        chosen: &Chosen,
        what: &str,
        (texts, left): (u64, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = &chosen.path;
        let mut edits = Vec::new();
        for (path, after) in &chosen.changes {
            if chosen.is_new && path == to {
                continue;
            }
            let from = &found.moving.from;
            let before = match *path == from.path {
                true => Some(&from.text),
                false => chosen.before.get(path).or_else(|| found.texts.get(path)),
            };
            let is_same = match before {
                Some(before) => self.is_still(path, before, cx),
                None => false,
            };
            let Some((before, uri)) = before.zip(clangd::uri(path)).filter(|_| is_same) else {
                let words = t("The code changed meanwhile, so nothing was done. Try it once more.");
                return failed(words, window, cx);
            };
            if before != after {
                edits.push((uri, vec![format::difference(before, after)]));
            }
        }
        // First the new file, so that no code is lost if that fails.
        if chosen.is_new {
            let text = chosen.changes.get(to).map_or("", String::as_str);
            let made = match to.parent() {
                Some(folder) => fs::create_dir_all(folder),
                None => Ok(()),
            };
            if let Err(error) = made.and_then(|()| files::create_file(to, text)) {
                let name = self.short_path(to);
                return failed(t!("{name} can't be made: {error}", name, error), window, cx);
            }
        }
        let edit = WorkspaceEdit::new(edits.into_iter().collect());
        if self.apply_edit(edit, texts, window, cx).is_none() {
            if chosen.is_new {
                let _ = fs::remove_file(to);
            }
            return;
        }
        self.forget_uses();
        if chosen.is_new {
            self.files_changed(window, cx);
        }
        let place = chosen.changes.get(to);
        let place = place.and_then(|text| found.moving.new_place(text));
        let (line, column) = place.unwrap_or((1, 1));
        self.go_to_place(to, line, column, window, cx);
        let words = t!(
            "Moved {what} to {place}.{rest}",
            what,
            place = self.short_path(to),
            rest = still_there(left)
        );
        let target = chosen.is_new.then(|| language::of_source(to)).flatten();
        let target = target.and_then(|language| {
            let mut targets = targets(self.folder.as_deref()?, &self.files);
            let index = likely(&targets, to.parent()?, language)?;
            Some(targets.swap_remove(index))
        });
        match target {
            Some(target) => {
                self.add_to_target(&target, std::slice::from_ref(to), words, window, cx);
            }
            None => tell(words, window, cx),
        }
    }

    /// Whether a file is still as it was when the change was thought out.
    fn is_still(&self, path: &Path, before: &str, cx: &App) -> bool {
        match self.document_at(path, cx) {
            Some(document) => document.read(cx).source(cx) == before,
            None => read(path).is_some_and(|text| text == before),
        }
    }
}

/// Every place that was found, for the search after others. The file itself was read
/// as a whole, so a comment there that has the word says nothing new.
fn seen(found: &Found, name: &str) -> WorkspaceEdit {
    let from = &found.moving.from;
    let mut edits: Vec<(_, Vec<TextEdit>)> = Vec::new();
    for (path, text) in &found.texts {
        let lines = convert::Lines::new(text);
        let uses = found.moving.uses.values().flatten();
        let uses = uses.filter(|used| used.path == *path);
        let mut uses: Vec<_> = uses.map(|used| used.range.clone()).collect();
        if *path == from.path {
            let words = text.match_indices(name);
            uses.extend(words.map(|(at, word)| at..at + word.len()));
        }
        let uses = uses.into_iter().map(|used| {
            let range = Range::new(lines.position(used.start), lines.position(used.end));
            TextEdit::new(range, String::new())
        });
        if let Some(uri) = clangd::uri(path) {
            edits.push((uri, uses.collect()));
        }
    }
    WorkspaceEdit::new(edits.into_iter().collect())
}
