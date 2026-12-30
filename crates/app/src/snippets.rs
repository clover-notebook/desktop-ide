//! Snippets in the editors: finding them, writing one and going through its places.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use clover_language::lsp_types::{
    self, CompletionItem, CompletionItemKind, CompletionTextEdit, Documentation, MarkupContent,
    MarkupKind, TextEdit,
};
use clover_snippets::body::{Context as Around, Expansion, expand};
use clover_snippets::session::Session;
use clover_snippets::{Snippet, after, builtin, file};
use clover_words::t;
use clover_workspace::{save, text};
use gpui_kit::component::input::{
    EditorState, InputEditsEvent, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle,
    Rope, RopeExt, TabSize,
};
use gpui_kit::{prelude::*, *};
use jiff::ZonedDateTime;

use crate::document::Document;
use crate::look::{c, look};
use crate::places;

/// A folder of a stranger could have any number of files.
const MOST_FILES: usize = 50;
const MOST_BYTES: u64 = 4 << 20;

/// A snippet that someone is filling in, with those around it.
struct Active {
    editor: WeakEntity<EditorState>,
    sessions: Vec<Session>,
    marks: RangeDecorationCollection,
}

pub struct Snippets {
    /// Those of the person.
    pub own: Vec<Snippet>,
    /// Why their file can't be used. It isn't changed then.
    pub problem: Option<String>,
    project: Vec<Snippet>,
    reading: Option<Task<()>>,
    active: Option<Active>,
    /// What the list of suggestions would write. The editor doesn't tell which one
    /// someone chose, only the new text.
    offered: Vec<Expansion>,
    followed: HashSet<EntityId>,
}

struct Shared(Entity<Snippets>);

impl Global for Shared {}

pub fn all(cx: &App) -> Entity<Snippets> {
    cx.global::<Shared>().0.clone()
}

pub fn start(cx: &mut App) {
    let snippets = cx.new(|_| Snippets::new());
    cx.set_global(Shared(snippets));
}

pub fn path() -> PathBuf {
    places::data().join("snippets.json")
}

/// Reads a file with snippets. The names of VS Code's own files say the language.
pub fn read_file(path: &Path) -> Result<Vec<Snippet>, String> {
    let size = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if size.len() > MOST_BYTES {
        return Err(t("This file is too large for snippets.").into());
    }
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let text = text::decode(&bytes).ok_or(t("This file isn't text."))?;
    let is_of_language = path.extension().is_some_and(|end| end == "json");
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let language = (is_of_language && path != self::path()).then_some(&*stem);
    file::read(&text.source, language)
}

/// Files such as `.vscode/team.code-snippets`.
fn read_project(folder: &Path) -> Vec<Snippet> {
    let Ok(files) = std::fs::read_dir(folder.join(".vscode")) else {
        return Vec::new();
    };
    let files = files.flatten().map(|file| file.path());
    let mut files: Vec<_> = files.filter(|path| is_of_project(path)).collect();
    files.sort();
    files
        .iter()
        .take(MOST_FILES)
        .filter_map(|path| read_file(path).ok())
        .flatten()
        .collect()
}

pub fn is_of_project(path: &Path) -> bool {
    path.extension().is_some_and(|end| end == "code-snippets")
}

/// The snippets for a file. A word of the person wins over the same one of the project,
/// and both win over ours.
fn choose(own: &[Snippet], project: &[Snippet], language: &str, is_old: bool) -> Vec<Snippet> {
    let ours = match language {
        "c" | "cpp" => builtin::all(language == "cpp", if is_old { 1990 } else { 2023 }),
        _ => Vec::new(),
    };
    let mut taken = HashSet::new();
    let mut found = Vec::new();
    for group in [own, project, &ours] {
        let start = found.len();
        for snippet in group.iter().filter(|snippet| snippet.is_for(language)) {
            let mut snippet = snippet.clone();
            let had_words = !snippet.words.is_empty();
            snippet.words.retain(|word| !taken.contains(word));
            if !had_words || !snippet.words.is_empty() {
                found.push(snippet);
            }
        }
        let words = found[start..].iter().flat_map(|snippet| &snippet.words);
        taken.extend(words.cloned().collect::<Vec<_>>());
    }
    found
}

