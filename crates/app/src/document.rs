//! One open file: its editor, what is on the disk, and how both stay in step.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use clover_cells::file::{Notebook, is_notebook};
use clover_cells::plan::Which;
use clover_language::format::same_letter;
use clover_project::todos::Comments;
use clover_settings::settings::AutoSave;
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::language::{self, Language};
use clover_values::colors::About;
use clover_words::t;
use clover_workspace::editorconfig;
use clover_workspace::history::History;
use clover_workspace::recovery::{Recovery, base_of};
use clover_workspace::save::{self, Stamp};
use clover_workspace::text::{self, Format};
use gpui_kit::base::input::{Diagnostic as Mark, DiagnosticSeverity};
use gpui_kit::component::input::{EditorState, InputEvent, Position, Rope, RopeExt, TabSize};
use gpui_kit::{prelude::*, *};

use crate::bytes_page::Behind;
use crate::code_colors;
use crate::edits::{self, Edit, Indentation};
use crate::hidden_letters;
use crate::markdown::Folders;
use crate::notebook::{NotebookEvent, NotebookView};
use crate::pages::{Kind, Page, PageEvent, Shown};
use crate::pdf_page::is_pdf;
use crate::places;
use crate::preferences::settings;
use crate::second_view::Beside;
use crate::spelling::{self, Words};
use crate::todo_panel::color_tags;

/// Unsaved text goes to the recovery folder this long after the last letter.
const KEEP_AFTER: Duration = Duration::from_millis(400);
const SAVE_AFTER: Duration = Duration::from_millis(1000);
/// Larger files only show their bytes, because they are too large to edit well.
const LARGEST: u64 = 64 * 1024 * 1024;

/// Where earlier versions and unsaved text are kept.
#[derive(Clone)]
pub struct Stores {
    pub history: Arc<History>,
    pub recovery: Arc<Recovery>,
}

impl Global for Stores {}

impl Stores {
    pub fn new() -> Self {
        let data = places::data();
        Self {
            history: Arc::new(History::new(data.join("history"))),
            recovery: Arc::new(Recovery::new(data.join("recovery"))),
        }
    }
}

pub enum Content {
    Text(Entity<EditorState>),
    Notebook(Entity<NotebookView>),
    Image,
    /// Its pages stay open behind its bytes.
    Pdf(Page),
    /// Something else. Only its bytes can be seen.
    Other,
}

#[derive(Debug)]
pub enum SaveError {
    /// Another program changed the file since we read it.
    ChangedOutside,
    /// It has no place on the disk yet.
    Untitled,
    Failed(io::Error),
}

pub enum DocumentEvent {
    Changed,
    Saved,
    SaveFailed(SaveError),
    /// Unsaved text is only in this window: a crash would lose it.
    KeepFailed(String),
    /// Someone wants cells of this notebook to run.
    Run(Which),
    Debug(Which),
    /// A message for the user.
    Say(String),
    /// Someone followed a link to a file, and to a place in it.
    Open(PathBuf, Option<String>),
    /// Someone wants this ZIP file as a folder.
    Unpack,
    /// Someone wants to see a line and a column of the text.
    GoTo(u32, u32),
    /// A cell with code has an editor now.
    CellEditor(u64, Entity<EditorState>),
}

/// What is on the disk, shared with the thread that writes.
#[derive(Default)]
struct OnDisk {
    stamp: Option<Stamp>,
    /// Saves can overtake each other, so each has a number.
    written: u64,
}

pub struct Document {
    /// For a new file, a place in the recovery folder that is never written.
    pub path: PathBuf,
    pub untitled: bool,
    pub content: Content,
    pub dirty: bool,
    pub format: Format,
    pub language: &'static str,
    pub tabs: TabSize,
    pub problems: Vec<Diagnostic>,
    /// Why it isn't shown as someone would expect.
    pub notice: Option<String>,
    /// It belongs to a compiler or a library, so nobody should change it by accident.
    is_locked: bool,
    /// It is someone else's, who only lets this person look.
    only_looks: bool,
    /// How long the project wants a line to be at most.
    longest_line: Option<u16>,
    shown: Shown,
    /// Only while it is seen.
    page: Option<Page>,
    saved: Rope,
    /// The text here came back after the app closed, and the file changed meanwhile.
    /// This stands for the version it began with, until someone chose one of both.
    older_base: Option<String>,
    /// The version of another program that the person wants to look at later. Until then
    /// nothing is written over it.
    ignored: Option<Stamp>,
    disk: Arc<Mutex<OnDisk>>,
    saves: u64,
    keeping: Option<Task<()>>,
    saving: Option<Task<()>>,
    _changes: Option<Subscription>,
    /// Only for a second view of a file, see `second_view.rs`.
    pub beside: Option<Beside>,
    second: Option<WeakEntity<Document>>,
}

impl EventEmitter<DocumentEvent> for Document {}

struct Read {
    text: Option<text::Text>,
    is_too_large: bool,
    stamp: Stamp,
}

fn read(path: &Path) -> io::Result<Read> {
    let stamp = save::stamp(path)?;
    let is_too_large = fs::metadata(path)?.len() > LARGEST;
    let text = if is_too_large {
        None
    } else {
        text::decode(&fs::read(path)?)
    };
    Ok(Read {
        text,
        is_too_large,
        stamp,
    })
}

pub fn is_image(path: &Path) -> bool {
    let extension = path
        .extension()
        .map(|extension| extension.to_ascii_lowercase());
    extension.is_some_and(|extension| {
        ["png", "jpg", "jpeg", "gif", "bmp", "webp", "svg", "ico"]
            .iter()
            .any(|known| extension == *known)
    })
}

