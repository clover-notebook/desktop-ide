//! What the app knows about the code that is open. It starts clangd, keeps it in step
//! with the editors and passes their questions on.

mod argument_names;
pub mod assembly;
pub mod build_files;
mod c_library;
mod cells;
mod comments;
mod deeper;
mod difference;
mod drawn;
pub mod hierarchy;
mod includes;
pub mod layout;
mod left_out;
mod macros;
mod meaning;
pub mod moving;
mod own_names;
pub mod signature;
mod survey;
mod uses;
mod values;

pub use difference::changed_bytes;
use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clover_comments::doxygen;
use clover_debug::expression;
use clover_language::format::{self, Style};
use clover_language::hierarchy::Signs;
use clover_language::lsp_types::{self, *};
use clover_language::refactor::known;
use clover_language::server::{Answer, Event, Server};
use clover_language::{advice, clangd, convert, database, outline};
use clover_settings::commands::Command;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::{Diagnostic as Problem, Severity};
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::{CStandard, Options, Strictness};
use clover_values::hidden::Text;
use clover_words::t;
use clover_workspace::text;
use gpui_kit::component::input::{
    CodeActionProvider, CompletionProvider, DefinitionProvider, EditorState, HoverProvider, Rope,
    RopeExt, highlight_characters, highlight_contains,
};
use gpui_kit::{prelude::*, *};

use crate::debug_marks;
use crate::debugger::Debugger;
use crate::document::Document;
use crate::hidden_letters;
use crate::notebook::NotebookView;
use crate::places;
use crate::preferences::settings;
use crate::snippets;
use crate::spelling;
pub use cells::{Sheet, Sheets};

/// clangd reads the whole file again after a pause as long as this.
const PAUSE: Duration = Duration::from_millis(120);
/// Even large libraries in one file, such as SQLite with 10 MB, are smaller. For longer
/// ones clangd needs too much time and memory after each change.
pub const LARGEST: usize = 16 * 1024 * 1024;
/// clangd keeps so many files that changed while they were closed. With more, a new
/// start is quicker.
const MOST_KEPT: usize = 20;
/// It is started again after a crash, but not forever.
const MOST_CRASHES: usize = 3;
const CRASHES_WITHIN: Duration = Duration::from_secs(300);

/// Each with its file, or its cell in a notebook.
pub type Names = Vec<(PathBuf, outline::Name)>;

pub enum CodeEvent {
    /// The mistakes of this file are different now.
    Mistakes(PathBuf),
    /// A correction that someone chose, and the state of the texts it was made for.
    Change(Box<WorkspaceEdit>, u64),
    /// Someone chose one of our own changes from the corrections.
    Do(Command),
    /// Someone asked for the place where a name comes from.
    Show(PathBuf, lsp_types::Range),
    /// So many files were checked.
    Checked(usize),
    /// Someone doesn't want this rule in the project of the file.
    TurnOff(String, PathBuf),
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
    /// That of Clang-Tidy.
    pub advice: bool,
    /// How CMake compiles its files, if the folder is one of its projects.
    pub commands: Arc<Vec<serde_json::Value>>,
}

struct Open {
    document: WeakEntity<Document>,
    /// The name under which clangd knows it. For a notebook, no such file exists.
    place: PathBuf,
    uri: Uri,
    /// What the program of a notebook consists of.
    sheet: Option<Sheet>,
    version: i32,
    /// clangd said something about it, so it counts when someone asks where a name is used.
    is_read: bool,
    sent: Rope,
    found: Vec<lsp_types::Diagnostic>,
    problems: Vec<Problem>,
    /// The line of each problem in the text that clangd has.
    lines: Vec<u32>,
    left_out: left_out::LeftOut,
    meanings: meaning::Meanings,
    argument_names: argument_names::Names,
    sending: Option<Task<()>>,
}

/// A question about a place in an open file, for clangd.
#[derive(Clone)]
pub struct Asked {
    pub server: Rc<Server>,
    pub uri: Uri,
    position: lsp_types::Position,
    /// The cell, if it is about one.
    cell: Option<(Sheet, usize)>,
    /// Turns the answer into one about cells.
    pub sheets: Sheets,
}

impl Asked {
    pub fn place(&self) -> TextDocumentPositionParams {
        let document = TextDocumentIdentifier::new(self.uri.clone());
        TextDocumentPositionParams::new(document, self.position)
    }

    /// Another place in the same editor, as clangd knows it.
    pub fn elsewhere(&self, mut position: lsp_types::Position) -> Option<lsp_types::Position> {
        if let Some((sheet, cell)) = &self.cell {
            position.line = sheet.reading.line(*cell, position.line)?;
        }
        Some(position)
    }

    /// The notebook and the cell that it is about.
    pub fn sheet(&self) -> Option<(&Sheet, usize)> {
        self.cell.as_ref().map(|(sheet, cell)| (sheet, *cell))
    }

    fn cell(&self) -> Option<usize> {
        self.cell.as_ref().map(|(_, cell)| *cell)
    }
}

fn bring_rules(path: &Path, open: &Open) {
    if open.sheet.is_some()
        && let Err(error) = advice::bring_rules(path, &open.place)
    {
        eprintln!("The rules for advice can't be used in a notebook: {error}");
    }
}

