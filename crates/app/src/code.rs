//! What the app knows about the code that is open. It starts clangd, keeps it in step
//! with the editors and passes their questions on.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clover_debug::expression;
use clover_language::format::{self, Style};
use clover_language::lsp_types::{self, *};
use clover_language::server::{Answer, Event, Server};
use clover_language::{clangd, convert, database};
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic as Problem;
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::{Options, Strictness};
use clover_workspace::text;
use gpui_kit::component::input::{
    CodeActionProvider, CompletionProvider, DefinitionProvider, EditorState, HoverProvider, Rope,
    RopeExt, highlight_characters, highlight_contains,
};
use gpui_kit::{prelude::*, *};

use crate::debugger::Debugger;
use crate::document::Document;
use crate::places;
use crate::preferences::settings;

/// clangd reads the whole file again after a pause as long as this.
const PAUSE: Duration = Duration::from_millis(120);
/// Every change sends the whole text, which takes too long for larger files.
const LARGEST: usize = 2 * 1024 * 1024;
/// clangd keeps so many files that changed while they were closed. With more, a new
/// start is quicker.
const MOST_KEPT: usize = 20;
/// It is started again after a crash, but not forever.
const MOST_CRASHES: usize = 3;
const CRASHES_WITHIN: Duration = Duration::from_secs(300);

pub enum CodeEvent {
    /// The mistakes of this file are different now.
    Mistakes(PathBuf),
    /// A correction that someone chose, and the state of the texts it was made for.
    Change(Box<WorkspaceEdit>, u64),
    /// Someone asked for the place where a name comes from.
    Show(PathBuf, lsp_types::Range),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// No C or C++ is open.
    Idle,
    /// clangd isn't on this computer.
    Missing,
    Ready,
    /// It reads the files of the project, of which so many percent are done.
    Reading(u32),
    /// It crashed again and again.
    Stopped,
}

/// Everything that needs another clangd when it changes.
#[derive(Clone, PartialEq)]
pub struct Setup {
    pub compiler: Compiler,
    pub options: Options,
    /// The open folder, if there is one.
    pub folder: Option<PathBuf>,
    pub trusted: bool,
}

struct Open {
    document: WeakEntity<Document>,
    uri: Uri,
    version: i32,
    sent: Rope,
    found: Vec<lsp_types::Diagnostic>,
    problems: Vec<Problem>,
    sending: Option<Task<()>>,
}

/// A file that nobody has open here, but clangd has. It remembers what it read once
/// about the others, and doesn't notice when they change.
struct Kept {
    uri: Uri,
    version: i32,
    text: String,
}

pub struct Code {
    /// Knows the values of the program that is stopped.
    debugger: Entity<Debugger>,
    setup: Option<Setup>,
    files: Arc<Vec<PathBuf>>,
    pub status: Status,
    server: Option<Rc<Server>>,
    open: HashMap<PathBuf, Open>,
    kept: HashMap<PathBuf, Kept>,
    /// Grows with every change that is sent.
    texts: u64,
    crashes: Vec<Instant>,
    starting: Option<Task<()>>,
    listening: Option<Task<()>>,
}

impl EventEmitter<CodeEvent> for Code {}

impl Code {
    pub fn new(debugger: Entity<Debugger>) -> Self {
        Self {
            debugger,
            setup: None,
            files: Arc::default(),
            status: Status::Idle,
            server: None,
            open: HashMap::new(),
            kept: HashMap::new(),
            texts: 0,
            crashes: Vec::new(),
            starting: None,
            listening: None,
        }
    }

    /// Call it whenever one of these may have changed.
    pub fn set_up(&mut self, setup: Setup, files: Arc<Vec<PathBuf>>, cx: &mut Context<Self>) {
        let other_files = !Arc::ptr_eq(&self.files, &files);
        self.files = files;
        if self.setup.as_ref() != Some(&setup) {
            self.setup = Some(setup);
            self.crashes.clear();
            self.start(cx);
        } else if other_files {
            self.list_files(cx).detach();
        }
    }

    /// For the button after too many crashes, and once clangd was installed.
    pub fn start_again(&mut self, cx: &mut Context<Self>) {
        self.crashes.clear();
        self.start(cx);
    }