/// The name of the language for colors.
pub fn language_name(path: &Path, source: &str) -> &'static str {
    let of = |language| match language {
        Language::C => "c",
        Language::Cpp => "cpp",
    };
    if let Some(language) = language::of_source(path) {
        return of(language);
    }
    if language::is_header(path) {
        return of(language::of_header(path, source));
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    match (&*name, extension.to_ascii_lowercase().as_str()) {
        ("CMakeLists.txt", _) | (_, "cmake") => "cmake",
        ("Makefile" | "makefile" | "GNUmakefile", _) | (_, "mk") => "make",
        (_, "json" | "jsonc" | "ccnb" | "cppcnb") => "json",
        (_, "md" | "markdown") => "markdown",
        (_, "sh" | "bash" | "zsh") => "bash",
        // Meson looks enough like Python for its colors.
        (_, "py") | ("meson.build" | "meson.options" | "meson_options.txt", _) => "python",
        (_, "yml" | "yaml") | (".clang-format" | ".clang-tidy" | ".clangd", _) => "yaml",
        (_, "toml") => "toml",
        _ => "text",
    }
}

impl Document {
    pub fn open(path: &Path, window: &mut Window, cx: &mut App) -> io::Result<Entity<Self>> {
        let is_pdf = is_pdf(path);
        let read = if is_pdf {
            // Only its page reads all of it.
            Read {
                text: None,
                is_too_large: false,
                stamp: save::stamp(path)?,
            }
        } else {
            read(path)?
        };
        let recovered = cx.global::<Stores>().recovery.find(path);
        Ok(cx.new(|cx| {
            let disk = OnDisk {
                stamp: Some(read.stamp),
                written: 0,
            };
            let mut this = Self::empty(path.to_owned(), disk);
            match read.text {
                Some(text) => {
                    this.format = text.format;
                    this.set_up(text.source, window, cx);
                    if let Some(unsaved) = recovered {
                        this.older_base = unsaved.other_base(&this.saved.to_string());
                        this.recover(unsaved.text, window, cx);
                    }
                }
                None if is_pdf => {
                    this.content = Content::Pdf(Page::pdf(path, window, cx));
                    this.close_page(cx);
                }
                None if is_image(path) => this.content = Content::Image,
                None => {
                    if read.is_too_large {
                        let words = t("This file is too large to edit. These are its bytes.");
                        this.notice = Some(words.into());
                    }
                    this.show(Shown::Bytes, None, window, cx);
                }
            }
            this
        }))
    }