/// The letters right before the cursor that could be the word of a snippet.
fn word_before(line: &str) -> &str {
    let is_word = |letter: char| letter.is_alphanumeric() || "_#-!".contains(letter);
    let start = line
        .char_indices()
        .rev()
        .take_while(|(_, letter)| is_word(*letter))
        .last();
    start.map_or("", |(start, _)| &line[start..])
}

/// Whether code can start after this part of a line: not in a text, not in a comment
/// and not after `ship.`.
fn is_free(before: &str) -> bool {
    is_code(before)
        && before
            .chars()
            .next_back()
            .is_none_or(|last| !".:>\"'".contains(last))
}

/// Whether this part of a line doesn't end in a text or a comment.
fn is_code(before: &str) -> bool {
    let quotes = before.matches('"').count() - before.matches("\\\"").count();
    quotes.is_multiple_of(2) && !before.contains("//")
}

/// Whether a new statement can start after this part of a line.
fn is_start(before: &str) -> bool {
    let before = before.trim_end();
    let ends_word = |word: &str| {
        before
            .strip_suffix(word)
            .is_some_and(|rest| !rest.ends_with(|last: char| last.is_alphanumeric() || last == '_'))
    };
    before.is_empty()
        || before.ends_with(['{', '}', ';', ')'])
        || (before.ends_with(':') && !before.ends_with("::"))
        || ends_word("else")
        || ends_word("do")
}

/// Whether a comment of several lines is still open here.
fn is_in_comment(before: &str) -> bool {
    before
        .rfind("/*")
        .is_some_and(|start| !before[start..].contains("*/"))
}

/// The language of the text that someone writes: that of the cell in a notebook.
pub fn language_of(document: &Document, cx: &App) -> &'static str {
    match document.notebook() {
        Some(view) => match view.read(cx) {
            view if view.code_cell().is_none() => "markdown",
            view if view.is_cpp() => "cpp",
            _ => "c",
        },
        None => document.language,
    }
}

/// What someone wrote before the cursor, if a snippet can start with it. Also says
/// whether a statement can start there.
fn typed_at(source: &Rope, at: usize, language: &str) -> Option<(String, bool)> {
    let row = source.offset_to_position(at).line as usize;
    let before = source.slice(source.line_start_offset(row)..at).to_string();
    let typed = word_before(&before);
    let start = &before[..before.len() - typed.len()];
    let is_code = matches!(language, "c" | "cpp");
    if typed.is_empty()
        || is_code && (!is_free(start) || is_in_comment(&source.slice(0..at).to_string()))
    {
        return None;
    }
    Some((typed.to_owned(), is_start(start)))
}

/// The snippets for a word behind a value, what is written of the word, and where the
/// value starts.
fn after_at(
    document: &Document,
    source: &Rope,
    at: usize,
    is_old: bool,
    cx: &App,
) -> Option<(Vec<Snippet>, String, usize)> {
    let language = language_of(document, cx);
    if !matches!(language, "c" | "cpp") {
        return None;
    }
    let row = source.offset_to_position(at).line as usize;
    let start = source.line_start_offset(row);
    let before = source.slice(start..at).to_string();
    let written = after::read(&before)?;
    if before.trim_start().starts_with('#')
        || !is_code(&before)
        || is_in_comment(&source.slice(0..at).to_string())
    {
        return None;
    }
    let year = if is_old { 1990 } else { 2023 };
    let found = after::all(&written, language == "cpp", year);
    Some((found, written.word.to_owned(), start + written.start))
}