    fn place(setup: &Setup) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        (&setup.folder, &setup.compiler.c, &setup.compiler.version).hash(&mut hasher);
        places::cache()
            .join("code")
            .join(format!("{:016x}", hasher.finish()))
    }

    /// Tells clangd which files there are. Whether that worked is the answer.
    fn list_files(&self, cx: &mut Context<Self>) -> Task<std::io::Result<()>> {
        let Some(setup) = self.setup.clone() else {
            return Task::ready(Ok(()));
        };
        let mut files = self.files.to_vec();
        let others = self.open.keys().filter(|path| !self.files.contains(path));
        files.extend(others.cloned());
        cx.background_executor().spawn(async move {
            let folder = setup.folder.clone().unwrap_or_else(places::home);
            let (place, options) = (Self::place(&setup), &setup.options);
            database::write(&place, &setup.compiler, options, &folder, &files).map(drop)
        })
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        // The old one ends by itself.
        (self.server, self.listening, self.starting) = (None, None, None);
        self.kept.clear();
        for (path, open) in &mut self.open {
            open.version = 0;
            open.found.clear();
            open.problems.clear();
            cx.emit(CodeEvent::Mistakes(path.clone()));
        }
        self.status = Status::Idle;
        cx.notify();
        let Some(setup) = self.setup.clone().filter(|_| !self.open.is_empty()) else {
            return;
        };
        let listed = self.list_files(cx);
        self.starting = Some(cx.spawn(async move |this, cx| {
            let compiler = setup.compiler.clone();
            let found = cx
                .background_executor()
                .spawn(async move { clangd::find(&compiler) })
                .await;
            let listed = listed.await;
            let _ = this.update(cx, |this, cx| {
                this.starting = None;
                let started = found.map(|program| {
                    listed?;
                    let folder = setup.folder.clone().unwrap_or_else(places::home);
                    let (send, events) = async_channel::unbounded();
                    let place = Self::place(&setup);
                    let on_event = move |event| {
                        let _ = send.try_send(event);
                    };
                    let server = clangd::start(
                        &program,
                        &setup.compiler,
                        &folder,
                        &place,
                        setup.trusted,
                        on_event,
                    )?;
                    Ok::<_, std::io::Error>((server, events))
                });
                match started {
                    None => this.status = Status::Missing,
                    Some(Err(error)) => {
                        eprintln!("clangd can't start: {error}");
                        this.status = Status::Stopped;
                    }
                    Some(Ok((server, events))) => {
                        this.server = Some(Rc::new(server));
                        this.status = Status::Ready;
                        this.listen(events, cx);
                        this.send_all(cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn listen(&mut self, events: async_channel::Receiver<Event>, cx: &mut Context<Self>) {
        self.listening = Some(cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let Ok(()) = this.update(cx, |this, cx| this.on_event(event, cx)) else {
                    return;
                };
            }
        }));
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Ready(_) => {}
            Event::Diagnostics(found) => self.on_mistakes(found, cx),
            Event::Progress(progress) => {
                let ProgressParamsValue::WorkDone(progress) = progress.value;
                self.status = match progress {
                    WorkDoneProgress::Begin(_) => Status::Reading(0),
                    WorkDoneProgress::Report(report) => {
                        Status::Reading(report.percentage.unwrap_or(0))
                    }
                    WorkDoneProgress::End(_) => Status::Ready,
                };
                cx.notify();
            }
            Event::Ended => {
                let now = Instant::now();
                self.crashes
                    .retain(|crash| now.duration_since(*crash) < CRASHES_WITHIN);
                self.crashes.push(now);
                if self.crashes.len() < MOST_CRASHES {
                    self.start(cx);
                } else {
                    self.server = None;
                    self.status = Status::Stopped;
                    cx.notify();
                }
            }
        }
    }

    fn on_mistakes(&mut self, found: PublishDiagnosticsParams, cx: &mut Context<Self>) {
        let wants_tidy = self.setup.as_ref().is_some_and(|setup| {
            matches!(
                setup.options.strictness,
                Strictness::Strict | Strictness::Expert
            )
        });
        let Some(path) = clangd::path(&found.uri) else {
            return;
        };
        // An answer about an older text would mark the wrong places.
        let Some(open) = self
            .open
            .get_mut(&path)
            .filter(|open| found.version.is_none_or(|version| version == open.version))
        else {
            return;
        };
        open.found = found.diagnostics;
        if !wants_tidy {
            // The compiler doesn't say this, so it would only surprise.
            open.found.retain(|problem| {
                !matches!(&problem.code, Some(NumberOrString::String(code)) if code == "unused-includes")
            });
        }
        open.problems = convert::mistakes(&open.found, &path, &open.sent.to_string());
        cx.emit(CodeEvent::Mistakes(path));
    }

    /// What is wrong in this file now, or `None` when nobody is looking.
    pub fn problems(&self, path: &Path, cx: &App) -> Option<&[Problem]> {
        self.server
            .as_ref()
            .filter(|_| settings(cx).editor.live_problems)?;
        Some(&self.open.get(path)?.problems)
    }

    pub fn all_problems(&self, cx: &App) -> impl Iterator<Item = &Problem> {
        let shown = settings(cx).editor.live_problems;
        let open = self.open.values().filter(move |_| shown);
        open.flat_map(|open| &open.problems)
    }

    /// Follows a document from now on, also after it got another name.
    pub fn follow(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        let id = document.entity_id();
        let known = |open: &Open| open.document.entity_id() == id;
        let path = document.read(cx).path.clone();
        if self.open.get(&path).is_some_and(known) {
            return;
        }
        let before = self.open.iter().find(|(_, open)| known(open));
        let before = before.map(|(path, _)| path.clone());
        let is_new = before.is_none();
        if let Some(before) = before {
            self.close(&before, cx);
        }
        let Some(editor) = document.read(cx).editor().cloned() else {
            return;
        };
        let is_code = matches!(document.read(cx).language, "c" | "cpp");
        let text = editor.read(cx).text().clone();
        let helper = Rc::new(Helper {
            code: cx.weak_entity(),
            debugger: self.debugger.clone(),
            document: document.downgrade(),
            corrected: Cell::new(0),
        });
        editor.update(cx, |editor, _| {
            let lsp = editor.lsp_mut();
            let helper = is_code.then_some(helper);
            lsp.completion_provider = helper.clone().map(|helper| helper as _);
            lsp.hover_provider = helper.clone().map(|helper| helper as _);
            lsp.definition_provider = helper.clone().map(|helper| helper as _);
            lsp.show_document = helper.clone().map(|helper| {
                let code = helper.code.clone();
                Rc::new(
                    move |shown: &ShowDocumentParams, _: &mut Window, cx: &mut App| {
                        let Some(path) = clangd::path(&shown.uri) else {
                            return false;
                        };
                        let range = shown.selection.unwrap_or_default();
                        code.update(cx, |_, cx| cx.emit(CodeEvent::Show(path, range)))
                            .is_ok()
                    },
                ) as _
            });
            lsp.code_action_providers = helper.into_iter().map(|helper| helper as _).collect();
            lsp.completion_menu.max_width = px(560.);
            // clangd also finds a name by its middle or by some of its letters.
            lsp.set_completion_highlighter(Rc::new(|query, item| {
                let whole = highlight_contains(query, item);
                if whole.is_empty() {
                    highlight_characters(query, item)
                } else {
                    whole
                }
            }));
        });
        let Some(uri) = clangd::uri(&path).filter(|_| is_code && text.len() <= LARGEST) else {
            return;
        };
        if is_new {
            cx.observe_release(document, move |this, _, cx| {
                let path = this.open.iter().find_map(|(path, open)| {
                    (open.document.entity_id() == id).then(|| path.clone())
                });
                if let Some(path) = path {
                    this.close(&path, cx);
                }
            })
            .detach();
        }
        self.let_go(&path);
        let first = self.open.is_empty();
        let open = Open {
            document: document.downgrade(),
            uri,
            version: 0,
            sent: text,
            found: Vec::new(),
            problems: Vec::new(),
            sending: None,
        };
        self.open.insert(path.clone(), open);
        if self.server.is_none() && (first || self.status == Status::Idle) {
            if self.starting.is_none() {
                self.start(cx);
            }
            return;
        }
        // A file that isn't part of the folder has to be on the list first, or
        // clangd would guess how it is compiled.
        if self.files.contains(&path) {
            return self.send_all(cx);
        }
        let listed = self.list_files(cx);
        cx.spawn(async move |this, cx| {
            let _ = listed.await;
            let _ = this.update(cx, |this, cx| this.send_all(cx));
        })
        .detach();
    }

    fn close(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(open) = self.open.remove(path).filter(|open| open.version > 0) else {
            return;
        };
        let kept = Kept {
            uri: open.uri,
            version: open.version,
            text: open.sent.to_string(),
        };
        let was_changed = kept.version > 1;
        self.kept.insert(path.to_owned(), kept);
        if was_changed {
            self.changed_on_disk(vec![path.to_owned()], cx);
        } else {
            self.let_go(path);
        }
    }

    fn let_go(&mut self, path: &Path) {
        if let Some(kept) = self.kept.remove(path)
            && let Some(server) = &self.server
        {
            server.notify::<notification::DidCloseTextDocument>(DidCloseTextDocumentParams {
                text_document: TextDocumentIdentifier::new(kept.uri),
            });
        }
    }

    /// Call it when files changed that aren't open, whoever did it. Others are ignored.
    pub fn changed_on_disk(&mut self, mut paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        paths.retain(|path| {
            let is_code = language::of_source(path).is_some() || language::is_header(path);
            is_code && !self.open.contains_key(path)
        });
        paths.sort();
        paths.dedup();
        if self.server.is_none() || paths.is_empty() {
            return;
        }
        let new = paths.iter().filter(|path| !self.kept.contains_key(*path));
        if new.count() + self.kept.len() > MOST_KEPT {
            return self.start(cx);
        }
        let read = cx.background_executor().spawn(async move {
            let read = |path: PathBuf| {
                let bytes = std::fs::read(&path).ok();
                let text = bytes.and_then(|bytes| Some(text::decode(&bytes)?.source));
                (path, text.filter(|text| text.len() <= LARGEST))
            };
            paths.into_iter().map(read).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let files = read.await;
            let _ = this.update(cx, |this, cx| {
                // What a file had that is gone now can't be corrected in any other way.
                if files.iter().any(|(_, text)| text.is_none()) {
                    return this.start(cx);
                }
                for (path, text) in files {
                    this.keep(path, text.unwrap_or_default());
                }
            });
        })
        .detach();
    }

    fn keep(&mut self, path: PathBuf, text: String) {
        let Some(server) = self.server.clone() else {
            return;
        };
        if self.open.contains_key(&path) {
            return;
        }
        if let Some(kept) = self.kept.get_mut(&path) {
            if kept.text != text {
                kept.version += 1;
                kept.text = text;
                change(&server, &kept.uri, kept.version, kept.text.clone());
                self.texts += 1;
            }
            return;
        }
        let Some(uri) = clangd::uri(&path) else {
            return;
        };
        let is_c = match language::of_source(&path) {
            Some(language) => language == Language::C,
            None => language::of_header(&path, &text) == Language::C,
        };
        let name = if is_c { "c" } else { "cpp" };
        let version = 1;
        server.notify::<notification::DidOpenTextDocument>(DidOpenTextDocumentParams {
            text_document: TextDocumentItem::new(uri.clone(), name.into(), version, text.clone()),
        });
        self.texts += 1;
        self.kept.insert(path, Kept { uri, version, text });
    }

    /// Makes sure that clangd knows this text. `None` when it can't be asked.
    fn send(&mut self, path: &Path, text: &Rope, cpp: bool) -> Option<(Rc<Server>, Uri)> {
        let server = self.server.clone()?;
        let open = self.open.get_mut(path)?;
        if text.len() > LARGEST {
            return None;
        }
        if open.version == 0 {
            let language = if cpp { "cpp" } else { "c" };
            open.version = 1;
            open.sent = text.clone();
            server.notify::<notification::DidOpenTextDocument>(DidOpenTextDocumentParams {
                text_document: TextDocumentItem::new(
                    open.uri.clone(),
                    language.into(),
                    open.version,
                    text.to_string(),
                ),
            });
        } else if *text != open.sent {
            open.version += 1;
            self.texts += 1;
            open.sent = text.clone();
            change(&server, &open.uri, open.version, text.to_string());
        }
        Some((server, open.uri.clone()))
    }

    fn send_document(&mut self, path: &Path, cx: &App) -> Option<(Rc<Server>, Uri)> {
        let document = self.open.get(path)?.document.upgrade()?;
        let document = document.read(cx);
        let text = document.editor()?.read(cx).text().clone();
        self.send(path, &text, document.language == "cpp")
    }

    fn send_all(&mut self, cx: &App) {
        let paths: Vec<_> = self.open.keys().cloned().collect();
        for path in paths {
            self.send_document(&path, cx);
        }
    }

    /// Tells the state of all open texts. When it is another one than before a question,
    /// the places in the answer can be wrong.
    pub fn texts(&mut self, cx: &App) -> u64 {
        self.send_all(cx);
        self.texts
    }

    pub fn changed(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(open) = self.open.get_mut(path) else {
            return;
        };
        let path = path.to_owned();
        open.sending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, cx| {
                this.send_document(&path, cx);
            });
        }));
    }

    /// clangd looks again at the files that include a saved header.
    pub fn saved(&mut self, path: &Path, cx: &App) {
        if let Some((server, uri)) = self.send_document(path, cx) {
            server.notify::<notification::DidSaveTextDocument>(DidSaveTextDocumentParams {
                text_document: TextDocumentIdentifier::new(uri),
                text: None,
            });
        }
    }

    /// For a question about a place in an open file. Everything that isn't saved is
    /// sent before, because the answer can be about other files.
    pub fn at(
        &mut self,
        path: &Path,
        offset: usize,
        cx: &App,
    ) -> Option<(Rc<Server>, TextDocumentPositionParams)> {
        self.send_all(cx);
        self.in_document(path, offset, cx)
    }

    /// The same for a question that is asked at every key press, whose answer the
    /// other open files hardly change.
    pub fn in_document(
        &mut self,
        path: &Path,
        offset: usize,
        cx: &App,
    ) -> Option<(Rc<Server>, TextDocumentPositionParams)> {
        let (server, uri) = self.send_document(path, cx)?;
        let position = self.open.get(path)?.sent.offset_to_position(offset);
        let place = TextDocumentPositionParams::new(TextDocumentIdentifier::new(uri), position);
        Some((server, place))
    }

    /// Asks for the layout of an open file, or of a part of it. `style` counts where
    /// the project has none.
    pub fn format(
        &mut self,
        path: &Path,
        part: Option<Range<usize>>,
        style: Style,
        cx: &App,
    ) -> std::io::Result<Option<Answer<Option<Vec<TextEdit>>>>> {
        let Some((server, uri)) = self.send_document(path, cx) else {
            return Ok(None);
        };
        let Some(open) = self.open.get(path) else {
            return Ok(None);
        };
        let part = part.map(|part| {
            let place = |at| open.sent.offset_to_position(at);
            lsp_types::Range::new(place(part.start), place(part.end))
        });
        if format::own_style(path).is_some() {
            return Ok(Some(ask_format(&server, uri, part)));
        }
        let cpp = open
            .document
            .upgrade()
            .is_some_and(|document| document.read(cx).language == "cpp");
        let file = format::stand_in(&places::cache(), style, cpp)?;
        let Some(uri) = clangd::uri(&file) else {
            return Ok(None);
        };
        let language = if cpp { "cpp" } else { "c" };
        let text = open.sent.to_string();
        server.notify::<notification::DidOpenTextDocument>(DidOpenTextDocumentParams {
            text_document: TextDocumentItem::new(uri.clone(), language.into(), 1, text),
        });
        let answer = ask_format(&server, uri.clone(), part);
        server.notify::<notification::DidCloseTextDocument>(DidCloseTextDocumentParams {
            text_document: TextDocumentIdentifier::new(uri),
        });
        Ok(Some(answer))
    }
}