    /// A file that isn't on the disk yet. `path` only has to be unique.
    pub fn untitled(
        path: PathBuf,
        source: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let mut this = Self::empty(path, OnDisk::default());
            this.untitled = true;
            this.set_up(String::new(), window, cx);
            if !source.is_empty() {
                this.recover(source.to_owned(), window, cx);
            }
            this
        })
    }

    /// A second view of a text, or nothing for everything else.
    pub fn second_view(
        first: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let editor = first.read(cx).editor()?.clone();
        let source = first.read(cx).source(cx);
        let path = first.read(cx).path.clone();
        let (cursor, scroll) = {
            let editor = editor.read(cx);
            (editor.selected_range(), editor.scroll_offset())
        };
        let view = cx.new(|cx| {
            let mut this = Self::empty(path, OnDisk::default());
            this.set_up(source, window, cx);
            this._changes = None;
            if let Some(own) = this.editor().cloned() {
                this.beside = Some(Beside::new(first, editor, &own, window, cx));
                own.update(cx, |own, cx| {
                    own.set_selected_range(cursor, cx);
                    own.set_scroll_offset(scroll, cx);
                });
            }
            cx.observe(first, |this: &mut Self, first, cx| this.follow(&first, cx))
                .detach();
            this.follow(first, cx);
            let problems = first.read(cx).problems.clone();
            this.set_problems(problems, cx);
            this
        });
        first.update(cx, |first, _| first.second = Some(view.downgrade()));
        Some(view)
    }

    /// Takes over what the first view of the file knows.
    fn follow(&mut self, first: &Entity<Self>, cx: &mut Context<Self>) {
        let first = first.read(cx);
        self.path.clone_from(&first.path);
        self.untitled = first.untitled;
        self.format = first.format.clone();
        self.tabs = first.tabs;
        self.saved = first.saved.clone();
        self.notice.clone_from(&first.notice);
        let (is_dirty, is_locked) = (first.dirty, first.is_locked);
        let only_looks = first.only_looks;
        if self.is_locked != is_locked {
            self.set_locked(is_locked, cx);
        }
        self.look_only(only_looks, cx);
        if self.dirty != is_dirty {
            self.dirty = is_dirty;
            cx.notify();
        }
    }

    /// The column of the line that shows how long one should be, or 0 for none.
    pub fn ruler(&self, cx: &App) -> u16 {
        self.longest_line.unwrap_or(settings(cx).editor.ruler)
    }

    /// Whether nobody can change its text here.
    pub fn is_locked(&self) -> bool {
        self.is_locked || self.only_looks
    }

    pub fn only_looks(&self) -> bool {
        self.only_looks
    }

    /// Keeps this person from changing it. What the others write still comes in and is
    /// saved.
    pub fn look_only(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.only_looks == on {
            return;
        }
        self.only_looks = on;
        if let Some(view) = self.notebook().cloned() {
            view.update(cx, |view, cx| view.look_only(on, cx));
        }
        self.set_locked(self.is_locked, cx);
    }

    /// Takes what others wrote. Cursors stay at their letters, and Undo never takes it
    /// back. `edits` lead from `before` to `after`.
    pub fn take_from_others(
        &mut self,
        before: &str,
        after: &str,
        edits: &[clover_together::files::Edit],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else {
            return;
        };
        let now = editor.read(cx).text().clone();
        let edits = match now == *before {
            true => edits.to_vec(),
            // It was opened before the last change was on the disk.
            false => clover_together::files::differences(&now.to_string(), after),
        };
        let edits = edits.into_iter().map(|edit| (edit.range, edit.new));
        let edits = edits.collect();
        editor.update(cx, |editor, cx| editor.apply_from_others(edits, window, cx));
    }

    /// Keeps the text as it is, or lets people change it from now on. Unsaved changes are
    /// never locked in.
    pub fn lock(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(first) = self.first() {
            // This view follows it.
            return first.update(cx, |first, cx| first.lock(on, cx));
        }
        self.set_locked(on && !self.dirty, cx);
    }

    fn set_locked(&mut self, is_locked: bool, cx: &mut Context<Self>) {
        self.is_locked = is_locked && self.editor().is_some();
        if let Some(editor) = self.editor().cloned() {
            let is_readonly = self.is_locked();
            editor.update(cx, |editor, cx| editor.set_readonly(is_readonly, cx));
        }
        cx.notify();
    }

    /// Every editor that shows its text.
    pub fn editors(&self, cx: &App) -> Vec<Entity<EditorState>> {
        let second = self.second.as_ref().and_then(WeakEntity::upgrade);
        let second = second.and_then(|second| second.read(cx).editor().cloned());
        self.editor().cloned().into_iter().chain(second).collect()
    }

    /// Where Undo has to begin, if the file is seen twice.
    pub fn writer(&self, cx: &App) -> Option<Entity<EditorState>> {
        if let Some(beside) = &self.beside {
            return Some(beside.writer(self.editor()?));
        }
        let second = self.second.as_ref()?.upgrade()?;
        let second = second.read(cx);
        Some(second.beside.as_ref()?.writer(second.editor()?))
    }

    /// The document that reads and writes the file, if this one only shows it.
    fn first(&self) -> Option<Entity<Self>> {
        self.beside.as_ref().map(|beside| beside.first.clone())
    }

    fn empty(path: PathBuf, disk: OnDisk) -> Self {
        let longest_line = editorconfig::wishes(&path).longest_line;
        Self {
            path,
            untitled: false,
            content: Content::Other,
            dirty: false,
            format: Format::default(),
            language: "text",
            tabs: TabSize::default(),
            problems: Vec::new(),
            notice: None,
            is_locked: false,
            only_looks: false,
            longest_line,
            shown: Shown::Text,
            page: None,
            saved: Rope::default(),
            older_base: None,
            ignored: None,
            disk: Arc::new(Mutex::new(disk)),
            saves: 0,
            keeping: None,
            saving: None,
            _changes: None,
            beside: None,
            second: None,
        }
    }

    fn set_up(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        self.shown = Shown::Text;
        self.page = None;
        if is_notebook(&self.path) {
            // A new notebook has no text yet.
            let read = match source.trim() {
                "" => Ok(Notebook::default()),
                _ => Notebook::read(&source),
            };
            match read {
                Ok(notebook) => return self.set_up_notebook(notebook, window, cx),
                Err(problem) => self.notice = Some(t!("{problem} It opens as text.", problem)),
            }
        }
        self.language = language_name(&self.path, &source);
        self.saved = Rope::from(source.as_str());
        let tabs = tabs(&source, &self.path, cx);
        self.tabs = tabs;
        let language = self.language;
        let editor = settings(cx).editor.clone();
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(editor.line_numbers)
                .soft_wrap(editor.wrap)
                .indent_guides(editor.indent_guides)
                .show_whitespaces(editor.show_spaces)
                .folding(true)
                .tab_size(tabs)
                .default_value(source)
        });
        self._changes =
            Some(
                cx.subscribe_in(&state, window, |this, _, event, _, cx| match event {
                    InputEvent::Change => this.on_change(cx),
                    InputEvent::Blur => this.save_when_left(cx),
                    _ => {}
                }),
            );
        // The position of the cursor is shown elsewhere in the window.
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        crate::workbench::finding::follow(&state, cx).detach();
        if matches!(self.language, "c" | "cpp") {
            let (weak, is_cpp) = (state.downgrade(), self.language == "cpp");
            let ask = move |cx: &App| {
                let text = weak.read_with(cx, |editor, _| editor.text().to_string());
                About {
                    has_raylib: text.is_ok_and(|text| text.contains("raylib.h")),
                    is_cpp,
                }
            };
            code_colors::follow(&state, Rc::new(ask), cx);
        }
        hidden_letters::follow(&state, hidden_letters::about(self.language), cx);
        if let Some(comments) = Comments::of(&self.path) {
            color_tags(&state, comments, cx);
            spelling::follow(&state, Words::Comments(comments), cx);
        } else if Kind::of(&self.path) == Some(Kind::Markdown) {
            spelling::follow(&state, Words::Markdown, cx);
        }
        self.content = Content::Text(state);
    }

    fn set_up_notebook(&mut self, notebook: Notebook, window: &mut Window, cx: &mut Context<Self>) {
        self.language = "notebook";
        let path = self.path.clone();
        let view = cx.new(|cx| NotebookView::new(&path, notebook, window, cx));
        self.saved = Rope::from(view.read(cx).text(cx).as_str());
        self._changes = Some(cx.subscribe(&view, |this, _, event, cx| match event {
            NotebookEvent::Changed => this.on_change(cx),
            NotebookEvent::Left if settings(cx).files.auto_save == AutoSave::WhenLeaving => {
                this.save_by_itself(cx);
            }
            NotebookEvent::Left => {}
            NotebookEvent::Run(which) => cx.emit(DocumentEvent::Run(*which)),
            NotebookEvent::Debug(which) => cx.emit(DocumentEvent::Debug(*which)),
            NotebookEvent::Say(words) => cx.emit(DocumentEvent::Say(words.clone())),
            NotebookEvent::Editor(cell, editor) => {
                cx.emit(DocumentEvent::CellEditor(*cell, editor.clone()));
            }
        }));
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        self.content = Content::Notebook(view);
    }

    fn recover(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.put(text, |_, _, _| 0, window, cx);
        self.on_change(cx);
    }

    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    /// What starts a comment.
    pub fn comment_sign(&self) -> &'static str {
        match self.language {
            "cmake" | "make" | "bash" | "python" | "yaml" | "toml" => "#",
            _ => "//",
        }
    }

    /// Its language, if its blocks have braces and its comments start with `//`.
    pub fn language_with_braces(&self) -> Option<&'static str> {
        let has = ["c", "cpp", "json"];
        has.contains(&self.language).then_some(self.language)
    }

    /// What goes around a comment of several lines, if the language has one.
    pub fn block_comment_signs(&self) -> Option<(&'static str, &'static str)> {
        match self.language {
            "cmake" => Some(("#[[", "]]")),
            "make" | "bash" | "python" | "yaml" | "toml" => None,
            "markdown" | "html" | "xml" => Some(("<!--", "-->")),
            _ => Some(("/*", "*/")),
        }
    }

    pub fn editor(&self) -> Option<&Entity<EditorState>> {
        match &self.content {
            Content::Text(editor) => Some(editor),
            _ => None,
        }
    }

    /// What else than text it can be seen as.
    pub fn kind_of_page(&self) -> Option<Kind> {
        self.editor()?;
        Kind::of(&self.path)
    }

    pub fn shown(&self) -> Shown {
        self.shown
    }

    /// The page, while it is seen.
    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref()
    }

    /// `project` is the open folder.
    pub fn show(
        &mut self,
        shown: Shown,
        project: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if shown == Shown::Text {
            return self.close_page(cx);
        }
        let kind = self.kind_of_page().filter(|_| shown != Shown::Bytes);
        let editor = self.editor().cloned();
        if shown != Shown::Bytes && (kind.is_none() || editor.is_none()) {
            return;
        }
        self.shown = shown;
        let kept = self
            .page
            .take()
            .filter(|page| page.kind() == kind && !matches!(page, Page::Pdf(_)));
        let page = kept.unwrap_or_else(|| {
            let folders = Folders {
                here: self.folder(),
                project,
            };
            let page = match (kind, editor) {
                (Some(kind), Some(editor)) => {
                    Page::new(kind, editor, &self.path, folders, window, cx)
                }
                _ => Page::bytes(&self.path, self.behind(), window, cx),
            };
            page.subscribe(cx, |this, event, cx| {
                cx.emit(match event {
                    PageEvent::Open(path, place) => {
                        DocumentEvent::Open(path.clone(), place.clone())
                    }
                    PageEvent::GoTo(line, column) => DocumentEvent::GoTo(*line, *column),
                    PageEvent::Unpack => DocumentEvent::Unpack,
                    PageEvent::Leave => return this.close_page(cx),
                });
            })
            .detach();
            page
        });
        page.set_beside(shown == Shown::Both, cx);
        self.page = Some(page);
        cx.notify();
    }

    /// What someone sees without the bytes.
    fn behind(&self) -> Behind {
        match &self.content {
            Content::Text(_) => Behind::Text,
            Content::Notebook(_) => Behind::Notebook,
            Content::Image => Behind::Picture,
            Content::Pdf(_) => Behind::Pdf,
            Content::Other => Behind::Nothing,
        }
    }

    fn close_page(&mut self, cx: &mut Context<Self>) {
        if self.behind() == Behind::Nothing {
            return;
        }
        if let Content::Pdf(page) = &self.content {
            self.shown = Shown::Page;
            self.page = Some(page.clone());
            return cx.notify();
        }
        self.shown = Shown::Text;
        if let Some(page) = self.page.take() {
            page.leave(cx);
        }
        cx.notify();
    }

    /// Before something happens at a place in the text.
    pub fn show_text(&mut self, cx: &mut Context<Self>) {
        if self.shown.hides_text() {
            self.close_page(cx);
        }
    }

    fn folder(&self) -> Option<PathBuf> {
        let folder = self.path.parent().filter(|_| !self.untitled);
        folder.map(Path::to_owned)
    }

    /// Whether the last change was in the code. New results of a notebook aren't.
    pub fn is_code_changed(&self, cx: &App) -> bool {
        self.notebook()
            .is_none_or(|view| view.read(cx).is_code_changed())
    }

    pub fn notebook(&self) -> Option<&Entity<NotebookView>> {
        match &self.content {
            Content::Notebook(view) => Some(view),
            _ => None,
        }
    }

    /// Where the cursor is: the editor of the file, or of the chosen cell.
    pub fn editor_in_use(&self, cx: &App) -> Option<Entity<EditorState>> {
        match &self.content {
            Content::Notebook(view) => view.read(cx).editor(cx),
            _ => self.editor().cloned(),
        }
    }

    /// How the text of an editor in it is indented.
    pub fn tabs_of(&self, text: &Rope, cx: &App) -> TabSize {
        match &self.content {
            // The file of a notebook is indented in another way than its cells.
            Content::Notebook(_) => tabs(&text.to_string(), &self.path, cx),
            _ => self.tabs,
        }
    }

    /// Where it is, if it is a file in C or C++.
    pub fn path_of_code(&self) -> Option<&Path> {
        matches!(self.language, "c" | "cpp").then_some(&self.path)
    }

    /// Whether it has text that can be saved.
    pub fn has_text(&self) -> bool {
        matches!(self.content, Content::Text(_) | Content::Notebook(_))
    }

    pub fn source(&self, cx: &App) -> String {
        match &self.content {
            Content::Text(editor) => editor.read(cx).text().to_string(),
            Content::Notebook(view) => view.read(cx).text(cx),
            _ => String::new(),
        }
    }

    fn is_changed(&self, cx: &App) -> bool {
        match &self.content {
            Content::Text(editor) => *editor.read(cx).text() != self.saved,
            Content::Notebook(view) => self.saved != *view.read(cx).text(cx).as_str(),
            _ => false,
        }
    }

    /// What saving would write.
    pub fn bytes(&self, cx: &App) -> Vec<u8> {
        text::encode(&self.source(cx), &self.format)
    }

    /// Takes over settings that changed.
    pub fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.notebook().cloned() {
            return view.update(cx, |view, cx| view.apply_settings(window, cx));
        }
        let settings = settings(cx).editor.clone();
        let Some(editor) = self.editor().cloned() else {
            return;
        };
        let tabs = tabs(&self.source(cx), &self.path, cx);
        self.tabs = tabs;
        editor.update(cx, |editor, cx| {
            editor.set_line_number(settings.line_numbers, window, cx);
            editor.set_soft_wrap(settings.wrap, window, cx);
            editor.set_indent_guides(settings.indent_guides, window, cx);
            editor.set_show_whitespaces(settings.show_spaces, window, cx);
            editor.set_tab_size(tabs, cx);
        });
    }

    fn on_change(&mut self, cx: &mut Context<Self>) {
        if !self.has_text() {
            return;
        }
        // Making the text of a notebook takes a moment, so that waits until nobody
        // types.
        self.dirty = self.notebook().is_some() || self.is_changed(cx);
        self.keeping = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(KEEP_AFTER).await;
            let kept = this.update(cx, |this, cx| {
                let is_changed = this.is_changed(cx);
                if this.dirty != is_changed {
                    this.dirty = is_changed;
                    cx.notify();
                }
                this.keep(cx)
            });
            if let Ok(work) = kept {
                let done = work.await;
                let _ = this.update(cx, |_, cx| tell_if_failed(done, cx));
            }
        }));
        if settings(cx).files.auto_save == AutoSave::AfterTyping {
            self.saving = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAVE_AFTER).await;
                let _ = this.update(cx, |this, cx| this.save_by_itself(cx));
            }));
        }
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// Puts unsaved text where a crash can't reach it.
    fn keep(&self, cx: &App) -> Task<std::io::Result<()>> {
        let recovery = cx.global::<Stores>().recovery.clone();
        let (path, dirty, text) = (self.path.clone(), self.dirty, self.source(cx));
        let (saved, older_base) = (self.saved.clone(), self.older_base.clone());
        cx.background_executor().spawn(async move {
            if dirty {
                let base = older_base.unwrap_or_else(|| base_of(&saved.to_string()));
                recovery.keep(&path, &text, base)
            } else {
                recovery.forget(&path)
            }
        })
    }

    /// The same at once, for the moment the app closes.
    pub fn keep_now(&self, cx: &App) {
        if self.dirty {
            let recovery = &cx.global::<Stores>().recovery;
            let older_base = self.older_base.clone();
            let base = older_base.unwrap_or_else(|| base_of(&self.saved.to_string()));
            if let Err(error) = recovery.keep(&self.path, &self.source(cx), base) {
                eprintln!("{}: {error}", self.path.display());
            }
        }
    }

    /// The user doesn't want the changes.
    pub fn discard(&mut self, cx: &App) {
        if self.beside.is_some() {
            return;
        }
        self.keeping = None;
        self.saving = None;
        self.dirty = false;
        let _ = cx.global::<Stores>().recovery.forget(&self.path);
    }

    pub fn save_when_left(&mut self, cx: &mut Context<Self>) {
        if settings(cx).files.auto_save == AutoSave::WhenLeaving {
            self.save_by_itself(cx);
        }
    }

    fn save_by_itself(&mut self, cx: &mut Context<Self>) {
        if self.dirty && !self.untitled && !self.is_waiting() {
            self.save(false, cx).detach();
        }
    }

    /// Saves in the background. With `over`, also when another program changed
    /// the file. The answer is whether it worked, and errors come as an event.
    pub fn save(&mut self, over: bool, cx: &mut Context<Self>) -> Task<bool> {
        if let Some(first) = self.first() {
            return first.update(cx, |first, cx| first.save(over, cx));
        }
        if self.untitled {
            cx.emit(DocumentEvent::SaveFailed(SaveError::Untitled));
            return Task::ready(false);
        }
        if !self.has_text() || self.is_locked || (!self.dirty && !over) {
            return Task::ready(true);
        }
        let text = match &self.content {
            // It shares its parts, so this is no copy.
            Content::Text(editor) => editor.read(cx).text().clone(),
            _ => Rope::from(self.source(cx).as_str()),
        };
        self.saves += 1;
        let number = self.saves;
        let (path, format, disk) = (self.path.clone(), self.format.clone(), self.disk.clone());
        let stores = cx.global::<Stores>().clone();
        let written = text.clone();
        let is_outdated = self.is_outdated();
        let work = cx.background_executor().spawn(async move {
            let mut disk = disk.lock().unwrap_or_else(PoisonError::into_inner);
            if disk.written > number {
                return Ok(());
            }
            let before = save::stamp(&path).ok();
            if !over && before.is_some() && (is_outdated || before != disk.stamp) {
                return Err(SaveError::ChangedOutside);
            }
            let bytes = text::encode(&written.to_string(), &format);
            // What was there before our first save is a version too.
            if number == 1
                && let Ok(original) = fs::read(&path)
            {
                let _ = stores.history.keep(&path, &original);
            }
            disk.stamp = Some(save::write(&path, &bytes).map_err(SaveError::Failed)?);
            disk.written = number;
            // Losing a version of the history must not stop a save.
            let _ = stores.history.record(&path, &bytes);
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let worked = done.is_ok();
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(()) => {
                        this.saved = text;
                        this.older_base = None;
                        this.ignored = None;
                        this.dirty = this.is_changed(cx);
                        this.keep(cx).detach();
                        if let Some(page) = &this.page {
                            page.refresh(cx);
                        }
                        cx.emit(DocumentEvent::Saved);
                    }
                    Err(error) => cx.emit(DocumentEvent::SaveFailed(error)),
                }
                cx.notify();
            });
            worked
        })
    }

    /// Gives it a place on the disk, for "Save as" and new files.
    pub fn save_as(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        if let Some(first) = self.first() {
            return first.update(cx, |first, cx| first.save_as(path, window, cx));
        }
        let _ = cx.global::<Stores>().recovery.forget(&self.path);
        self.untitled = false;
        self.lock(false, cx);
        self.moved(path, window, cx);
        self.dirty = true;
        self.save(true, cx)
    }

    /// The file has another name now.
    pub fn moved(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.path = path;
        self.longest_line = editorconfig::wishes(&self.path).longest_line;
        if let Some(view) = self.notebook().filter(|_| is_notebook(&self.path)) {
            let path = self.path.clone();
            view.clone().update(cx, |view, cx| view.moved(&path, cx));
            return cx.notify();
        }
        let source = self.source(cx);
        let language = language_name(&self.path, &source);
        let is_other = language != self.language || is_notebook(&self.path);
        if is_other && self.has_text() {
            // The colors belong to the editor, so a new one takes over the text.
            let (saved, dirty) = (self.saved.clone(), self.dirty);
            self.set_up(source, window, cx);
            (self.saved, self.dirty) = (saved, dirty);
        }
        if let Some(page) = &self.page {
            let is_same = page.kind().is_none() || page.kind() == self.kind_of_page();
            if is_same {
                page.moved(&self.path, self.folder(), cx);
            } else {
                self.close_page(cx);
            }
        }
        cx.notify();
    }

    /// Another program may have changed the file. Text that wasn't edited here
    /// follows it. Returns false if both sides changed.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.untitled || self.beside.is_some() {
            return true;
        }
        if let Some(page) = &self.page {
            page.refresh(cx);
        }
        if !self.has_text() {
            return true;
        }
        let known = {
            // While a save runs, the change is ours.
            let Ok(disk) = self.disk.try_lock() else {
                return true;
            };
            disk.stamp
        };
        let Ok(stamp) = save::stamp(&self.path) else {
            return true;
        };
        if self.dirty && self.ignored == Some(stamp) {
            return true;
        }
        if self.is_outdated() {
            return false;
        }
        if Some(stamp) == known {
            return true;
        }
        let Ok(Read {
            text: Some(read),
            stamp,
            ..
        }) = read(&self.path)
        else {
            return true;
        };
        // Both can also have become the same.
        let same =
            self.saved == read.source.as_str() || (self.dirty && *self.source(cx) == read.source);
        if self.dirty && !same {
            return false;
        }
        let mut disk = self.disk.lock().unwrap_or_else(PoisonError::into_inner);
        disk.stamp = Some(stamp);
        drop(disk);
        self.ignored = None;
        self.format = read.format;
        if !same {
            self.replace(read.source, window, cx);
        } else if self.dirty {
            self.saved = Rope::from(read.source.as_str());
            self.dirty = self.is_changed(cx);
            cx.notify();
        }
        true
    }

    /// Whether the text here came back from before another program changed the file, and
    /// nobody has chosen yet.
    pub fn is_outdated(&self) -> bool {
        self.dirty && self.older_base.is_some()
    }

    /// The person decides later between the text here and that of another program. Until
    /// that changes again or they save, nobody asks.
    pub fn ignore_other(&mut self, cx: &mut Context<Self>) {
        self.ignored = save::stamp(&self.path).ok();
        self.saving = None;
        cx.notify();
    }

    /// Whether the person still has to decide between both.
    pub fn is_waiting(&self) -> bool {
        self.dirty && self.ignored.is_some()
    }

    /// Throws away the text here for the one on the disk.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.discard(cx);
        self.ignored = None;
        if self.older_base.take().is_some() {
            self.replace(self.saved.to_string(), window, cx);
        }
        self.refresh(window, cx);
    }

    /// Puts in another text as an edit that can be undone.
    pub fn set_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_locked() {
            self.put(text, same_place, window, cx);
        }
    }

    /// The same for text that only has other spaces and lines.
    pub fn set_layout(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_locked() {
            return;
        }
        self.put(text, same_letter, window, cx);
        let tabs = tabs(&self.source(cx), &self.path, cx);
        self.tabs = tabs;
        if let Some(editor) = self.editor() {
            editor.update(cx, |editor, cx| editor.set_tab_size(tabs, cx));
        }
    }

    fn put(
        &mut self,
        text: String,
        place: fn(&str, &str, usize) -> usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.notebook().cloned() {
            match Notebook::read(&text) {
                Ok(notebook) => view.update(cx, |view, cx| view.load(notebook, cx)),
                Err(problem) => return cx.emit(DocumentEvent::Say(problem)),
            }
            return self.on_change(cx);
        }
        if let Some(editor) = self.editor().cloned() {
            replace_text(&editor, text, place, window, cx);
        }
    }

    fn replace(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.saved = Rope::from(source.as_str());
        if is_notebook(&self.path) {
            self.dirty = false;
            cx.notify();
            match (self.notebook().cloned(), Notebook::read(&source)) {
                (Some(view), Ok(notebook)) => {
                    view.update(cx, |view, cx| view.load(notebook, cx));
                    self.saved = Rope::from(view.read(cx).text(cx).as_str());
                    // clangd and the breakpoints follow the new cells.
                    return cx.emit(DocumentEvent::Changed);
                }
                // Only one of both is a notebook that can be read.
                (Some(_), Err(_)) | (None, Ok(_)) => return self.set_up(source, window, cx),
                (None, Err(_)) => {}
            }
        }
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| {
                let (cursor, scroll) = (editor.selected_range(), editor.scroll_offset());
                editor.replace_all(source, window, cx);
                editor.set_selected_range(cursor, cx);
                editor.set_scroll_offset(scroll, cx);
            });
        }
        self.dirty = false;
        cx.notify();
    }

    /// Runs an edit of whole lines on the selection.
    pub fn edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        make: impl FnOnce(&str, std::ops::Range<usize>) -> Option<Edit>,
    ) {
        let Some(editor) = self.editor_in_use(cx).filter(|_| !self.is_locked()) else {
            return;
        };
        let source = editor.read(cx).text().to_string();
        let selection = editor.read(cx).selected_range();
        let Some(edit) = make(&source, selection) else {
            return;
        };
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(edit.range, cx);
            editor.replace(edit.text, window, cx);
            editor.set_selected_range(edit.selection, cx);
        });
    }

    /// Cleans up the spaces at the ends of lines, if the project or the settings ask
    /// for it.
    pub fn tidy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let files = settings(cx).files.clone();
        let wishes = editorconfig::wishes(&self.path);
        let source = self.source(cx);
        let tidy = edits::tidy(
            &source,
            wishes.trim_spaces.unwrap_or(files.trim_spaces),
            wishes.final_line.unwrap_or(files.final_line),
        );
        let can_change = tidy != source && !self.is_locked();
        let Some(editor) = self.editor().filter(|_| can_change).cloned() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            let (cursor, scroll) = (editor.cursor_position(), editor.scroll_offset());
            editor.replace_all(tidy, window, cx);
            let offset = editor.text().position_to_offset(&cursor);
            editor.set_selected_range(offset..offset, cx);
            editor.set_scroll_offset(scroll, cx);
        });
    }

    /// The text on the disk, as far as this window knows.
    pub fn saved(&self) -> &Rope {
        &self.saved
    }

    /// Marks what the compiler said in the code.
    pub fn set_problems(&mut self, problems: Vec<Diagnostic>, cx: &mut Context<Self>) {
        if self.problems.is_empty() && problems.is_empty() {
            return;
        }
        if let Some(view) = self.notebook().cloned() {
            view.update(cx, |view, cx| view.set_problems(&problems, cx));
        }
        if let Some(editor) = self.editor() {
            show_marks(editor, &problems, cx);
        }
        if let Some(second) = self.second.as_ref().and_then(WeakEntity::upgrade) {
            let problems = problems.clone();
            second.update(cx, |second, cx| second.set_problems(problems, cx));
        }
        self.problems = problems;
        cx.notify();
    }

    /// Goes to a place, counted from 1 with bytes, as compilers do.
    pub fn go_to(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.show_text(cx);
        if let Some(editor) = self.editor_in_use(cx) {
            put_cursor(&editor, line, column, window, cx);
        }
    }

    /// Goes to a place in a cell. Lines and columns are counted from 1.
    pub fn go_to_cell(
        &self,
        cell: usize,
        line: u32,
        column: u32,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(view) = self.notebook() {
            view.update(cx, |view, cx| {
                view.go_to_line(cell, line, column, window, cx);
            });
        }
    }
}