/// What one step of the indentation is.
pub fn step(tabs: TabSize) -> String {
    match tabs.hard_tabs {
        true => "\t".to_owned(),
        false => " ".repeat(tabs.tab_size),
    }
}

/// Everything about a place in a file that a snippet can ask for. What was copied is
/// only read for snippets that want it.
pub fn around(
    document: &Document,
    source: &Rope,
    at: usize,
    wants_copied: bool,
    cx: &App,
) -> Around {
    let row = source.offset_to_position(at).line as usize;
    let line = source.slice_line(row).to_string();
    let line = line.trim_end_matches(['\n', '\r']);
    let spaces = line.len() - line.trim_start().len();
    let within = at - source.line_start_offset(row);
    let now = ZonedDateTime::now();
    let name = document.path.file_name().unwrap_or_default();
    let name = name.to_string_lossy();
    let stem = document.path.file_stem().unwrap_or_default();
    let folder = document.path.parent().unwrap_or(Path::new(""));
    let guard: String = name
        .chars()
        .map(|letter| match letter.is_ascii_alphanumeric() {
            true => letter.to_ascii_uppercase(),
            false => '_',
        })
        .collect();
    let time = |form: &str| now.strftime(form).to_string();
    let copied = wants_copied
        .then(|| cx.read_from_clipboard()?.text())
        .flatten();
    let variables = HashMap::from([
        ("TM_FILENAME", name.to_string()),
        ("TM_FILENAME_BASE", stem.to_string_lossy().into_owned()),
        ("TM_DIRECTORY", folder.display().to_string()),
        ("TM_FILEPATH", document.path.display().to_string()),
        ("TM_CURRENT_LINE", line.to_owned()),
        ("TM_CURRENT_WORD", word_before(&line[..within]).to_owned()),
        ("TM_LINE_INDEX", row.to_string()),
        ("TM_LINE_NUMBER", (row + 1).to_string()),
        ("CLIPBOARD", copied.unwrap_or_default()),
        ("CURRENT_YEAR", time("%Y")),
        ("CURRENT_YEAR_SHORT", time("%y")),
        ("CURRENT_MONTH", time("%m")),
        ("CURRENT_MONTH_NAME", time("%B")),
        ("CURRENT_MONTH_NAME_SHORT", time("%b")),
        ("CURRENT_DATE", time("%d")),
        ("CURRENT_DAY_NAME", time("%A")),
        ("CURRENT_DAY_NAME_SHORT", time("%a")),
        ("CURRENT_HOUR", time("%H")),
        ("CURRENT_MINUTE", time("%M")),
        ("CURRENT_SECOND", time("%S")),
        ("LINE_COMMENT", document.comment_sign().to_owned()),
        ("BLOCK_COMMENT_START", "/*".to_owned()),
        ("BLOCK_COMMENT_END", "*/".to_owned()),
        // A name that starts with a number can't be a macro.
        (
            "HEADER_GUARD",
            match guard.starts_with(|first: char| first.is_ascii_digit()) {
                true => format!("FILE_{guard}"),
                false => guard,
            },
        ),
    ]);
    Around {
        step: step(document.tabs_of(source, cx)),
        indent: line[..spaces.min(within)].to_owned(),
        selection: String::new(),
        variables,
    }
}