fn ask_format(
    server: &Server,
    uri: Uri,
    part: Option<lsp_types::Range>,
) -> Answer<Option<Vec<TextEdit>>> {
    let text_document = TextDocumentIdentifier::new(uri);
    // clangd takes the width of tabs from the style.
    let options = FormattingOptions::default();
    match part {
        Some(range) => server.request::<request::RangeFormatting>(DocumentRangeFormattingParams {
            text_document,
            range,
            options,
            work_done_progress_params: Default::default(),
        }),
        None => server.request::<request::Formatting>(DocumentFormattingParams {
            text_document,
            options,
            work_done_progress_params: Default::default(),
        }),
    }
}

fn change(server: &Server, uri: &Uri, version: i32, text: String) {
    server.notify::<notification::DidChangeTextDocument>(DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier::new(uri.clone(), version),
        content_changes: vec![TextDocumentContentChangeEvent {
            range: None,
            range_length: None,
            text,
        }],
    });
}

/// Answers the questions of one editor.
struct Helper {
    code: WeakEntity<Code>,
    debugger: Entity<Debugger>,
    document: WeakEntity<Document>,
    /// The state of the texts that the last corrections are for.
    corrected: Cell<u64>,
}

type Asked = Option<(Rc<Server>, TextDocumentPositionParams)>;