/// Puts another text into an editor as an edit that can be undone.
pub fn replace_text(
    editor: &Entity<EditorState>,
    text: String,
    place: fn(&str, &str, usize) -> usize,
    window: &mut Window,
    cx: &mut App,
) {
    editor.update(cx, |editor, cx| {
        let before = editor.text().to_string();
        let cursor = place(&before, &text, editor.cursor());
        let scroll = editor.scroll_offset();
        editor.replace_all(text, window, cx);
        editor.set_selected_range(cursor..cursor, cx);
        editor.set_scroll_offset(scroll, cx);
    });
}

pub fn put_cursor(
    editor: &Entity<EditorState>,
    line: u32,
    column: u32,
    window: &mut Window,
    cx: &mut App,
) {
    editor.update(cx, |editor, cx| {
        let offset = offset_of(editor.text(), line, column);
        let position = editor.text().offset_to_position(offset);
        editor.set_cursor_position(position, window, cx);
    });
}

/// Underlines what the compiler said something about.
pub fn show_marks(editor: &Entity<EditorState>, problems: &[Diagnostic], cx: &mut App) {
    editor.update(cx, |editor, cx| {
        let text = editor.text().clone();
        let marks: Vec<_> = problems
            .iter()
            .map(|problem| mark(problem, &text))
            .collect();
        if let Some(shown) = editor.diagnostics_mut() {
            shown.reset(&text);
            shown.extend(marks);
        }
        cx.notify();
    });
}