/// The code in one line, because the menu often has room for only one.
fn preview(code: &str) -> String {
    const LETTERS: usize = 110;
    let words: Vec<_> = code.split_whitespace().collect();
    let line = words.join(" ");
    match line.char_indices().nth(LETTERS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// How a snippet looks in the list of suggestions.
fn item(snippet: &Snippet, word: &str, range: lsp_types::Range, new: &Expansion) -> CompletionItem {
    CompletionItem {
        label: word.to_owned(),
        kind: Some(CompletionItemKind::SNIPPET),
        detail: Some(snippet.name.clone()),
        documentation: Some(Documentation::MarkupContent(MarkupContent {
            kind: MarkupKind::Markdown,
            value: format!("`` {} ``", preview(&new.text)),
        })),
        text_edit: Some(CompletionTextEdit::Edit(TextEdit {
            range,
            new_text: new.text.clone(),
        })),
        ..CompletionItem::default()
    }
}

/// Puts snippets between the names that clangd knows: right after the same name, first
/// when someone wrote the whole word, and otherwise after a few names that fit.
pub fn mix(items: &mut Vec<CompletionItem>, snippets: Vec<CompletionItem>, typed: &str) {
    const NAMES_BEFORE: usize = 4;
    for snippet in snippets.into_iter().rev() {
        let same = items.iter().position(|item| {
            item.label == snippet.label && item.kind != Some(CompletionItemKind::SNIPPET)
        });
        // Behind a name, so that the order of the snippets stays.
        let names = items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.kind != Some(CompletionItemKind::SNIPPET))
            .take_while(|(_, item)| item.label.starts_with(typed))
            .take(NAMES_BEFORE);
        let at = match same {
            _ if snippet.label == typed => usize::from(same == Some(0)),
            Some(at) => at + 1,
            None => names.last().map_or(0, |(at, _)| at + 1),
        };
        items.insert(at, snippet);
    }
}

impl Snippets {
    fn new() -> Self {
        let path = path();
        let (own, problem) = match path.exists().then(|| read_file(&path)) {
            None => (Vec::new(), None),
            Some(Ok(own)) => (own, None),
            Some(Err(problem)) => (Vec::new(), Some(problem)),
        };
        Self {
            own,
            problem,
            project: Vec::new(),
            reading: None,
            active: None,
            offered: Vec::new(),
            followed: HashSet::new(),
        }
    }

    /// Changes those of the person and saves them.
    pub fn change(
        &mut self,
        edit: impl FnOnce(&mut Vec<Snippet>),
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // Another program can have changed the file.
        self.read_again(cx);
        if let Some(problem) = &self.problem {
            return Err(t!(
                "The file {path} has a mistake, so nothing was changed. {problem}",
                path = path().display(),
                problem
            ));
        }
        let mut own = self.own.clone();
        edit(&mut own);
        save::write(&path(), file::write(&own).as_bytes())
            .map_err(|error| t!("It can't be saved: {error}", error))?;
        self.own = own;
        cx.notify();
        Ok(())
    }

    /// Someone edited the file itself.
    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        let Self { own, problem, .. } = Self::new();
        (self.own, self.problem) = (own, problem);
        cx.notify();
    }

    pub fn read_project(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(folder) = folder else {
            (self.project, self.reading) = (Vec::new(), None);
            return;
        };
        let work = cx
            .background_executor()
            .spawn(async move { read_project(&folder) });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.project = found;
                cx.notify();
            });
        }));
    }

    pub fn for_language(&self, language: &str, is_old: bool) -> Vec<Snippet> {
        choose(&self.own, &self.project, language, is_old)
    }

    /// The snippets whose word starts like the one that someone is writing. Also gives
    /// what they wrote.
    pub fn suggest(
        &mut self,
        document: &Document,
        source: &Rope,
        at: usize,
        is_old: bool,
        cx: &App,
    ) -> Vec<CompletionItem> {
        self.offered.clear();
        let language = language_of(document, cx);
        let Some((typed, is_start)) = typed_at(source, at, language) else {
            return self.suggest_after(document, source, at, is_old, cx);
        };
        let fits = |snippet: &Snippet| {
            (is_start || !snippet.is_statement)
                && snippet.words.iter().any(|word| word.starts_with(&typed))
        };
        let mut fitting = self.for_language(language, is_old);
        fitting.retain(fits);
        if fitting.is_empty() {
            return Vec::new();
        }
        let context = around(document, source, at, want_copied(&fitting), cx);
        let range = lsp_types::Range::new(
            source.offset_to_position(at - typed.len()),
            source.offset_to_position(at),
        );
        let mut items = Vec::new();
        for snippet in fitting {
            for word in snippet.words.iter().filter(|word| word.starts_with(&typed)) {
                let new = expand(&snippet.body, &context);
                items.push(item(&snippet, word, range, &new));
                self.offered.push(new);
            }
        }
        items
    }

    /// The words that can follow a value, such as `list.for`.
    fn suggest_after(
        &mut self,
        document: &Document,
        source: &Rope,
        at: usize,
        is_old: bool,
        cx: &App,
    ) -> Vec<CompletionItem> {
        let Some((found, typed, start)) = after_at(document, source, at, is_old, cx) else {
            return Vec::new();
        };
        let context = around(document, source, at, false, cx);
        let range = lsp_types::Range::new(
            source.offset_to_position(start),
            source.offset_to_position(at),
        );
        let mut items = Vec::new();
        for snippet in found {
            for word in snippet.words.iter().filter(|word| word.starts_with(&typed)) {
                let new = expand(&snippet.body, &context);
                items.push(item(&snippet, word, range, &new));
                self.offered.push(new);
            }
        }
        items
    }

    /// Watches what is written in this editor from now on.
    pub fn follow(&mut self, editor: &Entity<EditorState>, cx: &mut Context<Self>) {
        let id = editor.entity_id();
        if !self.followed.insert(id) {
            return;
        }
        cx.observe_release(editor, move |this, _, _| {
            this.followed.remove(&id);
        })
        .detach();
        cx.subscribe(editor, |this, editor, event: &InputEditsEvent, cx| {
            for (edit, after) in event.edits() {
                let new = edit.start_byte..edit.new_end_byte;
                let known = (!this.offered.is_empty())
                    .then(|| after.slice(new.clone()).to_string())
                    .and_then(|text| {
                        let mut offered = this.offered.iter();
                        offered.find(|offered| offered.text == text).cloned()
                    });
                if let Some(active) = this.active_in(&editor) {
                    let old = edit.start_byte..edit.old_end_byte;
                    for session in &mut active.sessions {
                        session.follow(&old, new.len());
                    }
                }
                if let Some(expansion) = known {
                    this.offered.clear();
                    this.begin(&editor, &expansion, new.start, cx);
                }
            }
            this.mark(cx);
        })
        .detach();
        cx.observe(editor, |this, editor, cx| {
            if this.active_in(&editor).is_none() {
                return;
            }
            // What was written at this moment may still have to be followed.
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, cx| this.leave(&editor, cx));
            });
        })
        .detach();
    }

    /// Ends snippets that the cursor isn't in anymore.
    fn leave(&mut self, editor: &Entity<EditorState>, cx: &mut Context<Self>) {
        let cursor = editor.read(cx).cursor();
        let Some(active) = self.active_in(editor) else {
            return;
        };
        let count = active.sessions.len();
        while active
            .sessions
            .pop_if(|session| !session.contains(cursor))
            .is_some()
        {}
        if active.sessions.len() != count {
            self.mark(cx);
        }
    }

    fn active_in(&mut self, editor: &Entity<EditorState>) -> Option<&mut Active> {
        let active = self.active.as_mut();
        active.filter(|active| active.editor.entity_id() == editor.entity_id())
    }

    /// Puts a snippet in the place of `range`.
    pub fn insert(
        &mut self,
        editor: &Entity<EditorState>,
        range: Range<usize>,
        expansion: &Expansion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Snippets are also followed in the editor that gets them, and known there by
        // their text.
        self.offered = vec![expansion.clone()];
        let place = editor.read(cx).text().clone();
        let edit = TextEdit::new(
            lsp_types::Range::new(
                place.offset_to_position(range.start),
                place.offset_to_position(range.end),
            ),
            expansion.text.clone(),
        );
        let item = CompletionItem {
            text_edit: Some(CompletionTextEdit::Edit(edit)),
            ..CompletionItem::default()
        };
        editor.update(cx, |editor, cx| {
            editor.insert_completion(&item, range, window, cx);
        });
    }

    fn begin(
        &mut self,
        editor: &Entity<EditorState>,
        expansion: &Expansion,
        start: usize,
        cx: &mut Context<Self>,
    ) {
        let session = Session::new(expansion, start);
        choose_places(editor, &session, cx);
        if session.is_done() {
            return;
        }
        if let Some(active) = self.active_in(editor) {
            active.sessions.push(session);
            return;
        }
        self.end(cx);
        let marks = editor.update(cx, |editor, cx| {
            editor.create_range_decorations_collection(Vec::new(), cx)
        });
        self.active = Some(Active {
            editor: editor.downgrade(),
            sessions: vec![session],
            marks,
        });
    }

    /// Goes to the next place or to the one before. Says whether there was a snippet to
    /// fill in.
    pub fn go(
        &mut self,
        editor: &Entity<EditorState>,
        forward: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(active) = self.active_in(editor) else {
            return false;
        };
        let Some(session) = active.sessions.last_mut() else {
            return false;
        };
        session.go(forward);
        choose_places(editor, &session.clone(), cx);
        if self
            .active_in(editor)
            .and_then(|active| active.sessions.last())
            .is_some_and(Session::is_done)
            && let Some(active) = self.active_in(editor)
        {
            active.sessions.pop();
        }
        self.mark(cx);
        true
    }

    /// Keeps the text as it is.
    pub fn end(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(active) = self.active.take() else {
            return false;
        };
        active.marks.dispose(cx);
        true
    }

    /// Draws the places, or takes the marks away after the last one.
    fn mark(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &self.active else {
            return;
        };
        let Some(session) = active.sessions.last() else {
            self.end(cx);
            return;
        };
        let look = look(cx);
        let accent = c(look.accent);
        let here = session.here().iter().map(|place| {
            RangeDecoration::new(place.clone())
                .with_style(RangeDecorationStyle::Frame)
                .with_color(accent.opacity(0.7))
        });
        let later = session.later().map(|place| {
            RangeDecoration::new(place.clone())
                .with_style(RangeDecorationStyle::Fill)
                .with_color(accent.opacity(0.14))
        });
        let places = here.chain(later).filter(|mark| !mark.range().is_empty());
        let places = places.collect();
        active.marks.set(places, cx);
    }

    /// The snippet whose word is right before the cursor, and where the word starts.
    pub fn at_cursor(
        &self,
        document: &Document,
        editor: &EditorState,
        is_old: bool,
        cx: &App,
    ) -> Option<(Snippet, usize)> {
        let cursor = editor.cursor();
        if !editor.selected_range().is_empty() || editor.selections().len() > 1 {
            return None;
        }
        let language = language_of(document, cx);
        let Some((typed, is_start)) = typed_at(editor.text(), cursor, language) else {
            let (found, typed, start) = after_at(document, editor.text(), cursor, is_old, cx)?;
            // Anything else could be a part of the value.
            let is_known = ["if", "while", "for", "switch", "return", "not", "sizeof"];
            let mut fits = found.into_iter().filter(|it| it.words.contains(&typed));
            let snippet = fits.next().filter(|_| is_known.contains(&&*typed));
            return snippet.map(|snippet| (snippet, start));
        };
        let mut all = self.for_language(language, is_old).into_iter();
        let found = all
            .find(|snippet| (is_start || !snippet.is_statement) && snippet.words.contains(&typed));
        found.map(|snippet| (snippet, cursor - typed.len()))
    }

    /// Those for the text that someone writes in this document.
    pub fn for_document(&self, document: &Document, is_old: bool, cx: &App) -> Vec<Snippet> {
        self.for_language(language_of(document, cx), is_old)
    }
}