impl Helper {
    fn at(&self, text: &Rope, offset: usize, cx: &mut App) -> Asked {
        let document = self.document.upgrade()?;
        let document = document.read(cx);
        let (path, cpp) = (document.path.clone(), document.language == "cpp");
        let sent = self.code.update(cx, |code, _| code.send(&path, text, cpp));
        let (server, uri) = sent.ok()??;
        let position = text.offset_to_position(offset);
        let place = TextDocumentPositionParams::new(TextDocumentIdentifier::new(uri), position);
        Some((server, place))
    }
}

/// Whether completion can help after what was just typed.
fn is_worth_completing(before: &str) -> bool {
    let Some(last) = before.chars().next_back() else {
        return false;
    };
    if last.is_alphanumeric() || last == '_' {
        // Not in a number, such as 0xff.
        let word = before
            .rsplit(|char: char| !char.is_alphanumeric() && char != '_')
            .next();
        return word
            .and_then(|word| word.chars().next())
            .is_some_and(|first| !first.is_numeric());
    }
    let line = before.trim_start();
    match last {
        '.' => !before[..before.len() - 1].ends_with(|char: char| char == '.' || char.is_numeric()),
        '>' => before.ends_with("->"),
        ':' => before.ends_with("::"),
        '<' | '"' | '/' => line.starts_with('#') && line.contains("include"),
        _ => false,
    }
}