fn tell_if_failed(done: std::io::Result<()>, cx: &mut Context<Document>) {
    if let Err(error) = done {
        cx.emit(DocumentEvent::KeepFailed(error.to_string()));
    }
}

/// What the project says in `.editorconfig` comes first, then how the text is already
/// indented, and then the settings.
pub fn tabs(source: &str, path: &Path, cx: &App) -> TabSize {
    let settings = &settings(cx).editor;
    let wishes = editorconfig::wishes(path);
    let width = wishes.width.unwrap_or(settings.tab_width.into());
    let usual = if settings.spaces {
        Indentation::Spaces(width)
    } else {
        Indentation::Tabs
    };
    let found = match (wishes.tabs, wishes.width) {
        (Some(true), _) => Some(Indentation::Tabs),
        (Some(false), Some(width)) => Some(Indentation::Spaces(width)),
        _ => edits::indentation(source),
    };
    match found.unwrap_or(match wishes.tabs {
        Some(false) => Indentation::Spaces(width),
        _ => usual,
    }) {
        Indentation::Tabs => TabSize {
            tab_size: width,
            hard_tabs: true,
        },
        Indentation::Spaces(width) => TabSize {
            tab_size: width,
            hard_tabs: false,
        },
    }
}

pub fn offset_of(text: &Rope, line: u32, column: u32) -> usize {
    let row = (line.max(1) as usize - 1).min(text.lines_len().saturating_sub(1));
    let inside = (column.max(1) as usize - 1).min(text.line_len(row));
    text.line_start_offset(row) + inside
}