/// Where clangd thinks that the program of a notebook is.
fn place_of_cells(notebook: &Path, is_cpp: bool) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    notebook.hash(&mut hasher);
    let name = if is_cpp { "notebook.cpp" } else { "notebook.c" };
    let folder = format!("{:016x}", hasher.finish());
    places::cache()
        .join("code")
        .join("cells")
        .join(folder)
        .join(name)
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
    /// Whether the files of the folder are still being looked for.
    waiting: bool,
    own_names: own_names::OwnNames,
    lists: database::Order,
    pub status: Status,
    server: Option<Rc<Server>>,
    open: HashMap<PathBuf, Open>,
    kept: HashMap<PathBuf, Kept>,
    signs: Signs,
    uses: uses::Uses,
    legend: clover_language::meaning::Legend,
    /// The same for moving code.
    outer_signs: clover_language::refactor::moving::Signs,
    survey: Option<survey::Running>,
    /// Files to check once clangd is there.
    to_check: Vec<PathBuf>,
    /// What the last check found in files that aren't open.
    checked: HashMap<PathBuf, Vec<Problem>>,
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
            waiting: false,
            own_names: Default::default(),
            lists: database::Order::default(),
            status: Status::Idle,
            server: None,
            open: HashMap::new(),
            kept: HashMap::new(),
            signs: Signs::default(),
            uses: Default::default(),
            legend: Default::default(),
            outer_signs: clover_language::refactor::moving::Signs::default(),
            survey: None,
            to_check: Vec::new(),
            checked: HashMap::new(),
            texts: 0,
            crashes: Vec::new(),
            starting: None,
            listening: None,
        }
    }

    /// The app closes.
    pub fn end(&mut self) {
        if let Some(server) = self.server.take() {
            server.end();
        }
    }

    /// How the open folder is built.
    pub fn options(&self) -> Option<&Options> {
        self.setup.as_ref().map(|setup| &setup.options)
    }

    /// Call it whenever one of these may have changed. Without `files`, they aren't
    /// known yet.
    pub fn set_up(
        &mut self,
        setup: Setup,
        files: Option<Arc<Vec<PathBuf>>>,
        cx: &mut Context<Self>,
    ) {
        let waited = std::mem::replace(&mut self.waiting, files.is_none());
        let files = files.unwrap_or_default();
        // The list is read again after every save, and is mostly the same.
        let other_files = self.files != files;
        self.files = files;
        if other_files {
            let (names, files) = (self.own_names.clone(), self.own_files(self.files.to_vec()));
            cx.background_executor()
                .spawn(async move { names.read_project(&files) })
                .detach();
        }
        if self.setup.as_ref() != Some(&setup) || (waited && !self.waiting) {
            self.setup = Some(setup);
            self.crashes.clear();
            self.start(cx);
        } else if other_files {
            self.list_files(cx).detach();
        }
    }

    /// Those that the person wrote, not a copy of a library in the project.
    fn own_files(&self, mut files: Vec<PathBuf>) -> Vec<PathBuf> {
        let folder = self.setup.as_ref().and_then(|setup| setup.folder.clone());
        let folder = folder.unwrap_or_default();
        files.retain(|path| !clover_build::testing::is_of_others(path, &folder));
        files
    }

    /// Whether this file belongs to no open folder.
    fn is_alone(&self, path: &Path) -> bool {
        !self.files.iter().any(|known| known == path)
    }

    /// Reads the names in other editors, where they may not be saved yet.
    fn names_around(&self, here: &Path) -> own_names::OwnNames {
        for (path, open) in &self.open {
            let stamp = own_names::Stamp::InEditor(open.version);
            if path != here && open.sheet.is_none() && !self.own_names.has(path, stamp) {
                self.own_names
                    .read_text(path, open.version, &open.sent.to_string());
            }
        }
        self.own_names.clone()
    }

    /// For the button after too many crashes, and once clangd was installed.
    pub fn start_again(&mut self, cx: &mut Context<Self>) {
        self.crashes.clear();
        self.start(cx);
    }

    fn place(setup: &Setup) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        let compiler = &setup.compiler;
        (&setup.folder, compiler.place(), &compiler.version).hash(&mut hasher);
        places::cache()
            .join("code")
            .join(format!("{:016x}", hasher.finish()))
    }

    /// Tells clangd which files there are. Whether that worked is the answer.
    fn list_files(&mut self, cx: &mut Context<Self>) -> Task<std::io::Result<()>> {
        let Some(setup) = self.setup.clone() else {
            return Task::ready(Ok(()));
        };
        let mut files = self.files.to_vec();
        let others = self.open.keys().filter(|path| !self.files.contains(path));
        files.extend(others.cloned());
        let turn = self.lists.turn();
        cx.background_executor().spawn(async move {
            let folder = setup.folder.clone().unwrap_or_else(places::home);
            let (place, options) = (Self::place(&setup), &setup.options);
            turn.write(|| {
                database::write(
                    &place,
                    &setup.compiler,
                    options,
                    &folder,
                    &files,
                    &setup.commands,
                )
            })
            .map(drop)
        })
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        // The old one ends by itself.
        (self.server, self.listening, self.starting) = (None, None, None);
        self.kept.clear();
        self.survey = None;
        self.checked.clear();
        for (path, open) in &mut self.open {
            bring_rules(path, open);
            open.version = 0;
            open.found.clear();
            open.problems.clear();
            cx.emit(CodeEvent::Mistakes(path.clone()));
        }
        self.status = Status::Idle;
        cx.notify();
        // With half a list, clangd would not find everything that uses a name, and it
        // only looks at the list again when it reads another file.
        let Some(setup) = self
            .setup
            .clone()
            .filter(|_| !self.waiting)
            .filter(|_| !self.open.is_empty() || !self.to_check.is_empty())
        else {
            return;
        };
        let listed = self.list_files(cx);
        self.starting = Some(cx.spawn(async move |this, cx| {
            let compiler = setup.compiler.clone();
            let found = cx
                .background_executor()
                .spawn(async move {
                    let own = || clangd::in_folder(&places::toolchain().join("bin"));
                    clangd::find(&compiler).or_else(own)
                })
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
                        setup.advice,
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
                        let files = std::mem::take(&mut this.to_check);
                        if !files.is_empty() {
                            this.check(files, cx);
                        }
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
            Event::Ready(capabilities) => {
                self.signs = Signs::of(&capabilities);
                self.legend = clover_language::meaning::Legend::of(&capabilities);
                self.outer_signs = clover_language::refactor::moving::Signs::of(&capabilities);
            }
            Event::Diagnostics(found) => self.on_mistakes(found, cx),
            Event::LeftOut(found) => self.on_left_out(found, cx),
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
        let Some(place) = clangd::path(&found.uri) else {
            return;
        };
        self.on_checked(&place, &found, cx);
        // An answer about an older text would mark the wrong places.
        let known = self.open.iter_mut().find(|(_, open)| open.place == place);
        let Some((path, open)) =
            known.filter(|(_, open)| found.version.is_none_or(|version| version == open.version))
        else {
            return;
        };
        let path = path.clone();
        open.is_read = true;
        open.found = found.diagnostics;
        if !wants_tidy {
            // The compiler doesn't say this, so it would only surprise.
            open.found.retain(|problem| {
                !matches!(&problem.code, Some(NumberOrString::String(code)) if code == "unused-includes")
            });
        }
        open.problems = convert::mistakes(&open.found, &place, &open.sent.to_string());
        open.lines = open.problems.iter().map(|problem| problem.line).collect();
        if let Some(sheet) = &open.sheet {
            let all = std::mem::take(&mut open.found).into_iter();
            let all = all.zip(std::mem::take(&mut open.problems));
            let all = all.zip(std::mem::take(&mut open.lines));
            for ((found, problem), line) in all {
                if let Some(problem) = sheet.problem(problem) {
                    open.found.push(found);
                    open.problems.push(problem);
                    open.lines.push(line);
                }
            }
        }
        self.ask_meanings(&path, cx);
        self.ask_argument_names(&path, cx);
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
        let checked = self.checked.values().flatten();
        open.flat_map(|open| &open.problems).chain(checked)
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
        let (sheet, text) = {
            let read = document.read(cx);
            let sheet = read
                .notebook()
                .map(|view| sheet(&path, view.read(cx), None, cx));
            let text = match (&sheet, read.editor()) {
                (Some(sheet), _) => Rope::from(sheet.reading.text.as_str()),
                (None, Some(editor)) => editor.read(cx).text().clone(),
                (None, None) => return,
            };
            (sheet, text)
        };
        self.help_text(document, cx);
        let is_code = matches!(document.read(cx).language, "c" | "cpp") || sheet.is_some();
        let place = match &sheet {
            Some(sheet) => place_of_cells(&path, sheet.is_cpp),
            None => path.clone(),
        };
        let Some(uri) = clangd::uri(&place).filter(|_| is_code && text.len() <= LARGEST) else {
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
        self.interrupt(&path, cx);
        self.checked.remove(&path);
        self.let_go(&path);
        let first = self.open.is_empty();
        let is_notebook = sheet.is_some();
        let open = Open {
            document: document.downgrade(),
            place,
            uri,
            sheet,
            version: 0,
            is_read: false,
            sent: text,
            found: Vec::new(),
            problems: Vec::new(),
            lines: Vec::new(),
            left_out: left_out::LeftOut::default(),
            meanings: meaning::Meanings::default(),
            argument_names: argument_names::Names::default(),
            sending: None,
        };
        bring_rules(&path, &open);
        self.open.insert(path.clone(), open);
        if self.server.is_none() && (first || self.status == Status::Idle) {
            if self.starting.is_none() {
                self.start(cx);
            }
            return;
        }
        // A file that isn't part of the folder has to be on the list first, or
        // clangd would guess how it is compiled. It is told that about notebooks when
        // they are sent.
        if is_notebook || self.files.contains(&path) {
            return self.send_all(cx);
        }
        let listed = self.list_files(cx);
        cx.spawn(async move |this, cx| {
            let _ = listed.await;
            let _ = this.update(cx, |this, cx| this.send_all(cx));
        })
        .detach();
    }

    /// Makes one editor ask clangd: that of a file, or of a cell with this number.
    pub fn help(
        &mut self,
        editor: &Entity<EditorState>,
        document: &Entity<Document>,
        cell: Option<u64>,
        is_code: bool,
        cx: &mut Context<Self>,
    ) {
        let helper = Rc::new(Helper {
            code: cx.weak_entity(),
            debugger: self.debugger.clone(),
            document: document.downgrade(),
            cell,
            corrected: Cell::new(0),
        });
        if is_code {
            self.follow_uses(helper.clone(), editor, cx);
        }
        editor.update(cx, |editor, _| {
            let lsp = editor.lsp_mut();
            let helper = is_code.then_some(helper);
            lsp.completion_provider = helper.clone().map(|helper| helper as _);
            lsp.hover_provider = helper.clone().map(|helper| helper as _);
            lsp.definition_provider = helper.clone().map(|helper| helper as _);
            // Without clangd, the editor keeps the one for hidden characters.
            if let Some(helper) = &helper {
                lsp.inlay_hint_provider = Some(helper.clone());
            }
            lsp.show_document = helper
                .as_ref()
                .map(|helper| Rc::new(shows(helper.code.clone())) as _);
            // These two belong to every text.
            let providers = &mut lsp.code_action_providers;
            providers.retain(|other| [spelling::ID, hidden_letters::ID].contains(&&*other.id()));
            providers.extend(helper.map(|helper| helper as Rc<dyn CodeActionProvider>));
            lsp.completion_menu.max_width = px(560.);
            // clangd also finds a name by its middle or by some of its letters.
            lsp.set_completion_highlighter(Rc::new(highlight));
        });
        // A cell gets its editor when it is seen first, long after the answers.
        if cell.is_some() {
            let path = document.read(cx).path.clone();
            self.color_names(&path, cx);
            self.fade(&path, cx);
        }
    }

    /// Helps in the editor of a whole file.
    fn help_text(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        let read = document.read(cx);
        let (language, editor) = (read.language, read.editor().cloned());
        if let Some(editor) = editor {
            self.help(&editor, document, None, matches!(language, "c" | "cpp"), cx);
            if language == "cmake" {
                self.help_with_build(&editor, document, cx);
            }
        }
    }

    /// Helps in a second view of a file that is already followed.
    pub fn help_second_view(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        self.help_text(document, cx);
        let path = document.read(cx).path.clone();
        self.color_names(&path, cx);
        self.fade(&path, cx);
    }

    /// The same for a CMake file, which clangd doesn't know.
    fn help_with_build(
        &self,
        editor: &Entity<EditorState>,
        document: &Entity<Document>,
        cx: &mut Context<Self>,
    ) {
        let helper = Rc::new(build_files::BuildHelper {
            code: cx.weak_entity(),
            document: document.downgrade(),
        });
        editor.update(cx, |editor, _| {
            let lsp = editor.lsp_mut();
            lsp.completion_provider = Some(helper.clone());
            lsp.hover_provider = Some(helper.clone());
            lsp.show_document = Some(Rc::new(shows(helper.code.clone())));
            lsp.definition_provider = Some(helper);
            // Only the last part of ${NAME or src/name is in the list.
            lsp.set_completion_highlighter(Rc::new(|query, item| {
                highlight(query.rsplit(['{', '/']).next().unwrap_or_default(), item)
            }));
        });
    }

    fn close(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(open) = self.open.remove(path).filter(|open| open.version > 0) else {
            return;
        };
        if !self.checked.is_empty() && open.sheet.is_none() {
            self.checked.insert(path.to_owned(), open.problems);
        }
        let kept = Kept {
            uri: open.uri,
            version: open.version,
            text: open.sent.to_string(),
        };
        // Nothing but its own cells has the program of a notebook.
        let was_changed = kept.version > 1 && open.sheet.is_none();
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
        if paths.iter().any(|path| path.ends_with(advice::FILE_NAME)) {
            return self.start(cx);
        }
        paths.retain(|path| {
            let is_code = language::of_source(path).is_some() || language::is_header(path);
            is_code && !self.open.contains_key(path)
        });
        paths.sort();
        paths.dedup();
        let (names, files) = (self.own_names.clone(), self.own_files(paths.clone()));
        cx.background_executor()
            .spawn(async move { names.read_files(&files) })
            .detach();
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
                    this.interrupt(&path, cx);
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
                let whole = TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: kept.text.clone(),
                };
                change(&server, &kept.uri, kept.version, whole);
                self.texts += 1;
            }
            return;
        }
        if let Some(kept) = show(&server, &path, text) {
            self.texts += 1;
            self.kept.insert(path, kept);
        }
    }

    /// Makes sure that clangd knows this text. `None` when it can't be asked.
    fn send(&mut self, path: &Path, text: &Rope, cpp: bool) -> Option<Rc<Server>> {
        let server = self.server.clone()?;
        let open = self.open.get_mut(path)?;
        if text.len() > LARGEST {
            return None;
        }
        if open.version == 0 {
            let language = if cpp { "cpp" } else { "c" };
            open.version = 1;
            open.sent = text.clone();
            if open.sheet.is_some()
                && let Some(setup) = &self.setup
            {
                let folder = setup.folder.clone().unwrap_or_else(places::home);
                let mut options = setup.options.clone();
                clover_build::notebook::set_options(&mut options, path, &folder);
                let compiler = &setup.compiler;
                database::tell(&server, compiler, &options, &folder, &open.place);
            } else if language::is_header(path)
                && let Some(setup) = &self.setup
            {
                let language = if cpp { Language::Cpp } else { Language::C };
                let is_like = |file: &PathBuf| language::of_source(file) == Some(language);
                if setup.commands.is_empty() && !self.files.iter().any(is_like) {
                    let folder = setup.folder.clone().unwrap_or_else(places::home);
                    let (compiler, options) = (&setup.compiler, &setup.options);
                    database::tell_as(&server, compiler, options, &folder, path, language);
                }
            }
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
            let changed = difference::between(&open.sent, text);
            open.sent = text.clone();
            change(&server, &open.uri, open.version, changed);
        }
        Some(server)
    }

    fn send_sheet(&mut self, path: &Path, sheet: Sheet) -> Option<Rc<Server>> {
        let open = self.open.get_mut(path)?;
        let is_cpp = sheet.is_cpp;
        let same = open
            .sheet
            .as_ref()
            .is_some_and(|last| last.reading == sheet.reading);
        let text = if same {
            open.sent.clone()
        } else {
            Rope::from(sheet.reading.text.as_str())
        };
        open.sheet = Some(sheet);
        self.send(path, &text, is_cpp)
    }

    fn send_document(&mut self, path: &Path, cx: &App) -> Option<Rc<Server>> {
        let document = self.open.get(path)?.document.upgrade()?;
        let document = document.read(cx);
        if let Some(view) = document.notebook() {
            return self.send_sheet(path, sheet(path, view.read(cx), None, cx));
        }
        let text = document.editor()?.read(cx).text().clone();
        self.send(path, &text, document.language == "cpp")
    }

    pub fn sheets(&self) -> Sheets {
        let sheets = self.open.values();
        Sheets::new(sheets.filter_map(|open| Some((open.place.clone(), open.sheet.clone()?))))
    }

    /// The same question once more, when other notebooks may be open.
    pub fn once_more(&self, asked: &Asked) -> Asked {
        Asked {
            sheets: self.sheets(),
            ..asked.clone()
        }
    }

    pub fn has_read(&self, path: &Path) -> bool {
        self.open.get(path).is_some_and(|open| open.is_read)
    }

    /// A question about a place in a text that clangd knows. `position` is one in the
    /// cell if there is one.
    fn ask(
        &self,
        server: Rc<Server>,
        path: &Path,
        cell: Option<usize>,
        position: lsp_types::Position,
    ) -> Option<Asked> {
        let open = self.open.get(path)?;
        let mut asked = Asked {
            server,
            uri: open.uri.clone(),
            position,
            cell: open.sheet.clone().zip(cell),
            sheets: self.sheets(),
        };
        asked.position = asked.elsewhere(position)?;
        Some(asked)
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
        if let Some(server) = self.send_document(path, cx)
            && let Some(uri) = self.open.get(path).map(|open| open.uri.clone())
        {
            server.notify::<notification::DidSaveTextDocument>(DidSaveTextDocumentParams {
                text_document: TextDocumentIdentifier::new(uri),
                text: None,
            });
        }
    }

    /// For a question about the cursor in an open file. Everything that isn't saved is
    /// sent before, because the answer can be about other files.
    pub fn at(&mut self, path: &Path, offset: usize, cx: &App) -> Option<Asked> {
        self.send_all(cx);
        self.in_document(path, offset, cx)
    }

    /// The same for a question that is asked at every key press, whose answer the
    /// other open files hardly change.
    pub fn in_document(&mut self, path: &Path, offset: usize, cx: &App) -> Option<Asked> {
        let server = self.send_document(path, cx)?;
        let document = self.open.get(path)?.document.upgrade()?;
        let document = document.read(cx);
        let cell = match document.notebook() {
            Some(view) => Some(view.read(cx).code_cell()?),
            None => None,
        };
        let editor = document.editor_in_use(cx)?;
        let position = editor.read(cx).text().offset_to_position(offset);
        self.ask(server, path, cell, position)
    }

    /// Whether C is written as before 1999, with all variables first.
    pub fn is_old_c(&self) -> bool {
        self.options()
            .is_some_and(|options| options.c_standard == CStandard::C90)
    }

    /// Asks for the names in an open file. In a notebook, each comes with its cell.
    pub fn names_in(&mut self, path: &Path, cx: &App) -> Option<Task<Result<Names, String>>> {
        let server = self.send_document(path, cx)?;
        let (uri, sheets) = (self.open.get(path)?.uri.clone(), self.sheets());
        let answer = server.request::<request::DocumentSymbolRequest>(DocumentSymbolParams {
            text_document: TextDocumentIdentifier::new(uri.clone()),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
        let path = path.to_owned();
        Some(cx.background_executor().spawn(async move {
            let answer = answer.get().await;
            let names = outline::names(answer.map_err(|error| error.to_string())?);
            let placed = names.into_iter().filter_map(|mut name| {
                if sheets.is_file(&uri) {
                    return Some((path.clone(), name));
                }
                let place = |range| sheets.location(Location::new(uri.clone(), range));
                let own = place(name.place)?;
                // One that is cut off somehow still has its name.
                name.range = place(name.range).map_or(own.range, |whole| whole.range);
                name.place = own.range;
                Some((clangd::path(&own.uri)?, name))
            });
            Ok(placed.collect())
        }))
    }

    /// Asks for names in all files that clangd has read, those of the system too.
    pub fn names_in_project(
        &self,
        query: String,
    ) -> Option<(Answer<Option<Vec<SymbolInformation>>>, Sheets)> {
        let wanted = outline::Wanted { query, limit: 0 };
        let answer = self.server.as_ref()?.request::<outline::FindNames>(wanted);
        Some((answer, self.sheets()))
    }

    /// Asks for the layout of an open file or of one `cell` in it, or of a part.
    /// `style` counts where the project has none.
    pub fn format(
        &mut self,
        path: &Path,
        cell: Option<&Rope>,
        part: Option<Range<usize>>,
        style: Style,
        cx: &App,
    ) -> std::io::Result<Option<Answer<Option<Vec<TextEdit>>>>> {
        let Some(server) = self.send_document(path, cx) else {
            return Ok(None);
        };
        let Some(open) = self.open.get(path) else {
            return Ok(None);
        };
        let text = cell.unwrap_or(&open.sent);
        let part = part.map(|part| {
            let place = |at| text.offset_to_position(at);
            lsp_types::Range::new(place(part.start), place(part.end))
        });
        let has_style = format::own_style(path).is_some();
        if has_style && cell.is_none() {
            return Ok(Some(ask_format(&server, open.uri.clone(), part)));
        }
        let cpp = match &open.sheet {
            Some(sheet) => sheet.is_cpp,
            None => {
                let document = open.document.upgrade();
                document.is_some_and(|document| document.read(cx).language == "cpp")
            }
        };
        let file = if has_style {
            // clangd looks for the style from here. The file itself never exists.
            path.with_extension(if cpp { "cell.cpp" } else { "cell.c" })
        } else {
            format::stand_in(&places::cache(), style, cpp)?
        };
        let Some(uri) = clangd::uri(&file) else {
            return Ok(None);
        };
        let language = if cpp { "cpp" } else { "c" };
        let text = text.to_string();
        let mut answers = ask_formats(&server, &uri, language, text, [part]);
        Ok(answers.pop())
    }

    /// The change that a command of clangd makes, in the layout of the files. clangd
    /// has a style of its own for projects without one.
    pub fn change_of(
        &self,
        server: Rc<Server>,
        command: lsp_types::Command,
        cx: &mut App,
    ) -> Task<Option<WorkspaceEdit>> {
        let sheets = self.sheets();
        let open = self.open.iter();
        let open: HashMap<PathBuf, String> = open
            .filter(|(_, open)| open.sheet.is_none())
            .map(|(path, open)| (path.clone(), open.sent.to_string()))
            .collect();
        cx.spawn(async move |cx| {
            let edit = server.change_of(command).await.ok()??;
            if !convert::changes(edit.clone())?
                .iter()
                .all(|(path, _)| clangd::uri(path).is_some_and(|uri| sheets.is_file(&uri)))
            {
                return sheets.edit(edit, None);
            }
            #[allow(clippy::mutable_key_type)]
            let mut tidy = HashMap::new();
            for (path, edits) in convert::changes(edit)? {
                let uri = clangd::uri(&path)?;
                let text = match open.get(&path) {
                    Some(text) => Some(text.clone()),
                    None => std::fs::read(&path)
                        .ok()
                        .and_then(|bytes| Some(text::decode(&bytes)?.source)),
                };
                let text = text.filter(|_| format::own_style(&path).is_none());
                let Some(text) = text else {
                    tidy.insert(uri, edits);
                    continue;
                };
                let tabs = cx.update(|cx| crate::document::tabs(&text, &path, cx));
                let style = Style {
                    width: tabs.tab_size,
                    tabs: tabs.hard_tabs,
                };
                let (new, lines) = format::changed_lines(&text, &edits);
                let (new, lines) = format::apart(new, lines);
                let is_cpp = crate::document::language_name(&path, &text) == "cpp";
                let file = format::stand_in(&places::cache(), style, is_cpp).ok()?;
                let language = if is_cpp { "cpp" } else { "c" };
                let lines = lines.into_iter().map(Some);
                let place = clangd::uri(&file)?;
                let answers = ask_formats(&server, &place, language, new.clone(), lines);
                let mut more = Vec::new();
                for answer in answers {
                    more.extend(answer.get().await.ok().flatten().unwrap_or_default());
                }
                let new = convert::apply(&new, &more);
                tidy.insert(uri, vec![format::difference(&text, &new)]);
            }
            Some(WorkspaceEdit::new(tidy))
        })
    }
}

/// Shows clangd a file that isn't open here.
fn show(server: &Server, path: &Path, text: String) -> Option<Kept> {
    let uri = clangd::uri(path)?;
    let is_c = match language::of_source(path) {
        Some(language) => language == Language::C,
        None => language::of_header(path, &text) == Language::C,
    };
    let name = if is_c { "c" } else { "cpp" };
    let version = 1;
    server.notify::<notification::DidOpenTextDocument>(DidOpenTextDocumentParams {
        text_document: TextDocumentItem::new(uri.clone(), name.into(), version, text.clone()),
    });
    Some(Kept { uri, version, text })
}

/// Asks for the layout of parts of a text that is in no file.
fn ask_formats(
    server: &Server,
    uri: &Uri,
    language: &str,
    text: String,
    parts: impl IntoIterator<Item = Option<lsp_types::Range>>,
) -> Vec<Answer<Option<Vec<TextEdit>>>> {
    server.notify::<notification::DidOpenTextDocument>(DidOpenTextDocumentParams {
        text_document: TextDocumentItem::new(uri.clone(), language.into(), 1, text),
    });
    let ask = |part| ask_format(server, uri.clone(), part);
    let answers = parts.into_iter().map(ask).collect();
    server.notify::<notification::DidCloseTextDocument>(DidCloseTextDocumentParams {
        text_document: TextDocumentIdentifier::new(uri.clone()),
    });
    answers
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

fn change(server: &Server, uri: &Uri, version: i32, changed: TextDocumentContentChangeEvent) {
    server.notify::<notification::DidChangeTextDocument>(DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier::new(uri.clone(), version),
        content_changes: vec![changed],
    });
}

/// The cells as clangd reads them. While someone writes in a cell, `now` has its text.
pub fn sheet(path: &Path, view: &NotebookView, now: Option<(u64, &Rope)>, cx: &App) -> Sheet {
    Sheet {
        notebook: path.to_owned(),
        is_cpp: view.is_cpp(),
        reading: Arc::new(view.reading(now, cx)),
    }
}

/// The letters of a suggestion that someone typed.
fn highlight(query: &str, item: &CompletionItem) -> Vec<Range<usize>> {
    let whole = highlight_contains(query, item);
    if whole.is_empty() {
        highlight_characters(query, item)
    } else {
        whole
    }
}

/// Opens the place that a click with Ctrl asks for.
fn shows(code: WeakEntity<Code>) -> impl Fn(&ShowDocumentParams, &mut Window, &mut App) -> bool {
    move |shown, _, cx| {
        let Some(path) = clangd::path(&shown.uri) else {
            return false;
        };
        let range = shown.selection.unwrap_or_default();
        code.update(cx, |_, cx| cx.emit(CodeEvent::Show(path, range)))
            .is_ok()
    }
}

/// Answers the questions of one editor.
struct Helper {
    code: WeakEntity<Code>,
    debugger: Entity<Debugger>,
    document: WeakEntity<Document>,
    /// The number of the cell that the editor belongs to.
    cell: Option<u64>,
    /// The state of the texts that the last corrections are for.
    corrected: Cell<u64>,
}

impl Helper {
    fn at(&self, text: &Rope, offset: usize, cx: &mut App) -> Option<Asked> {
        let document = self.document.upgrade()?;
        let document = document.read(cx);
        let (path, cpp) = (document.path.clone(), document.language == "cpp");
        let position = text.offset_to_position(offset);
        let cell = match (self.cell, document.notebook()) {
            (Some(id), Some(view)) => {
                let view = view.read(cx);
                Some((view.index_of(id)?, sheet(&path, view, Some((id, text)), cx)))
            }
            _ => None,
        };
        let asked = self.code.update(cx, |code, _| match cell {
            Some((index, sheet)) => {
                let server = code.send_sheet(&path, sheet)?;
                code.ask(server, &path, Some(index), position)
            }
            None => {
                let server = code.send(&path, text, cpp)?;
                code.ask(server, &path, None, position)
            }
        });
        asked.ok()?
    }

    fn snippets(&self, text: &Rope, offset: usize, cx: &mut App) -> Vec<CompletionItem> {
        let Some((code, document)) = self.code.upgrade().zip(self.document.upgrade()) else {
            return Vec::new();
        };
        let is_old = code.read(cx).is_old_c();
        snippets::all(cx).update(cx, |snippets, cx| {
            snippets.suggest(document.read(cx), text, offset, is_old, cx)
        })
    }

    fn is_cpp(&self, cx: &App) -> bool {
        self.document.upgrade().is_some_and(|document| {
            let document = document.read(cx);
            let view = document.notebook();
            document.language == "cpp" || view.is_some_and(|view| view.read(cx).is_cpp())
        })
    }
}

/// The order of clangd, but names that start with what was typed come first: `sort`
/// before `partial_sort`.
fn put_in_order(items: &mut [CompletionItem], typed: &str) {
    let typed = typed.to_lowercase();
    items.sort_by_cached_key(|item| {
        let name = item.filter_text.as_deref().unwrap_or(item.label.trim());
        let starts = name.to_lowercase().starts_with(&typed);
        (!starts, item.sort_text.clone().unwrap_or_default())
    });
}

/// In a project with both languages, clangd also offers C the names of the C++ library.
fn leave_out_cpp(items: &mut Vec<CompletionItem>) {
    items.retain(|item| !item.label.contains("::"));
}

/// Whether someone just thinks of a name for a new variable, as in `for (int i`. What
/// exists already would only be in the way, and Enter would take it. Outside of a function
/// this can also be one that a header declares, so there the suggestions stay.
fn is_naming(before: &str) -> bool {
    const TYPES: [&str; 6] = ["int", "double", "float", "char", "bool", "auto"];
    const KINDS: [&str; 3] = ["struct", "enum", "union"];
    if !before.starts_with([' ', '\t']) && !before.contains('(') {
        return false;
    }
    let is_name = |char: char| char.is_alphanumeric() || char == '_';
    let words = before.trim_end_matches(is_name);
    let start = words.trim_end_matches([' ', '\t', '*', '&']);
    if start.len() == words.len() {
        return false;
    }
    let mut words = start.rsplit(|char: char| !is_name(char));
    let word = words.next().unwrap_or_default();
    let is_single = start[..start.len() - word.len()].ends_with(' ');
    TYPES.contains(&word)
        || (word.len() > 2 && word.ends_with("_t"))
        || (is_single && words.next().is_some_and(|kind| KINDS.contains(&kind)))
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
        let first = word.and_then(|word| word.chars().next());
        return first.is_some_and(|first| !first.is_numeric()) && !is_naming(before);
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
        if let Some(commands) = comments::commands(text, offset) {
            return Task::ready(Ok(CompletionResponse::Array(commands)));
        }
        let row = text.offset_to_position(offset).line as usize;
        let before = text.slice(text.line_start_offset(row)..offset).to_string();
        let by_hand = asked.trigger_kind == CompletionTriggerKind::INVOKED;
        if !by_hand && !is_worth_completing(&before) {
            return nothing();
        }
        let snippets = self.snippets(text, offset, cx);
        let Some(asked) = self.at(text, offset, cx) else {
            return Task::ready(Ok(CompletionResponse::Array(snippets)));
        };
        let answer = asked
            .server
            .request::<request::Completion>(CompletionParams {
                text_document_position: asked.place(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
                context: None,
            });
        let (sheets, uri, cell) = (asked.sheets.clone(), asked.uri.clone(), asked.cell());
        let is_name = |char: &char| char.is_alphanumeric() || *char == '_';
        let typed: String = before.chars().rev().take_while(is_name).collect();
        let typed: String = typed.chars().rev().collect();
        // After these, everything comes from one place.
        let start = before.trim_end_matches(|char| is_name(&char));
        let has_groups = !start.ends_with(['.', ':', '>', '<', '"', '/']);
        let Some(document) = self.document.upgrade() else {
            return nothing();
        };
        let document = document.read(cx);
        let (path, is_cpp) = (document.path.clone(), document.language == "cpp");
        let own = self.code.upgrade().filter(|_| has_groups);
        let own = own.map(|code| {
            let code = code.read(cx);
            (code.names_around(&path), code.is_alone(&path))
        });
        let (whole, place) = match &asked.cell {
            Some((sheet, _)) => {
                let whole = Rope::from(sheet.reading.text.as_str());
                let place = whole.position_to_offset(&asked.position);
                (whole, place)
            }
            None => (text.clone(), offset),
        };
        cx.background_executor().spawn(async move {
            let mut items = match answer.get().await? {
                Some(CompletionResponse::Array(items)) => items,
                Some(CompletionResponse::List(list)) => list.items,
                None => Vec::new(),
            };
            if uri.path().as_str().ends_with(".c") {
                leave_out_cpp(&mut items);
            }
            put_in_order(&mut items, &typed);
            for item in &mut items {
                item.label = item.label.trim().to_owned();
                if let Some(cell) = cell {
                    sheets.completion(&uri, cell, item);
                }
            }
            let mut rest = match own {
                Some((own, is_alone)) => {
                    let whole = whole.to_string();
                    if is_alone {
                        own.read_headers(&path, &whole);
                    }
                    let here = own_names::Here {
                        path: &path,
                        text: &whole,
                        is_cpp,
                        offset: place,
                        typed: &typed,
                    };
                    items = own.put_first(items, &here);
                    let count = items.iter().take_while(|item| item.data.is_some()).count();
                    items.split_off(count)
                }
                None => std::mem::take(&mut items),
            };
            snippets::mix(&mut rest, snippets, &typed);
            // Someone who wrote a whole word, such as `else`, means it, although a name
            // like `else_count` stands above it.
            if let Some(same) = rest.first_mut().filter(|item| {
                let name = item.filter_text.as_deref().unwrap_or(&item.label);
                !items.is_empty() && !typed.is_empty() && name.trim() == typed
            }) {
                same.preselect = Some(!items.iter().any(|item| own_names::is(item, &typed)));
            }
            items.append(&mut rest);
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
        if !settings(cx).editor.completion || crate::workbench::macros::is_active(cx) {
            return false;
        }
        let mut typed = new_text.chars();
        // Text that was pasted isn't a question. The rest needs the text before it.
        matches!((typed.next(), typed.next()), (Some(char), None)
            if char.is_alphanumeric() || "_.>:<\"/@\\".contains(char))
    }
}

/// Someone asks with the keyboard. This counts whatever the mouse may show.
struct IsAsked;

impl Global for IsAsked {}

/// Shows beside the cursor what the mouse would show there.
pub fn explain_at_cursor(editor: &Entity<EditorState>, window: &mut Window, cx: &mut App) {
    cx.set_global(IsAsked);
    editor.update(cx, |editor, cx| editor.show_hover(window, cx));
    cx.remove_global::<IsAsked>();
}

fn may_explain(cx: &App) -> bool {
    cx.has_global::<IsAsked>() || settings(cx).editor.hover_info
}

impl HoverProvider for Helper {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        if debug_marks::is_beside_code(cx) && !cx.has_global::<IsAsked>() {
            return Task::ready(Ok(None));
        }
        let hidden = hidden_letters::explained(text, offset, Text::C, cx);
        if hidden.is_some() && may_explain(cx) {
            return Task::ready(Ok(hidden));
        }
        if let Some(comment) = comments::shown(text, offset).filter(|_| may_explain(cx)) {
            return Task::ready(Ok(Some(comment)));
        }
        if let Some(value) = values::explained(text, offset).filter(|_| may_explain(cx)) {
            return Task::ready(Ok(value));
        }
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
        if !may_explain(cx) {
            return Task::ready(Ok(None));
        }
        let Some(asked) = self.at(text, offset, cx) else {
            return Task::ready(Ok(None));
        };
        let cpp = self.is_cpp(cx);
        let answer = asked.server.request::<request::HoverRequest>(HoverParams {
            text_document_position_params: asked.place(),
            work_done_progress_params: Default::default(),
        });
        let (sheets, uri) = (asked.sheets, asked.uri);
        cx.background_executor().spawn(async move {
            let hover = answer.get().await?.map(|mut hover| {
                sheets.hover(&uri, &mut hover);
                short_hover(hover, cpp)
            });
            Ok(hover)
        })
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
    let code = &without_unread_value(code);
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
            && !["### ", "→ ", t("Type: "), t("Passed ")]
                .iter()
                .any(|start| line.starts_with(start))
        {
            comment += line;
            comment.push('\n');
        }
    }
    // Some systems say little about their functions in these headers, others nothing.
    let name = rest.lines().next().and_then(|line| line.split('`').nth(1));
    let from = header.trim_start_matches("provided by ").trim_matches('`');
    let comment = match name.and_then(|name| c_library::explained(name, from)) {
        Some(known) => known.to_owned(),
        None => doxygen::to_markdown(&comment),
    };
    let header = header.replacen("provided by", t("From||a header"), 1);
    [code.trim(), comment.trim(), &header]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Clang writes `<recovery-expr>` for a value that it can't read because of a mistake.
fn without_unread_value(code: &str) -> String {
    let start = code.find("<recovery").and_then(|at| code[..at].rfind(" ="));
    match (start, code.rfind("\n```")) {
        (Some(start), Some(end)) if start < end => format!("{}{}", &code[..start], &code[end..]),
        _ => code.to_owned(),
    }
}

/// Clang starts some corrections with a small letter and others not.
fn with_capital(mut action: CodeAction) -> CodeAction {
    if let Some(first) = action.title.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    action
}

/// Where a name comes from, in the one form that the editor knows.
pub fn definitions(answer: Option<GotoDefinitionResponse>, sheets: &Sheets) -> Vec<LocationLink> {
    let link = |place: Location| LocationLink {
        origin_selection_range: None,
        target_uri: place.uri,
        target_range: place.range,
        target_selection_range: place.range,
    };
    let links = match answer {
        None => Vec::new(),
        Some(GotoDefinitionResponse::Scalar(place)) => vec![link(place)],
        Some(GotoDefinitionResponse::Array(places)) => places.into_iter().map(link).collect(),
        Some(GotoDefinitionResponse::Link(links)) => links,
    };
    let links = links.into_iter();
    links.filter_map(|link| sheets.link(link)).collect()
}

/// What someone wants to know about a name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Definition,
    /// The definition, without going there.
    Here,
    /// The one of its type.
    Type,
    /// The functions that take the place of a virtual one, or the classes of a base.
    Implementations,
}

pub fn ask_origin(asked: &Asked, origin: Origin) -> Answer<Option<GotoDefinitionResponse>> {
    let params = GotoDefinitionParams {
        text_document_position_params: asked.place(),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    };
    let server = &asked.server;
    match origin {
        Origin::Definition | Origin::Here => server.request::<request::GotoDefinition>(params),
        Origin::Type => server.request::<request::GotoTypeDefinition>(params),
        Origin::Implementations => server.request::<request::GotoImplementation>(params),
    }
}

pub fn ask_definition(asked: &Asked) -> Answer<Option<GotoDefinitionResponse>> {
    ask_definition_at(&asked.server, asked.place())
}

fn ask_definition_at(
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
        let Some(asked) = self.at(text, offset, cx) else {
            return Task::ready(Ok(Vec::new()));
        };
        let answer = ask_definition(&asked);
        let sheets = asked.sheets;
        cx.background_executor()
            .spawn(async move { Ok(definitions(answer.get().await?, &sheets)) })
    }
}

impl Helper {
    /// What to do about advice that someone doesn't want to follow.
    fn about_advice(
        &self,
        asked: &Asked,
        problems: &[lsp_types::Diagnostic],
        cx: &App,
    ) -> Vec<CodeActionOrCommand> {
        let Some((code, document)) = self.code.upgrade().zip(self.document.upgrade()) else {
            return Vec::new();
        };
        let (code, document) = (code.read(cx), document.read(cx));
        let Some(open) = code.open.get(&document.path) else {
            return Vec::new();
        };
        let is_old = document.language == "c" && code.is_old_c();
        let mut found: Vec<(&str, u32)> = Vec::new();
        for problem in problems {
            let place = advice::rule(problem).map(|rule| (rule, problem.range.start.line));
            found.extend(place.filter(|place| !found.contains(place)));
        }
        // The menu is narrow, so it only names the rule where it has to.
        let is_alone = found.len() == 1;
        let mut actions = Vec::new();
        for (rule, line) in found {
            let text = open.sent.slice_line(line as usize).to_string();
            let edit = advice::accept(rule, line, &text, is_old).map(|edit| WorkspaceEdit {
                document_changes: Some(DocumentChanges::Edits(vec![TextDocumentEdit {
                    text_document: OptionalVersionedTextDocumentIdentifier {
                        uri: asked.uri.clone(),
                        version: None,
                    },
                    edits: vec![OneOf::Left(edit)],
                }])),
                ..Default::default()
            });
            let accept = edit.map(|edit| CodeAction {
                title: match is_alone {
                    true => t("Accept it on this line").to_owned(),
                    false => t!("Accept {rule} here", rule),
                },
                edit: Some(edit),
                ..Default::default()
            });
            let turn_off = CodeAction {
                title: match is_alone {
                    true => t("Turn it off in the project").to_owned(),
                    false => t!("Turn off {rule}", rule),
                },
                data: Some(rule.into()),
                ..Default::default()
            };
            actions.extend(accept.into_iter().chain([turn_off]));
        }
        let actions = actions.into_iter();
        actions.map(CodeActionOrCommand::CodeAction).collect()
    }
}

/// The menu is as wide as its first line, which would cut longer ones below.
pub fn make_room(actions: &mut [CodeAction]) {
    let width = |action: &CodeAction| action.title.chars().count();
    let widest = actions.iter().map(width).max().unwrap_or(0);
    if let Some(first) = actions.first_mut() {
        let missing = widest - width(first);
        first.title.extend(std::iter::repeat_n('\u{a0}', missing));
    }
}

/// Asks for the changes that clangd can make by itself at this place.
pub fn ask_changes(
    server: &Server,
    uri: Uri,
    range: lsp_types::Range,
) -> Answer<Option<CodeActionResponse>> {
    server.request::<request::CodeActionRequest>(CodeActionParams {
        text_document: TextDocumentIdentifier::new(uri),
        range,
        // clangd counts some of them as corrections, so it is asked for all.
        context: CodeActionContext::default(),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    })
}

/// Our own changes that make sense here. Whether they are possible takes longer to
/// find out, so that comes when someone chooses one.
fn own_changes(
    line: &str,
    range: lsp_types::Range,
    problems: &[lsp_types::Diagnostic],
) -> Vec<CodeAction> {
    let mut found = Vec::new();
    let mut offer = |command: Command, title: String| {
        found.push(CodeAction {
            title,
            data: Some(serde_json::json!({ "command": command.id() })),
            ..Default::default()
        });
    };
    if range.start != range.end {
        for command in [Command::ExtractFunction, Command::ExtractVariable] {
            offer(command, command.label().to_owned());
        }
    }
    let line = line.trim();
    let mut starts = ["struct ", "class ", "typedef struct"].into_iter();
    if starts.any(|start| line.starts_with(start)) && !line.ends_with(';') {
        let command = Command::WriteMembers;
        offer(command, command.label().to_owned());
    }
    let here = |problem: &&lsp_types::Diagnostic| {
        problem.range.start <= range.start && range.start <= problem.range.end
    };
    if let Some(name) = problems
        .iter()
        .filter(here)
        .find_map(known::missing_function)
    {
        offer(
            Command::CreateFunction,
            t!("Create the function “{name}”", name),
        );
    }
    found
}

impl Helper {
    /// Lets clangd make a change that it offered.
    fn carry_out(
        &self,
        command: lsp_types::Command,
        texts: u64,
        cx: &mut App,
    ) -> Task<anyhow::Result<()>> {
        let code = self.code.clone();
        let edit = code.update(cx, |code, cx| {
            let server = code.server.clone()?;
            Some(code.change_of(server, command, cx))
        });
        let Some(edit) = edit.ok().flatten() else {
            return Task::ready(Ok(()));
        };
        cx.spawn(async move |cx| {
            if let Some(edit) = edit.await {
                code.update(cx, |_, cx| {
                    cx.emit(CodeEvent::Change(Box::new(edit), texts));
                })?;
            }
            Ok(())
        })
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
        let Some(asked) = self.at(&text, range.start, cx) else {
            return Task::ready(Ok(Vec::new()));
        };
        let Some(end) = asked.elsewhere(text.offset_to_position(range.end)) else {
            return Task::ready(Ok(Vec::new()));
        };
        let row = text.offset_to_position(range.start).line as usize;
        let line = text.slice_line(row).to_string();
        if let Ok(texts) = self.code.update(cx, |code, _| code.texts) {
            self.corrected.set(texts);
        }
        let cursor = range.start;
        let range = lsp_types::Range::new(asked.position, end);
        let path = self
            .document
            .upgrade()
            .map(|document| document.read(cx).path.clone());
        let code = self.code.upgrade();
        // Corrections belong to a mistake, and people are rarely exactly on it.
        let on_these_lines = |(problem, shown): &(&lsp_types::Diagnostic, &u32)| {
            problem.range.start.line.min(*shown - 1) <= range.end.line
                && problem.range.end.line >= range.start.line
        };
        let diagnostics: Vec<_> = path
            .zip(code)
            .and_then(|(path, code)| {
                let open = code.read(cx).open.get(&path)?;
                let all = open.found.iter().zip(&open.lines);
                let near = all.filter(on_these_lines);
                Some(near.map(|(problem, _)| problem.clone()).collect())
            })
            .unwrap_or_default();
        let more = self.about_advice(&asked, &diagnostics, cx);
        let own = own_changes(&line, range, &diagnostics);
        let whole = diagnostics.iter().fold(range, |range, problem| {
            lsp_types::Range::new(
                range.start.min(problem.range.start),
                range.end.max(problem.range.end),
            )
        });
        let answer = asked
            .server
            .request::<request::CodeActionRequest>(CodeActionParams {
                text_document: TextDocumentIdentifier::new(asked.uri.clone()),
                range: whole,
                context: CodeActionContext {
                    diagnostics,
                    only: Some(vec![CodeActionKind::QUICKFIX]),
                    trigger_kind: None,
                },
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            });
        // In front of the words of a line, clangd finds nothing to change.
        let mut place = range;
        if range.start == range.end {
            let line = text.offset_to_position(cursor).line as usize;
            let line = text.slice_line(line).to_string();
            let spaces = line
                .chars()
                .take_while(|letter| [' ', '\t'].contains(letter));
            place.start.character = place.start.character.max(spaces.count() as u32);
            place.end = place.start;
        }
        let changes = ask_changes(&asked.server, asked.uri.clone(), place);
        let (sheets, cell) = (asked.sheets.clone(), asked.cell());
        cx.background_executor().spawn(async move {
            let actions = answer.get().await?.unwrap_or_default();
            // Without them, the corrections are still useful.
            let changes = changes.get().await.ok().flatten().unwrap_or_default();
            let ready = actions
                .into_iter()
                .chain(more)
                .filter_map(|action| match action {
                    CodeActionOrCommand::CodeAction(action) if action.data.is_some() => {
                        Some(action)
                    }
                    CodeActionOrCommand::CodeAction(mut action) => {
                        action.edit = Some(sheets.edit(action.edit?, cell)?);
                        Some(action)
                    }
                    CodeActionOrCommand::Command(_) => None,
                });
            let mut ready: Vec<_> = ready.map(with_capital).collect();
            ready.extend(own.into_iter().chain(known::offers(changes)));
            make_room(&mut ready);
            Ok(ready)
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
        let own = action.data.as_ref().and_then(|data| data.get("command"));
        if let Some(command) = own.and_then(|id| Command::find(id.as_str()?)) {
            return Task::ready(
                self.code
                    .update(cx, |_, cx| cx.emit(CodeEvent::Do(command))),
            );
        }
        if let Some(command) = action.command {
            return self.carry_out(command, texts, cx);
        }
        if let Some(rule) = action.data.as_ref().and_then(|rule| rule.as_str()) {
            let document = self.document.upgrade();
            let path = document.map(|document| document.read(cx).path.clone());
            let done = self.code.update(cx, |_, cx| {
                if let Some(path) = path {
                    cx.emit(CodeEvent::TurnOff(rule.to_owned(), path));
                }
            });
            return Task::ready(done);
        }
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

    use super::{CompletionItem, is_worth_completing, put_in_order, short_explanation};

    #[test]
    fn leaves_out_a_value_with_a_mistake() {
        let code = "```cpp\n// In main\nBox<int> n = <recovery - expr>{m}\n```";
        assert_eq!(
            super::without_unread_value(code),
            "```cpp\n// In main\nBox<int> n\n```"
        );
        let code = "```cpp\nint n = 3\n```";
        assert_eq!(super::without_unread_value(code), code);
    }

    #[test]
    fn offers_no_cpp_names_in_c() {
        let item = |label: &str| CompletionItem {
            label: label.to_owned(),
            ..Default::default()
        };
        let mut items = vec![item("printf(…)"), item(" std::printf(…)")];
        super::leave_out_cpp(&mut items);
        assert_eq!(items, [item("printf(…)")]);
    }

    #[test]
    fn offers_first_what_starts_like_the_typed_text() {
        let item = |name: &str, order: &str| CompletionItem {
            label: format!(" {name}(int)"),
            filter_text: Some(name.to_owned()),
            sort_text: Some(order.to_owned()),
            ..Default::default()
        };
        let mut items = [
            item("partial_sort", "a"),
            item("Sorter", "c"),
            item("sort", "b"),
        ];
        put_in_order(&mut items, "sor");
        let names = items.map(|item| item.filter_text.unwrap());
        assert_eq!(names, ["sort", "Sorter", "partial_sort"]);
    }

    #[test]
    fn explains_without_repeating() {
        let words = "### instance-method `update`  \n\n---\nprovided by `\"world.hpp\"`  \n\n---\n→ `void`  \nParameters:  \n- `float dt`\n\nMoves every particle.\n- One\n\n---\n```cpp\n// In World\npublic: void update(float dt)\n```";
        assert_eq!(
            short_explanation(words),
            "```cpp\n// In World\npublic: void update(float dt)\n```\n\nMoves every particle.\n- One\n\nFrom `\"world.hpp\"`"
        );
        assert_eq!(short_explanation("### `x`\n\nText"), "### `x`\n\nText");
        // What we say about functions of C comes before the words of the system.
        let words = "### function `puts`  \n\n---\nprovided by `<stdio.h>`  \n\n---\n→ `int`  \nParameters:  \n- `const char *s`\n\nWrite a string.\n\n---\n```cpp\nextern int puts(const char *s)\n```";
        assert_eq!(
            short_explanation(words),
            "```cpp\nextern int puts(const char *s)\n```\n\nWrites a text and a new line to the terminal.\n\nFrom `<stdio.h>`"
        );
    }

    #[test]
    fn completes_names_and_not_numbers() {
        for text in [
            "int ma",
            "  return (int) va",
            "  unsigned in",
            "  int a = b",
            "  struct Bo",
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
            "    int a",
            "for (int i",
            "void f(char *te",
            "  struct Boat b",
            "\tuint8_t re",
            "",
            "12",
            "0xff",
            "1.",
            "a >",
            "a ? b :",
            "a <",
            "\"",
            "a /",
            "..",
            "a ",
        ] {
            assert!(!is_worth_completing(text), "{text}");
        }
    }
}