impl CompletionProvider for Helper {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        asked: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        let nothing = || Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        let row = text.offset_to_position(offset).line as usize;
        let before = text.slice(text.line_start_offset(row)..offset).to_string();
        let by_hand = asked.trigger_kind == CompletionTriggerKind::INVOKED;
        if !by_hand && !is_worth_completing(&before) {
            return nothing();
        }
        let Some((server, place)) = self.at(text, offset, cx) else {
            return nothing();
        };
        let answer = server.request::<request::Completion>(CompletionParams {
            text_document_position: place,
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: None,
        });
        cx.background_executor().spawn(async move {
            let mut items = match answer.get().await? {
                Some(CompletionResponse::Array(items)) => items,
                Some(CompletionResponse::List(list)) => list.items,
                None => Vec::new(),
            };
            items.sort_by(|a, b| {
                let key = |item: &CompletionItem| item.sort_text.clone().unwrap_or_default();
                key(a).cmp(&key(b))
            });
            for item in &mut items {
                item.label = item.label.trim().to_owned();
            }
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
        if !settings(cx).editor.completion {
            return false;
        }
        let mut typed = new_text.chars();
        // Text that was pasted isn't a question. The rest needs the text before it.
        matches!((typed.next(), typed.next()), (Some(char), None)
            if char.is_alphanumeric() || "_.>:<\"/".contains(char))
    }
}

impl HoverProvider for Helper {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        let value = self.value_at(text, offset, cx);
        let explained = self.explain(text, offset, cx);
        cx.background_executor().spawn(async move {
            let Some(value) = value else {
                return explained.await;
            };
            let Some(value) = value.await else {
                return explained.await;
            };
            // The value answers what someone wants to know while debugging. What
            // clangd says about the name comes after it.
            let explained = explained.await.ok().flatten();
            let mut words = value;
            if let Some(HoverContents::Markup(more)) = explained.map(|hover| hover.contents) {
                words += &format!("\n\n---\n\n{}", more.value);
            }
            Ok(Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: words,
                }),
                range: None,
            }))
        })
    }
}