/// The bytes to underline at a place without an end: the word that starts there,
/// or one letter. At the end of a line, where a `;` is missing, there is nothing to
/// underline, so it is the letter before.
fn word_at(line: &str, start: usize) -> std::ops::Range<usize> {
    let line = line.trim_end();
    let Some(first) = line.get(start..).and_then(|rest| rest.chars().next()) else {
        let last = line.chars().next_back().map_or(0, char::len_utf8);
        return line.len() - last..line.len();
    };
    let word = line[start..]
        .find(|char: char| !char.is_alphanumeric() && char != '_')
        .unwrap_or(line.len() - start);
    start..start + word.max(first.len_utf8())
}

/// The pop-up of a mistake reads Markdown, where a type such as `Map<int *>` would lose
/// its signs and two lines would become one.
fn as_markdown(message: &str) -> String {
    let mut words = String::with_capacity(message.len() * 2);
    for line in message
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if !words.is_empty() {
            words += "\n\n";
        }
        for letter in line.chars() {
            if letter.is_ascii_punctuation() {
                words.push('\\');
            }
            words.push(letter);
        }
    }
    words
}

fn mark(problem: &Diagnostic, text: &Rope) -> Mark {
    let start = offset_of(text, problem.line, problem.column);
    let end = problem
        .end
        .map(|(line, column)| offset_of(text, line, column))
        .filter(|&end| end > start);
    let (start, end) = match end {
        Some(end) => (start, end),
        None => {
            let row = text.offset_to_position(start).line as usize;
            let begin = text.line_start_offset(row);
            let word = word_at(&text.slice_line(row).to_string(), start - begin);
            (begin + word.start, begin + word.end)
        }
    };
    let place = |offset| -> Position { text.offset_to_position(offset) };
    let severity = match problem.severity {
        Severity::Error => DiagnosticSeverity::Error,
        Severity::Warning => DiagnosticSeverity::Warning,
        Severity::Note => DiagnosticSeverity::Info,
    };
    let mut message = problem.message.clone();
    for note in &problem.notes {
        message += &format!("\n{}", note.message);
    }
    let mark = Mark::new(
        place(start)..place(end.min(text.len())),
        as_markdown(&message),
    );
    mark.with_severity(severity)
}