/// Whether one of them has what was copied in it.
pub fn want_copied(snippets: &[Snippet]) -> bool {
    snippets
        .iter()
        .any(|snippet| snippet.body.contains("CLIPBOARD"))
}

/// Selects all places with the same text, so that they change together.
fn choose_places(editor: &Entity<EditorState>, session: &Session, cx: &mut App) {
    let places = session.here().iter().map(|place| (place.clone(), false));
    let places = places.collect();
    editor.update(cx, |editor, cx| {
        editor.set_selections(places, cx);
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn snippet(name: &str, words: &[&str], languages: &[&str]) -> Snippet {
        let own = |all: &[&str]| all.iter().map(|&one| one.to_owned()).collect();
        Snippet {
            name: name.into(),
            words: own(words),
            body: "x".into(),
            languages: own(languages),
            is_statement: false,
        }
    }

    #[test]
    fn own_words_win() {
        let own = [snippet("mine", &["for", "each"], &[])];
        let project = [
            snippet("theirs", &["for"], &["c"]),
            snippet("theirs too", &["each", "loop"], &["c"]),
            snippet("python", &["def"], &["python"]),
            snippet("only in the list", &[], &["c"]),
        ];
        let found = choose(&own, &project, "c", false);
        let of = |word: &str| -> Vec<&str> {
            let with = found.iter();
            let with = with.filter(|snippet| snippet.words.iter().any(|own| own == word));
            with.map(|snippet| snippet.name.as_str()).collect()
        };
        assert_eq!(of("for"), ["mine"]);
        assert_eq!(of("each"), ["mine"]);
        assert_eq!(of("loop"), ["theirs too"]);
        assert_eq!(of("while"), ["Loop"]);
        assert_eq!(of("def"), ["Macro"]);
        assert!(
            found
                .iter()
                .any(|snippet| snippet.name == "only in the list")
        );
        assert_eq!(choose(&own, &project, "markdown", false).len(), 1);
    }

    #[test]
    fn knows_where_code_can_start() {
        assert_eq!(word_before("    for"), "for");
        assert_eq!(word_before("x = été_1"), "été_1");
        assert_eq!(word_before("a "), "");
        assert!(is_free("    ") && is_free("") && is_free("x = \"a\\\"b\"; "));
        assert!(!is_free("ship.") && !is_free("ship->") && !is_free("std::"));
        assert!(!is_free("puts(\"") && !is_free("a; // "));
        assert!(
            is_start("  ") && is_start("if (x) ") && is_start("} else ") && is_start("case 1:")
        );
        assert!(!is_start("fclose(") && !is_start("x = ") && !is_start("std::"));
        assert!(!is_start("somewhere_else ") && !is_start("typedef "));
        assert!(is_in_comment("a /* b */ c /* d") && !is_in_comment("a /* b */ c"));
    }

    #[test]
    fn puts_snippets_between_names() {
        let name = |label: &str| CompletionItem {
            label: label.into(),
            ..CompletionItem::default()
        };
        let one = |label: &str| CompletionItem {
            kind: Some(CompletionItemKind::SNIPPET),
            ..name(label)
        };
        let mixed = |names: &[&str], snippets: &[&str], typed: &str| -> Vec<String> {
            let mut items: Vec<_> = names.iter().map(|label| name(label)).collect();
            mix(
                &mut items,
                snippets.iter().map(|label| one(label)).collect(),
                typed,
            );
            let show = |item: CompletionItem| match item.kind {
                Some(_) => format!("+{}", item.label),
                None => item.label,
            };
            items.into_iter().map(show).collect()
        };
        assert_eq!(
            mixed(&["for", "for_each", "before"], &["for", "forr"], "for"),
            ["for", "+for", "for_each", "+forr", "before"]
        );
        assert_eq!(
            mixed(&["fopen", "for"], &["for"], "fo"),
            ["fopen", "for", "+for"]
        );
        assert_eq!(mixed(&["life"], &["ife"], "ife"), ["+ife", "life"]);
        assert_eq!(mixed(&[], &["ife", "if"], "i"), ["+ife", "+if"]);
    }
}