impl Helper {
    fn value_at(&self, text: &Rope, offset: usize, cx: &App) -> Option<Task<Option<String>>> {
        let debugger = self.debugger.read(cx);
        if !debugger.is_stopped() {
            return None;
        }
        let row = text.offset_to_position(offset).line as usize;
        let line = text.slice_line(row).to_string();
        let expression = expression::at(&line, offset - text.line_start_offset(row))?;
        debugger.explain(expression, cx)
    }

    fn explain(
        &self,
        text: &Rope,
        offset: usize,
        cx: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        if !settings(cx).editor.hover_info {
            return Task::ready(Ok(None));
        }
        let Some((server, place)) = self.at(text, offset, cx) else {
            return Task::ready(Ok(None));
        };
        let cpp = self
            .document
            .upgrade()
            .is_some_and(|document| document.read(cx).language == "cpp");
        let answer = server.request::<request::HoverRequest>(HoverParams {
            text_document_position_params: place,
            work_done_progress_params: Default::default(),
        });
        cx.background_executor()
            .spawn(async move { Ok(answer.get().await?.map(|hover| short_hover(hover, cpp))) })
    }
}

/// clangd says most things twice, in words and in code. This keeps the code, then what
/// the comment says, then the header.
fn short_hover(mut hover: Hover, cpp: bool) -> Hover {
    if let HoverContents::Markup(contents) = &mut hover.contents {
        contents.value = short_explanation(&contents.value);
        if !cpp {
            // Words of C++ that clangd adds to the fields of C structures.
            let cleaned = contents.value.replace("\npublic: ", "\n");
            contents.value = cleaned.replace("// In (anonymous struct)\n", "");
        }
    }
    hover
}