/// Where the cursor belongs after a change that was made somewhere else in the text.
pub fn same_place(before: &str, after: &str, cursor: usize) -> usize {
    let (head, tail) = before.split_at(cursor);
    if after.starts_with(head) {
        return cursor;
    }
    if after.ends_with(tail) {
        return after.len() - tail.len();
    }
    let row = head.matches('\n').count();
    let column = head.chars().rev().take_while(|char| *char != '\n').count();
    let start: usize = after.split_inclusive('\n').take(row).map(str::len).sum();
    let line = after[start..].lines().next().unwrap_or("");
    let letters = line.chars().take(column).map(char::len_utf8);
    start + letters.sum::<usize>()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{as_markdown, same_place, word_at};

    #[test]
    fn keeps_the_signs_and_lines_of_a_mistake() {
        let message = "no 'Map<int *>'\n  did you mean '_map_'?";
        assert_eq!(
            as_markdown(message),
            r"no \'Map\<int \*\>\'

did you mean \'\_map\_\'\?"
        );
    }

    #[test]
    fn keeps_the_cursor_after_changes_elsewhere() {
        // A new line above, a longer name below, and one on both sides.
        assert_eq!(same_place("a\nb\nc", "x\na\nb\nc", 2), 4);
        assert_eq!(same_place("ab\nc", "ab\ncd", 1), 1);
        assert_eq!(same_place("é\nx.é\né", "long\nx.long\nlong", 5), 7);
        assert_eq!(same_place("a\nabc", "b\nb", 4), 3);
        assert_eq!(same_place("a\nb\nc", "", 4), 0);
    }

    #[test]
    fn underlines_something_visible() {
        assert_eq!(word_at("  total = 1;", 2), 2..7);
        assert_eq!(word_at("a + b", 2), 2..3);
        assert_eq!(word_at("spawn(8)\n", 8), 7..8);
        assert_eq!(word_at("été()", 0), 0..5);
        assert_eq!(word_at("“”", 0), 0..3);
        assert_eq!(word_at("", 0), 0..0);
    }
}