fn short_explanation(words: &str) -> String {
    let Some(at) = words.rfind("---\n```cpp\n") else {
        return words.to_owned();
    };
    let (rest, code) = (&words[..at], &words[at + 4..]);
    let is_fixed = rest.starts_with("### enumerator") || code.contains("const");
    let mut comment = String::new();
    let mut header = "";
    let mut in_parameters = false;
    for line in rest.lines() {
        let line = line.trim_end();
        in_parameters &= line.starts_with("- ");
        if line.starts_with("Parameters:") {
            in_parameters = true;
        } else if line.starts_with("provided by ") {
            header = line;
        } else if line.starts_with("Value = ") && !is_fixed {
            // Only where a loop or a function starts, which is not worth knowing.
        } else if !in_parameters
            && line != "---"
            && !["### ", "→ ", "Type: ", "Passed "]
                .iter()
                .any(|start| line.starts_with(start))
        {
            comment += line;
            comment.push('\n');
        }
    }
    let header = header.replacen("provided by", "From", 1);
    [code.trim(), comment.trim(), &header]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Clang starts some corrections with a small letter and others not.
fn with_capital(mut action: CodeAction) -> CodeAction {
    if let Some(first) = action.title.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    action
}

/// Where a name comes from, in the one form that the editor knows.
pub fn definitions(answer: Option<GotoDefinitionResponse>) -> Vec<LocationLink> {
    let link = |place: Location| LocationLink {
        origin_selection_range: None,
        target_uri: place.uri,
        target_range: place.range,
        target_selection_range: place.range,
    };
    match answer {
        None => Vec::new(),
        Some(GotoDefinitionResponse::Scalar(place)) => vec![link(place)],
        Some(GotoDefinitionResponse::Array(places)) => places.into_iter().map(link).collect(),
        Some(GotoDefinitionResponse::Link(links)) => links,
    }
}

pub fn ask_definition(
    server: &Server,
    place: TextDocumentPositionParams,
) -> Answer<Option<GotoDefinitionResponse>> {
    server.request::<request::GotoDefinition>(GotoDefinitionParams {
        text_document_position_params: place,
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    })
}

impl DefinitionProvider for Helper {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<LocationLink>>> {
        let Some((server, place)) = self.at(text, offset, cx) else {
            return Task::ready(Ok(Vec::new()));
        };
        let answer = ask_definition(&server, place);
        cx.background_executor()
            .spawn(async move { Ok(definitions(answer.get().await?)) })
    }
}

impl CodeActionProvider for Helper {
    fn id(&self) -> SharedString {
        "clangd".into()
    }

    fn code_actions(
        &self,
        editor: Entity<EditorState>,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<CodeAction>>> {
        let text = editor.read(cx).text().clone();
        let Some((server, place)) = self.at(&text, range.start, cx) else {
            return Task::ready(Ok(Vec::new()));
        };
        if let Ok(texts) = self.code.update(cx, |code, _| code.texts) {
            self.corrected.set(texts);
        }
        let range = lsp_types::Range::new(place.position, text.offset_to_position(range.end));
        let path = self
            .document
            .upgrade()
            .map(|document| document.read(cx).path.clone());
        let code = self.code.upgrade();
        // Corrections belong to a mistake, and people are rarely exactly on it.
        let on_these_lines = |(problem, shown): &(&lsp_types::Diagnostic, &Problem)| {
            problem.range.start.line.min(shown.line - 1) <= range.end.line
                && problem.range.end.line >= range.start.line
        };
        let diagnostics: Vec<_> = path
            .zip(code)
            .and_then(|(path, code)| {
                let open = code.read(cx).open.get(&path)?;
                let all = open.found.iter().zip(&open.problems);
                let near = all.filter(on_these_lines);
                Some(near.map(|(problem, _)| problem.clone()).collect())
            })
            .unwrap_or_default();
        let whole = diagnostics.iter().fold(range, |range, problem| {
            lsp_types::Range::new(
                range.start.min(problem.range.start),
                range.end.max(problem.range.end),
            )
        });
        let answer = server.request::<request::CodeActionRequest>(CodeActionParams {
            text_document: place.text_document,
            range: whole,
            context: CodeActionContext {
                diagnostics,
                only: Some(vec![CodeActionKind::QUICKFIX]),
                trigger_kind: None,
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
        cx.background_executor().spawn(async move {
            let actions = answer.get().await?.unwrap_or_default();
            let ready = actions.into_iter().filter_map(|action| match action {
                CodeActionOrCommand::CodeAction(action) if action.edit.is_some() => Some(action),
                _ => None,
            });
            Ok(ready.map(with_capital).collect())
        })
    }

    fn perform_code_action(
        &self,
        _: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<()>> {
        let texts = self.corrected.get();
        let done = self.code.update(cx, |_, cx| {
            if let Some(edit) = action.edit {
                cx.emit(CodeEvent::Change(Box::new(edit), texts));
            }
        });
        Task::ready(done)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{is_worth_completing, short_explanation};

    #[test]
    fn explains_without_repeating() {
        let words = "### instance-method `update`  \n\n---\nprovided by `\"world.hpp\"`  \n\n---\n→ `void`  \nParameters:  \n- `float dt`\n\nMoves every particle.\n- One\n\n---\n```cpp\n// In World\npublic: void update(float dt)\n```";
        assert_eq!(
            short_explanation(words),
            "```cpp\n// In World\npublic: void update(float dt)\n```\n\nMoves every particle.\n- One\n\nFrom `\"world.hpp\"`"
        );
        assert_eq!(short_explanation("### `x`\n\nText"), "### `x`\n\nText");
    }

    #[test]
    fn completes_names_and_not_numbers() {
        for text in [
            "pri",
            "a.",
            "p->",
            "std::",
            "#include <",
            "# include \"src/",
            "x1",
            "(é",
        ] {
            assert!(is_worth_completing(text), "{text}");
        }
        for text in [
            "", "12", "0xff", "1.", "a >", "a ? b :", "a <", "\"", "a /", "..", "a ",
        ] {
            assert!(!is_worth_completing(text), "{text}");
        }
    }
}
