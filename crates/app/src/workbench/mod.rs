//! The window: which files are open, which panels show, and how the parts work
//! together. The parts themselves know nothing about each other.

mod advice;
mod apart;
mod archive;
mod assembly;
mod bars;
mod blocks;
mod bookmarks;
mod builder;
mod checks;
mod cmake_libraries;
mod code;
mod code_map;
mod commands;
mod comments;
mod commits;
mod compare;
mod conflicts;
mod copies;
mod coverage;
mod debug;
mod deeper;
mod drawing;
pub(crate) mod export;
mod facts;
mod files;
pub mod finding;
mod git;
mod git_places;
mod github;
mod hierarchy;
mod history;
mod includes;
mod libraries;
mod links;
pub mod macros;
mod members;
mod menus;
mod more_libraries;
mod moving;
mod new_code;
mod new_input;
mod new_project;
mod new_test;
mod notebook;
mod numbers;
mod outline;
mod own_libraries;
mod page;
mod parcel;
mod parts;
mod printing;
mod problems;
mod profiler;
mod programs;
mod refactoring;
mod rerun;
mod run;
mod second_view;
mod selecting;
mod signature;
mod snippets;
mod speed;
mod sync;
mod tabs;
pub use tabs::editor_menu;
pub mod tasks;
mod testing;
mod todos;
mod together;
mod together_bars;
mod topics;
mod tour;
mod trying;
mod type_layout;
mod updates;
mod uses;
mod vim;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use clover_cells::file::is_notebook;
use clover_github::links::is_for_app;
use clover_settings::commands::Command;
use clover_words::t;
use clover_workspace::watch::Watch;
use gpui_kit::base::apply_system_reduce_motion;
use gpui_kit::component::input;
use gpui_kit::component::{ActiveTheme, RevealFocused};
use gpui_kit::{prelude::*, *};

use crate::assembly_page::AssemblyPage;
use crate::blocks::BlocksPage;
use crate::bookmarks::Bookmarks;
use crate::builder::Builder;
use crate::change_marks::ChangeMarks;
use crate::code::Code;
use crate::code_map::CodeMap;
use crate::commits::Commits;
use crate::comparison::Comparison;
use crate::coverage::Covered;
use crate::debug_console::DebugConsole;
use crate::debug_marks;
use crate::debug_panel::DebugPanel;
use crate::debugger::Debugger;
use crate::debugger::machine_view::MachineView;
use crate::debugger::memory_view::MemoryView;
use crate::document::Document;
use crate::drawing_page::DrawingPage;
use crate::explorer::{Explorer, ExplorerEvent};
use crate::folders_page::FoldersPage;
use crate::git::Git;
use crate::git_panel::GitPanel;
use crate::github::GitHub;
use crate::github_panel::GitHubPanel;
use crate::hierarchy::Hierarchy;
use crate::hints::Hints;
use crate::history_panel::HistoryPanel;
use crate::libraries::{Arrived, Libraries, Moved, OwnChanged};
use crate::library_about::LibraryAbout;
use crate::library_page::LibraryPage;
use crate::line_authors::LineAuthors;
use crate::look::{Look, c, look, u, zoom};
use crate::merge_page::MergePage;
use crate::movement::{come_down, fade_in, fade_out, share};
use crate::notebook::{cell_of, file_of};
use crate::outline::Outline as OutlinePanel;
use crate::pages::Shown;
use crate::palette::{Mode, Palette, PaletteEvent};
use crate::places;
use crate::preferences::{Do, Preferences};
use crate::profiler::Measured;
use crate::search_panel::{SearchEvent, SearchPanel};
use crate::session::{Session, Side};
use crate::settings_view::SettingsView;
use crate::sides::{Sides, is_right_to_left};
use crate::speed_panel::SpeedPanel;
use crate::spoken::announced;
use crate::start_page::{StartEvent, StartPage};
use crate::sticky::Sticky;
use crate::sync::Sync;
use crate::terminal_view::TerminalView;
use crate::test_signs::TestSigns;
use crate::tests_panel::TestsPanel;
use crate::todo_panel::TodoPanel;
use crate::together::{Here, Together, is_visit};
use crate::topics::Topics;
use crate::topics::page::TopicPage;
use crate::tour::{Spot, mark};
use crate::try_panel::TryPanel;
use crate::type_layout::TypeLayout;
use crate::vim::VimKeys;
use crate::walk::Walk;
use crate::widgets::{column, in_language, row};
use clover_cells::plan::Which;

pub use menus::show_system_menus;
use parts::Part;
use run::Runner;

/// Opens a file from a part that doesn't know the window.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = clover, no_json, no_register)]
pub struct OpenPath(pub PathBuf);

/// Changes by other programs are collected for this long.
const SETTLE: Duration = Duration::from_millis(250);
/// More files than this are not a project but a whole disk.
pub const MOST_FILES: usize = 200_000;

#[derive(Clone)]
pub enum Tab {
    Document(Entity<Document>),
    Comparison(Entity<Comparison>),
    Folders(Entity<FoldersPage>),
    Commits(Entity<Commits>),
    Settings(Entity<SettingsView>),
    Libraries(Entity<LibraryPage>),
    Library(Entity<LibraryAbout>),
    Topics(Entity<Topics>),
    Topic(Entity<TopicPage>),
    Assembly(Entity<AssemblyPage>),
    CodeMap(Entity<CodeMap>),
    Blocks(Entity<BlocksPage>),
    Drawing(Entity<DrawingPage>),
    Merge(Entity<MergePage>),
}

impl Tab {
    fn id(&self) -> EntityId {
        match self {
            Self::Document(it) => it.entity_id(),
            Self::Comparison(it) => it.entity_id(),
            Self::Folders(it) => it.entity_id(),
            Self::Commits(it) => it.entity_id(),
            Self::Settings(it) => it.entity_id(),
            Self::Libraries(it) => it.entity_id(),
            Self::Library(it) => it.entity_id(),
            Self::Topics(it) => it.entity_id(),
            Self::Topic(it) => it.entity_id(),
            Self::Assembly(it) => it.entity_id(),
            Self::CodeMap(it) => it.entity_id(),
            Self::Blocks(it) => it.entity_id(),
            Self::Drawing(it) => it.entity_id(),
            Self::Merge(it) => it.entity_id(),
        }
    }

    fn document(&self) -> Option<&Entity<Document>> {
        match self {
            Self::Document(document) => Some(document),
            Self::Comparison(_)
            | Self::Folders(_)
            | Self::Commits(_)
            | Self::Settings(_)
            | Self::Libraries(_)
            | Self::Library(_)
            | Self::Topics(_)
            | Self::Assembly(_)
            | Self::CodeMap(_)
            | Self::Blocks(_)
            | Self::Drawing(_)
            | Self::Merge(_)
            | Self::Topic(_) => None,
        }
    }
}

/// A group of tabs. There are two when files are side by side.
#[derive(Default)]
pub struct Pane {
    tabs: Vec<Tab>,
    active: usize,
    scroll: ScrollHandle,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Panel {
    Terminal,
    Problems,
    /// Where a name is used.
    Uses,
    /// The lines that someone wants to find again.
    Bookmarks,
    /// Who calls it, or what a type or file comes from.
    Hierarchy,
    /// How a structure or class lies in the memory.
    TypeLayout,
    /// What the debugger says.
    Console,
    /// The bytes of the program that stopped.
    Memory,
    /// Its instructions.
    Machine,
    /// Which lines a program reached.
    Coverage,
    /// Where it spent its time.
    Profiler,
    /// How long it takes.
    Speed,
}

/// Where the cursor was, for going back.
#[derive(Clone, PartialEq)]
struct Place {
    path: PathBuf,
    line: u32,
    column: u32,
}

pub struct Workbench {
    focus: FocusHandle,
    parts: parts::Parts,
    has_together_bars: bool,
    session: Session,
    folder: Option<PathBuf>,
    /// Every file of the folder.
    files: Arc<Vec<PathBuf>>,
    /// How often the files of a folder were looked for.
    files_asked: u64,
    /// Which of these answers `files` has, 0 before the first for this folder.
    files_read: u64,
    panes: Vec<Pane>,
    pane: usize,
    side: Option<Side>,
    panel: Option<Panel>,
    focus_mode: bool,
    rerun: rerun::Rerun,
    explorer: Entity<Explorer>,
    search: Entity<SearchPanel>,
    try_panel: Entity<TryPanel>,
    trying: Option<trying::Trying>,
    is_searching: bool,
    outline: Entity<OutlinePanel>,
    outlined: outline::Outlined,
    todo_panel: Entity<TodoPanel>,
    todos: todos::Todos,
    deeper: deeper::Deeper,
    grown: selecting::Grown,
    mapped: code_map::Mapped,
    assembly: assembly::Shown,
    shown_as_blocks: Option<blocks::Shown>,
    history: Entity<HistoryPanel>,
    tests: Entity<TestsPanel>,
    testing: testing::Testing,
    start_page: Entity<StartPage>,
    settings_view: Entity<SettingsView>,
    libraries: Entity<Libraries>,
    library_page: Entity<LibraryPage>,
    /// Files with a library that is still on its way.
    waiting: Vec<PathBuf>,
    /// The file that someone worked in last, also while a page is in front.
    last_document: Option<WeakEntity<Document>>,
    /// What is still seen while its place closes.
    last_side: Side,
    last_panel: Panel,
    /// Which button of the left bar had the line last.
    last_mark: std::cell::Cell<Option<usize>>,
    /// What was closed and still fades.
    leaving: Vec<AnyView>,
    palette: Option<(Entity<Palette>, Subscription)>,
    guided: Option<tour::Guided>,
    terminals: Vec<Entity<TerminalView>>,
    terminal: usize,
    terminal_place: apart::Place,
    /// The main window itself.
    window: AnyWindowHandle,
    runner: Runner,
    builder: Entity<Builder>,
    code: Entity<Code>,
    hints: Entity<Hints>,
    vim: Entity<VimKeys>,
    debugger: Entity<Debugger>,
    debug_panel: Entity<DebugPanel>,
    debug_console: Entity<DebugConsole>,
    memory: Entity<MemoryView>,
    machine: Entity<MachineView>,
    /// Which of these two someone opened.
    below_code: HashSet<Panel>,
    debugged: Option<debug::Debugged>,
    covered: Entity<Covered>,
    speed: speed::Measuring,
    speeds: Entity<SpeedPanel>,
    recorded: coverage::Recorded,
    measured: Entity<Measured>,
    /// What to read once the program in this terminal or notebook has ended.
    measuring: Option<(EntityId, profiler::Measuring)>,
    checking: Option<(EntityId, checks::Checking)>,
    /// The cells that ran last, if that was the last thing that ran.
    last_task: Option<tasks::Which>,
    last_cells: Option<(WeakEntity<Document>, Which)>,
    /// To debug them once more when their program has ended.
    debugs_again: bool,
    git: Entity<Git>,
    git_panel: Entity<GitPanel>,
    /// Someone wanted to see the conflicts of a pull, whose files are not known yet.
    shows_next_conflict: bool,
    github: Entity<GitHub>,
    github_panel: Entity<GitHubPanel>,
    sync: Entity<Sync>,
    together: Entity<Together>,
    /// How its files relate to those on this disk.
    shared: Here,
    /// Pages of pull requests and issues that are open or have words nobody sent.
    topic_pages: Vec<Entity<TopicPage>>,
    /// Editors that show breakpoints.
    marked: HashSet<EntityId>,
    /// What changed since the last commit, for each open document.
    changes: HashMap<EntityId, Entity<ChangeMarks>>,
    /// The documents that only show a file a second time.
    second_views: HashSet<EntityId>,
    /// What was copied in an editor, the last first.
    copies: Vec<String>,
    /// The files whose tabs stay when others are closed.
    pinned: BTreeSet<PathBuf>,
    test_signs: HashMap<EntityId, Entity<TestSigns>>,
    sticky: HashMap<EntityId, Entity<Sticky>>,
    authors: HashMap<EntityId, Entity<LineAuthors>>,
    uses: Option<uses::Uses>,
    uses_walk: Walk,
    /// So many problems the panel shows.
    most_problems: usize,
    hierarchy: Entity<Hierarchy>,
    type_layout: Entity<TypeLayout>,
    asking_layout: Option<Task<()>>,
    bookmarks: Entity<Bookmarks>,
    closed: Vec<PathBuf>,
    back: Vec<Place>,
    forward: Vec<Place>,
    watch: Option<Watch>,
    watching: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Workbench {
    pub fn new(problems: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let git = cx.new(Git::new);
        let git_panel = cx.new(|cx| GitPanel::new(git.clone(), window, cx));
        let explorer = cx.new(|cx| Explorer::new(git.clone(), cx));
        let search = cx.new(|cx| SearchPanel::new(window, cx));
        let try_panel = Self::try_panel(window, cx);
        let hierarchy = cx.new(|_| Hierarchy::default());
        let type_layout = cx.new(|_| TypeLayout::default());
        let outline = cx.new(|cx| OutlinePanel::new(window, cx));
        let todo_panel = cx.new(|cx| TodoPanel::new(window, cx));
        let history = cx.new(|_| HistoryPanel::default());
        let tests = cx.new(|_| TestsPanel::default());
        let start_page = cx.new(StartPage::new);
        let libraries = cx.new(Libraries::new);
        let settings_view = cx.new(|cx| SettingsView::new(libraries.clone(), window, cx));
        let library_page = cx.new(|cx| LibraryPage::new(libraries.clone(), window, cx));
        let session = Session::load(&Self::session_path());
        let (account, copies) = (session.github.clone(), session.copies.clone());
        let github = cx.new(|cx| GitHub::new(git.clone(), account, copies, cx));
        let sync = cx.new(|cx| Sync::new(github.clone(), cx));
        let together = cx.new(|_| Together::default());
        let github_panel =
            cx.new(|cx| GitHubPanel::new(github.clone(), git.clone(), sync.clone(), window, cx));
        let debugger = cx.new(|_| {
            Debugger::new(
                session.breakpoints.clone(),
                session.stop_functions.clone(),
                session.watches.clone(),
                session.stops_at_exceptions,
            )
        });
        debug_marks::share(&debugger, cx);
        let bookmarks = cx.new(|_| Bookmarks::new(session.bookmarks.clone()));
        let debug_panel = cx.new(|cx| DebugPanel::new(debugger.clone(), window, cx));
        let debug_console = cx.new(|cx| DebugConsole::new(debugger.clone(), window, cx));
        let memory = cx.new(|cx| MemoryView::new(debugger.clone(), window, cx));
        let machine = cx.new(|cx| MachineView::new(debugger.clone(), cx));
        let covered = cx.new(|_| Covered::default());
        let speeds = cx.new(|_| SpeedPanel::default());
        crate::coverage::share(&covered, cx);
        let measured = cx.new(|_| Measured::default());
        crate::profiler::share(&measured, cx);
        let builder = cx.new(|_| Builder::new());
        let code = cx.new(|_| Code::new(debugger.clone()));
        let hints = cx.new(|_| Hints::new(code.clone()));
        let vim = VimKeys::new(cx);
        let subscriptions = vec![
            cx.on_focus_lost(window, Self::keep_keyboard),
            // Only what has the keyboard then knows this action.
            cx.observe_keystrokes(|_, event, window, cx| {
                if event.keystroke.key == "tab" {
                    window.dispatch_action(Box::new(RevealFocused), cx);
                }
            }),
            cx.on_app_quit(|this, cx| {
                this.code.update(cx, |code, _| code.end());
                async {}
            }),
            macros::listen(cx),
            snippets::listen(cx),
            vim::listen(cx),
            cx.observe(&vim, |_, _, cx| cx.notify()),
            cx.subscribe_in(&vim, window, Self::on_composed),
            cx.subscribe_in(&debugger, window, Self::on_debugger),
            cx.observe(&debugger, |_, _, cx| cx.notify()),
            cx.subscribe_in(&debug_panel, window, Self::on_debug_panel),
            cx.subscribe_in(&covered, window, Self::on_covered),
            cx.observe(&covered, |_, _, cx| cx.notify()),
            cx.observe(&speeds, |_, _, cx| cx.notify()),
            cx.subscribe_in(&measured, window, Self::on_measured),
            cx.observe(&measured, |_, _, cx| cx.notify()),
            cx.subscribe_in(&git, window, Self::on_git),
            cx.observe(&git, |_, _, cx| cx.notify()),
            cx.subscribe_in(&git_panel, window, Self::on_git_panel),
            cx.subscribe_in(&github, window, Self::on_github),
            cx.observe(&github, |_, _, cx| cx.notify()),
            cx.subscribe_in(&github_panel, window, Self::on_github_panel),
            cx.subscribe_in(&sync, window, Self::on_sync),
            cx.observe(&together, |_, _, cx| cx.notify()),
            cx.subscribe_in(&builder, window, Self::on_builder),
            cx.observe(&builder, |_, _, cx| cx.notify()),
            cx.subscribe_in(&code, window, Self::on_code),
            cx.observe(&code, |_, _, cx| cx.notify()),
            cx.subscribe_in(&explorer, window, Self::on_explorer),
            cx.subscribe_in(&search, window, Self::on_search),
            cx.subscribe_in(&history, window, Self::on_history),
            cx.subscribe_in(&tests, window, Self::on_tests),
            cx.subscribe_in(&hierarchy, window, Self::on_hierarchy),
            cx.subscribe_in(&type_layout, window, Self::on_type_layout),
            cx.subscribe_in(&bookmarks, window, Self::on_bookmarks),
            cx.observe(&bookmarks, |_, _, cx| cx.notify()),
            cx.subscribe_in(&outline, window, Self::on_outline),
            cx.subscribe_in(&todo_panel, window, Self::on_todos),
            cx.observe_self(|this, cx| {
                this.follow_tests(cx);
                this.follow_history(cx);
                this.follow_outline(cx);
                this.follow_todos(cx);
                this.follow_code_map(cx);
                this.follow_assembly(cx);
                this.follow_drawing(cx);
                this.mark_blocks(cx);
                this.follow_libraries(cx);
                if let Some(document) = this.active_document() {
                    this.last_document = Some(document.downgrade());
                }
                this.follow_git(cx);
            }),
            cx.subscribe_in(&library_page, window, Self::on_library_page),
            cx.observe(&libraries, |this, _, cx| {
                this.notice_waiting(cx);
                cx.notify();
            }),
            cx.subscribe(&libraries, |this, _, _: &OwnChanged, cx| {
                this.set_up_code(cx)
            }),
            cx.subscribe(&libraries, |this, _, _: &Arrived, cx| this.set_up_code(cx)),
            cx.subscribe(&libraries, |this, _, _: &Moved, cx| {
                this.set_up_code(cx);
                this.builder
                    .update(cx, |builder, cx| builder.read_again(cx));
                this.git.update(cx, |git, cx| git.moved(cx));
            }),
            cx.subscribe_in(&start_page, window, Self::on_start_page),
            cx.observe_global_in::<Look>(window, |this, _, cx| {
                this.code.update(cx, |code, cx| code.show_again(cx));
            }),
            cx.observe_global_in::<Preferences>(window, |this, window, cx| {
                this.code.update(cx, |code, cx| code.show_again(cx));
                for document in this.views() {
                    document.update(cx, |document, cx| document.apply_settings(window, cx));
                    let path = document.read(cx).path.clone();
                    this.mark_problems(&path, cx);
                }
                this.follow_own_compilers(cx);
                this.set_up_code(cx);
                this.follow_all_changes(window, cx);
                if cx.global::<Preferences>().unsaved.is_some() {
                    let unsaved = cx.global_mut::<Preferences>().unsaved.take();
                    if let Some(error) = unsaved {
                        let advice = t("They are used until you close the app.");
                        crate::ask::failed(
                            t!(
                                "Your settings can't be saved: {error}. {advice}",
                                error,
                                advice
                            ),
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            }),
            cx.observe_window_appearance(window, |_, _, cx| {
                // Applying changes a global, which this window observes.
                cx.defer(crate::preferences::apply);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    // Someone may come back from the settings of the system.
                    apply_system_reduce_motion(cx);
                    this.refresh_documents(window, cx);
                    this.git.update(cx, |git, cx| git.refresh(cx));
                    this.ask_server_on_return(cx);
                    this.sync.update(cx, Sync::now);
                }
            }),
        ];
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = this.update(cx, |this, cx| this.before_closing(cx));
            true
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            focus,
            parts: parts::Parts::new(cx),
            has_together_bars: false,
            session,
            folder: None,
            files: Arc::default(),
            files_asked: 0,
            files_read: 0,
            panes: vec![Pane::default()],
            pane: 0,
            side: Some(Side::Files),
            panel: None,
            focus_mode: false,
            rerun: rerun::Rerun::default(),
            explorer,
            search,
            try_panel,
            trying: None,
            is_searching: false,
            outline,
            todo_panel,
            todos: Default::default(),
            deeper: Default::default(),
            grown: Default::default(),
            mapped: Default::default(),
            assembly: Default::default(),
            shown_as_blocks: None,
            hierarchy,
            type_layout,
            asking_layout: None,
            bookmarks,
            outlined: Default::default(),
            history,
            tests,
            testing: testing::Testing::default(),
            start_page,
            settings_view,
            libraries,
            library_page,
            waiting: Vec::new(),
            last_document: None,
            last_side: Side::default(),
            last_panel: Panel::Terminal,
            last_mark: std::cell::Cell::default(),
            leaving: Vec::new(),
            palette: None,
            guided: None,
            terminals: Vec::new(),
            terminal: 0,
            terminal_place: apart::Place::default(),
            window: window.window_handle(),
            runner: Runner::new(),
            builder,
            code,
            hints,
            vim,
            debugger,
            debug_panel,
            debug_console,
            memory,
            machine,
            below_code: HashSet::new(),
            debugged: None,
            covered,
            speed: speed::Measuring::default(),
            speeds,
            recorded: coverage::Recorded::default(),
            measured,
            measuring: None,
            checking: None,
            last_task: None,
            last_cells: None,
            debugs_again: false,
            git,
            git_panel,
            shows_next_conflict: false,
            github,
            github_panel,
            sync,
            together,
            shared: Here::default(),
            topic_pages: Vec::new(),
            marked: HashSet::new(),
            changes: HashMap::new(),
            second_views: HashSet::new(),
            copies: Vec::new(),
            pinned: BTreeSet::new(),
            test_signs: HashMap::new(),
            sticky: HashMap::new(),
            authors: HashMap::new(),
            uses: None,
            uses_walk: Walk::default(),
            most_problems: problems::SHOWN,
            closed: Vec::new(),
            back: Vec::new(),
            forward: Vec::new(),
            watch: None,
            watching: None,
            _subscriptions: subscriptions,
        };
        this.find_compilers(cx);
        this.restore(window, cx);
        this.look_for_updates(window, cx);
        together::clean_visits(cx);
        this.ask_server_again(window, cx);
        for problem in problems {
            let message = t!("Your settings file: {problem}", problem);
            // Messages need the window to be complete.
            window.defer(cx, |window, cx| crate::ask::failed(message, window, cx));
        }
        this
    }

    fn session_path() -> PathBuf {
        places::data().join("session.json")
    }

    fn save_session(&mut self, cx: &App) {
        let key = self.folder.clone().unwrap_or_default();
        let active = self
            .active_document()
            .map(|document| document.read(cx).path.clone());
        let named = |document: &Entity<Document>| {
            let document = document.read(cx);
            (!document.untitled).then(|| document.path.clone())
        };
        let files = self.documents();
        let files = files.iter().filter_map(named);
        let in_pane = |pane: usize| -> Vec<PathBuf> {
            let tabs = self.panes.get(pane).into_iter().flat_map(|pane| &pane.tabs);
            tabs.filter_map(Tab::document).filter_map(named).collect()
        };
        let (first, beside) = (in_pane(0), in_pane(1));
        let other = self.panes.get(1 - self.pane);
        let other = other.and_then(|pane| pane.tabs.get(pane.active)?.document());
        let is_map = |tab: &Tab| matches!(tab, Tab::CodeMap(_));
        let open = crate::session::OpenTabs {
            is_map_beside: self
                .panes
                .get(1)
                .is_some_and(|pane| pane.tabs.iter().any(is_map)),
            code_map: self
                .code_map()
                .is_some()
                .then(|| self.active_tab().is_some_and(is_map)),
            files: files.collect(),
            active,
            twice: first
                .into_iter()
                .filter(|path| beside.contains(path))
                .collect(),
            beside,
            other: other.and_then(named),
            pinned: self.pinned.iter().cloned().collect(),
            shows_assembly: self.is_assembly_seen(),
        };
        if !is_visit(&key) {
            self.session.tabs.insert(key, open);
        }
        // The tour opens and closes it by itself.
        if self.guided.is_none() {
            self.session.is_side_closed = self.side.is_none();
            self.session.side = self.side.unwrap_or(self.session.side);
        }
        if let Err(error) = self.session.save(&Self::session_path()) {
            eprintln!("The open files can't be remembered: {error}");
        }
    }

    /// Nothing is asked here: unsaved text comes back with the next start.
    pub fn before_closing(&mut self, cx: &mut Context<Self>) {
        for document in self.documents() {
            document.read(cx).keep_now(cx);
        }
        self.save_session(cx);
        for terminal in &self.terminals {
            terminal.read(cx).stop();
        }
        self.runner.stop();
        self.stop_tests(cx);
        self.builder.update(cx, |builder, _| builder.stop());
        self.debugger.update(cx, |debugger, cx| debugger.stop(cx));
        self.dock_terminals(cx);
        self.leave_before_closing(cx);
    }

    /// Every open file once.
    fn documents(&self) -> Vec<Entity<Document>> {
        let mut documents = self.views();
        documents.retain(|document| !self.second_views.contains(&document.entity_id()));
        documents
    }

    /// The same with those that show a file a second time.
    fn views(&self) -> Vec<Entity<Document>> {
        let tabs = self.panes.iter().flat_map(|pane| &pane.tabs);
        tabs.filter_map(|tab| tab.document().cloned()).collect()
    }

    fn active_tab(&self) -> Option<&Tab> {
        let pane = &self.panes[self.pane];
        pane.tabs.get(pane.active)
    }

    fn active_document(&self) -> Option<Entity<Document>> {
        self.active_tab()?.document().cloned()
    }

    /// Gives the keyboard to the open file, or to the window without one.
    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.active_document();
        let notebook = document
            .as_ref()
            .and_then(|document| document.read(cx).notebook().cloned());
        let page = document.as_ref().and_then(|document| {
            let document = document.read(cx);
            let is_alone = document.shown().hides_text();
            document.page().filter(|_| is_alone).cloned()
        });
        if let (Some(notebook), None) = (notebook, &page) {
            return notebook.update(cx, |notebook, cx| notebook.focus(window, cx));
        }
        let editor = document.and_then(|document| document.read(cx).editor().cloned());
        if let Some(Tab::Commits(commits)) = self.active_tab() {
            return window.focus(&commits.focus_handle(cx), cx);
        }
        if let Some(Tab::Folders(page)) = self.active_tab() {
            return window.focus(&page.focus_handle(cx), cx);
        }
        if let Some(Tab::Topics(topics)) = self.active_tab() {
            return window.focus(&topics.focus_handle(cx), cx);
        }
        if let Some(Tab::CodeMap(map)) = self.active_tab() {
            return window.focus(&map.focus_handle(cx), cx);
        }
        if let Some(Tab::Drawing(page)) = self.active_tab() {
            return window.focus(&page.focus_handle(cx), cx);
        }
        if let Some(Tab::Merge(page)) = self.active_tab() {
            return window.focus(&page.focus_handle(cx), cx);
        }
        if let Some(Tab::Blocks(page)) = self.active_tab() {
            return window.focus(&page.focus_handle(cx), cx);
        }
        match editor {
            _ if let Some(page) = page => window.focus(&page.focus_handle(cx), cx),
            Some(editor) => editor.update(cx, |editor, cx| editor.focus(window, cx)),
            None => window.focus(self.parts.of(parts::Part::Code), cx),
        }
    }

    /// Paths as people read them, from the open folder.
    /// Such as "src/list.c:12". A file outside the open folder is mostly a header
    /// of the compiler, whose long path says less than its name.
    fn problem_place(&self, path: &Path, line: u32) -> String {
        if let (Some(notebook), Some(cell)) = (path.parent(), path.file_name())
            && is_notebook(notebook)
        {
            let name = self.short_path(notebook);
            return notebook::place_in_cell(&name, cell, line);
        }
        let is_inside = self
            .folder
            .as_ref()
            .is_some_and(|root| path.starts_with(root));
        let shown = match (path.parent().and_then(Path::file_name), path.file_name()) {
            (Some(folder), Some(name)) if !is_inside => Path::new(folder).join(name),
            _ => path.to_owned(),
        };
        format!("{}:{line}", self.short_path(&shown))
    }

    fn short_path(&self, path: &Path) -> String {
        let root = self.folder.as_deref().unwrap_or(Path::new(""));
        let path = path.strip_prefix(root).unwrap_or(path);
        path.to_string_lossy().replace('\\', "/")
    }

    /// Lets something fade that was closed.
    fn let_go(&mut self, view: AnyView, cx: &mut Context<Self>) {
        let time = cx.theme().motion.duration_fast;
        if cx.reduce_motion() || time.is_zero() {
            return;
        }
        let id = view.entity_id();
        self.leaving.push(view);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            let _ = this.update(cx, |this, cx| {
                this.leaving.retain(|view| view.entity_id() != id);
                cx.notify();
            });
        })
        .detach();
    }

    fn open_palette(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let recent = self.session.recent_files.iter();
        let recent: Vec<_> = recent.filter(|path| self.files.contains(path)).collect();
        let others = self.files.iter().filter(|path| !recent.contains(path));
        let mut named: Vec<_> = recent.iter().copied().chain(others).cloned().collect();
        if let Mode::Compare(file) = &mode {
            // Open files can be from other folders, or not saved yet.
            let open = self.documents().into_iter();
            let open = open.map(|document| document.read(cx).path.clone());
            let elsewhere: Vec<_> = open.filter(|path| !named.contains(path)).collect();
            named.splice(0..0, elsewhere);
            named.retain(|path| path != file);
        }
        // The last search may have given the keyboard back to a cell a moment ago.
        let notebook = self
            .active_document()
            .and_then(|document| document.read(cx).notebook().cloned());
        if let Some(notebook) = notebook {
            notebook.update(cx, |notebook, _| notebook.leave_focus());
        }
        let named = named.into_iter().map(|path| {
            let name = self.short_path(&path);
            (path, name)
        });
        let files = Arc::new(named.collect());
        let finder = self.finder(cx);
        let facts = self.facts(cx);
        let commands = Command::ALL.iter().copied();
        let commands = commands.filter(|&command| facts.allows(command)).collect();
        let settings = match mode {
            Mode::Everything => self.settings_view.read(cx).all(cx),
            _ => Vec::new(),
        };
        let palette =
            cx.new(|cx| Palette::new(mode, files, commands, settings, finder, window, cx));
        let events = cx.subscribe_in(&palette, window, |this, _, event, window, cx| {
            // The event may open another search, so this one goes first.
            if let Some((palette, _)) = this.palette.take() {
                this.let_go(palette.into(), cx);
            }
            this.focus_editor(window, cx);
            cx.notify();
            match event {
                PaletteEvent::Close => {}
                PaletteEvent::Run(command) => this.run_command(*command, window, cx),
                PaletteEvent::Open(path) => {
                    this.open_file(path, window, cx);
                }
                PaletteEvent::Compare(file, other) => {
                    this.compare_files(file, other, window, cx);
                }
                PaletteEvent::CompareElsewhere(file) => {
                    this.compare_elsewhere(file.clone(), window, cx);
                }
                PaletteEvent::Insert(snippet, is_around) => {
                    this.use_snippet(snippet, *is_around, window, cx);
                }
                PaletteEvent::Task(which, is_change) => {
                    this.use_task(which, *is_change, window, cx);
                }
                PaletteEvent::BringBack(gone) => this.bring_back(gone, window, cx),
                PaletteEvent::Join(program) => this.join_program(program, window, cx),
                PaletteEvent::Library(library) => this.open_library(library, window, cx),
                PaletteEvent::Setting(setting) => {
                    let view = this.settings_view.clone();
                    view.update(cx, |view, cx| view.reveal(setting, cx));
                    this.show_settings(window, cx);
                }
                PaletteEvent::Paste(words) => this.paste(words.clone(), window, cx),
                PaletteEvent::Show(path, place) => this.show_symbol(path, *place, window, cx),
                PaletteEvent::GoTo(line, column) => {
                    if let Some(document) = this.active_document() {
                        this.remember_place(cx);
                        document.update(cx, |document, cx| {
                            document.go_to(*line, *column, window, cx);
                        });
                    }
                }
            }
        });
        self.leave_out_of_macro(cx);
        self.palette = Some((palette, events));
        cx.notify();
    }

    fn on_explorer(
        &mut self,
        _: &Entity<Explorer>,
        event: &ExplorerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ExplorerEvent::Open(path) => {
                self.open_file(path, window, cx);
            }
            ExplorerEvent::Look(path) => {
                self.open_file(path, window, cx);
                window.focus(&self.explorer.focus_handle(cx), cx);
            }
            ExplorerEvent::NewCode(folder) => self.new_code(Some(folder.clone()), window, cx),
            ExplorerEvent::Compare(path) if path.is_dir() => {
                self.choose_other_folder(path.clone(), window, cx);
            }
            ExplorerEvent::Compare(path) => self.choose_other(path.clone(), window, cx),
            ExplorerEvent::CompareBoth(one, other) if one.is_dir() => {
                self.compare_folders(one, other, window, cx);
            }
            ExplorerEvent::CompareBoth(one, other) => self.compare_files(one, other, window, cx),
            ExplorerEvent::Link(path) => self.copy_link(path.clone(), window, cx),
            ExplorerEvent::Unpack(path) => self.open_zip(path, window, cx),
            ExplorerEvent::BringBack => self.choose_deleted(window, cx),
            ExplorerEvent::Moved { from, to } => self.moved(from, to, window, cx),
            ExplorerEvent::Deleted(path) => self.deleted(path, window, cx),
        }
    }

    /// The files of the project and those that are open, and the texts of the open ones.
    fn files_and_texts(&self, cx: &App) -> (Vec<PathBuf>, HashMap<PathBuf, String>) {
        let open = self.open_texts(cx);
        let mut files = self.files.to_vec();
        let others: BTreeSet<_> = open.keys().map(|path| file_of(path)).collect();
        let others = others
            .into_iter()
            .filter(|path| !files.iter().any(|it| it == path));
        let others: Vec<_> = others.map(Path::to_path_buf).collect();
        files.extend(others);
        (files, open)
    }

    /// Selects a part of a file or of a cell.
    fn open_range(
        &mut self,
        path: &Path,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remember_place(cx);
        if let Some((notebook, cell)) = cell_of(path) {
            let document = self.open_file(notebook, window, cx);
            if let Some(document) = &document {
                document.update(cx, |document, cx| document.show_text(cx));
            }
            let view = document.and_then(|document| document.read(cx).notebook().cloned());
            if let Some(view) = view {
                view.update(cx, |view, cx| view.select(cell, range, window, cx));
            }
            return;
        }
        if let Some(document) = self.open_file(path, window, cx)
            && let Some(editor) = document.read(cx).editor().cloned()
        {
            document.update(cx, |document, cx| document.show_text(cx));
            editor.update(cx, |editor, cx| {
                let text = editor.text().clone();
                let start = range.start.min(text.len());
                let end = range.end.min(text.len());
                editor.set_selected_range(start..end, cx);
            });
        }
    }

    /// Moves the code when the search panel lies over what it found. A file that was just
    /// opened has no place on the screen before it is drawn, so this looks a few times.
    fn uncover_found(
        &mut self,
        waits: usize,
        tries: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.on_next_frame(window, move |this, window, cx| {
            if waits > 0 {
                return this.uncover_found(waits - 1, tries, window, cx);
            }
            let document = this.active_document();
            let view = document.as_ref();
            if let Some(view) = view.and_then(|it| it.read(cx).notebook().cloned()) {
                let place = view.read(cx).place_of_selection(cx);
                let panel = this.search.read(cx);
                if let Some(way) = place.and_then(|(found, cells)| panel.way_out(found, cells)) {
                    view.update(cx, |view, cx| view.move_down(way, cx));
                }
                return;
            }
            let editor = document.and_then(|document| document.read(cx).editor().cloned());
            let Some(editor) = editor else {
                return;
            };
            let state = editor.read(cx);
            let found = state.range_to_bounds(&state.selected_range());
            let code = state.input_bounds();
            let Some(found) = found.filter(|found| code.intersects(found)) else {
                if tries > 0 {
                    this.uncover_found(0, tries - 1, window, cx);
                }
                return;
            };
            if let Some(way) = this.search.read(cx).way_out(found, code) {
                editor.update(cx, |editor, cx| {
                    let top = editor.scroll_y_f64() + f64::from(f32::from(way));
                    editor.set_scroll_y_f64(top.min(0.), cx);
                });
            }
        });
        cx.notify();
    }

    fn on_search(
        &mut self,
        search: &Entity<SearchPanel>,
        event: &SearchEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SearchEvent::Prepare => {
                let (files, open) = self.files_and_texts(cx);
                let root = self.folder.clone();
                search.update(cx, |search, _| {
                    search.files = Arc::new(files);
                    search.open = open;
                    search.root = root;
                });
            }
            SearchEvent::Close => {
                self.is_searching = false;
                self.focus_editor(window, cx);
                cx.notify();
            }
            SearchEvent::Open(path, range) => {
                self.open_range(path, range.clone(), window, cx);
                // A notebook scrolls to its cell in a few pictures.
                let waits = if cell_of(path).is_some() { 4 } else { 0 };
                self.uncover_found(waits, 5, window, cx);
            }
            SearchEvent::Replace {
                query,
                replacement,
                files,
            } => self.replace_in_files(query, replacement, files.clone(), window, cx),
        }
    }

    fn on_start_page(
        &mut self,
        _: &Entity<StartPage>,
        event: &StartEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            StartEvent::NewProgram { cpp } => self.new_program(*cpp, window, cx),
            StartEvent::OpenFolder(path) => self.open_folder(path, window, cx),
            StartEvent::OpenFile(path) => {
                self.open_file(path, window, cx);
            }
        }
    }

    fn show_side(&mut self, side: Side, cx: &mut Context<Self>) {
        self.side = Some(side);
        self.focus_mode = false;
        cx.notify();
    }

    fn show_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.panel = Some(panel);
        self.focus_mode = false;
        cx.notify();
    }
}

/// An edge that people drag to change a size.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Side,
    Panel,
    /// Between a text and its preview, in this pane.
    Preview(usize),
}

/// What is under the pointer while an edge is dragged: nothing.
struct NoPicture;

impl Render for NoPicture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Workbench {
    fn render_edge(&self, edge: Edge, cx: &Context<Self>) -> impl IntoElement + use<> {
        let accent = c(look(cx).accent).opacity(0.5);
        let handle = div().id(match edge {
            Edge::Side => "edge-side",
            Edge::Panel => "edge-panel",
            Edge::Preview(_) => "edge-preview",
        });
        let handle = match edge {
            Edge::Side => handle
                .top_0()
                .bottom_0()
                .end(px(-3.))
                .w(px(5.))
                .cursor_ew_resize(),
            Edge::Panel => handle
                .left_0()
                .right_0()
                .top(px(-2.))
                .h(px(5.))
                .cursor_ns_resize(),
            Edge::Preview(_) => handle
                .top_0()
                .bottom_0()
                .start(px(-3.))
                .w(px(5.))
                .cursor_ew_resize(),
        };
        handle
            .absolute()
            .occlude()
            .hover(move |style| style.bg(accent))
            .on_drag(edge, |_, _, _, cx| cx.new(|_| NoPicture))
            // A double click brings the usual size back.
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    match edge {
                        Edge::Side => this.session.sidebar_width = None,
                        Edge::Panel => this.session.panel_height = None,
                        Edge::Preview(_) => this.session.preview_share = None,
                    }
                    cx.notify();
                }
            }))
    }
}

impl Workbench {
    /// Over the code, below the tabs, where it hides as little as possible.
    fn render_search(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let is_shown = self.is_searching && self.facts(cx).allows(Command::FindInFiles);
        let share = share("search", is_shown, window, cx);
        let place = div()
            .absolute()
            .top(u(36. + 8. * share))
            .end(u(16.))
            .opacity(share)
            .w(u(460.))
            .max_w(relative(0.94))
            .child(self.search.clone());
        (share > 0.).then(|| place.into_any_element())
    }
}

impl Workbench {
    /// In the corner below the code, while its file is in front.
    fn render_trial(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let is_shown = self.is_trying(cx);
        let share = share("try-function", is_shown, window, cx);
        let place = div()
            .absolute()
            .bottom(u(8. + 8. * share))
            .end(u(26.))
            .opacity(share)
            .w(u(430.))
            .max_w(relative(0.94))
            .child(self.try_panel.clone());
        (share > 0.).then(|| place.into_any_element())
    }
}

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::spoken::start_picture(window);
        self.parts.note_keyboard(window, cx);
        let look = look(cx).clone();
        let zoom = zoom(cx);
        let facts = self.facts(cx);
        Self::follow_facts(facts, cx);
        let side = self.visible_side(facts).filter(|_| !self.focus_mode);
        let panel = self.panel.filter(|_| !self.focus_mode);
        // A hidden terminal gets no keys, and then no shortcut works.
        let is_hidden = panel != Some(Panel::Terminal);
        let has_focus =
            |terminal: &Entity<TerminalView>| terminal.focus_handle(cx).is_focused(window);
        if is_hidden && self.terminals.iter().any(has_focus) {
            cx.defer_in(window, |this, window, cx| this.focus_editor(window, cx));
        }
        let side_width = self.session.sidebar_width.unwrap_or(248.) * zoom;
        let panel_height = self.session.panel_height.unwrap_or(240.) * zoom;
        self.last_side = side.unwrap_or(self.last_side);
        self.last_panel = panel.unwrap_or(self.last_panel);
        let side_share = share("side", side.is_some(), window, cx);
        let panel_share = share("panel", panel.is_some(), window, cx);
        // The code always keeps some room, also in a small window.
        let room = window.viewport_size();
        let side_width = px(side_width).min(room.width * 0.6);
        let panel_height = px(panel_height).min(room.height * 0.75);

        let others = self.render_together_bars(window, cx);
        self.has_together_bars = !others.is_empty();
        let others = self.has_together_bars.then(|| {
            let part = self.part(Part::Others, column().flex_none().w_full(), cx);
            part.children(others)
        });
        let work = column()
            .size_full()
            .children(announced("together-said", self.together_news(cx)))
            .children(others)
            .child(
                self.part(parts::Part::Code, div(), cx)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .child(self.render_panes(window, cx))
                    .children(self.render_debug_bar(cx))
                    .children(self.render_trial(window, cx))
                    .children(self.render_search(window, cx)),
            )
            .when(panel_share > 0., |work| {
                let content = self.render_panel(Some(self.last_panel), window, cx);
                let content = self.part(Part::Panel, div().size_full(), cx).child(content);
                work.child(
                    div()
                        .relative()
                        .flex_none()
                        .w_full()
                        .h(panel_height * panel_share)
                        .child(
                            // It has its whole height all the time, or a terminal
                            // would arrange its lines again and again.
                            div().size_full().overflow_hidden().child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .w_full()
                                    .h(panel_height)
                                    .child(content),
                            ),
                        )
                        .children(mark(Spot::LowerPanel, cx))
                        .child(self.render_edge(Edge::Panel, cx)),
                )
            })
            .on_drag_move(cx.listener(|this, drag: &DragMoveEvent<Edge>, _, cx| {
                if *drag.drag(cx) == Edge::Panel {
                    let most = f32::from(drag.bounds.size.height) * 0.8;
                    let height = f32::from(drag.bounds.bottom() - drag.event.position.y);
                    let height = height.min(most) / crate::look::zoom(cx);
                    this.session.panel_height = Some(height.max(90.));
                    cx.notify();
                }
            }));
        let last_side = self.last_side;
        let side_view = (side_share > 0.).then(|| match last_side {
            Side::Git => self.git_panel.clone().into_any_element(),
            Side::GitHub => self.github_panel.clone().into_any_element(),
            Side::Outline => self.outline.clone().into_any_element(),
            Side::Todo => self.todo_panel.clone().into_any_element(),
            Side::History => self.history.clone().into_any_element(),
            Side::Debug => self.debug_panel.clone().into_any_element(),
            Side::Tests => self.tests.clone().into_any_element(),
            Side::Files => self.explorer.clone().into_any_element(),
        });
        let middle = row()
            .size_full()
            .items_stretch()
            .when_some(side_view, |middle, view| {
                let view = self.part(Part::Side, div().size_full(), cx).child(view);
                middle.child(
                    div()
                        .relative()
                        .flex_none()
                        .h_full()
                        .w(side_width * side_share)
                        .bg(c(look.side))
                        .child(
                            div().size_full().overflow_hidden().child(fade_in(
                                div()
                                    .absolute()
                                    .top_0()
                                    .end(px(0.))
                                    .h_full()
                                    .w(side_width)
                                    .child(view),
                                ("side-view", last_side as usize),
                                cx,
                            )),
                        )
                        .children(mark(Spot::SidePanel, cx))
                        .child(self.render_edge(Edge::Side, cx)),
                )
            })
            .child(div().flex_1().min_w_0().h_full().child(work))
            .on_drag_move(cx.listener(|this, drag: &DragMoveEvent<Edge>, _, cx| {
                if *drag.drag(cx) == Edge::Side {
                    let most = f32::from(drag.bounds.size.width) * 0.6;
                    let width = f32::from(match is_right_to_left() {
                        true => drag.bounds.right() - drag.event.position.x,
                        false => drag.event.position.x - drag.bounds.left(),
                    });
                    let width = width.min(most) / crate::look::zoom(cx);
                    this.session.sidebar_width = Some(width.max(170.));
                    cx.notify();
                }
            }));

        in_language(column())
            .id("workbench")
            .key_context("Workbench")
            .track_focus(&self.focus)
            .capture_action(cx.listener(|this, _: &input::Copy, window, cx| {
                this.remember_copy(window, cx);
            }))
            .capture_action(cx.listener(|this, _: &input::Cut, window, cx| {
                this.remember_copy(window, cx);
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.hints.update(cx, |hints, cx| hints.hide(cx));
                    for marks in this.changes.values() {
                        marks.update(cx, |marks, cx| marks.close(cx));
                    }
                }
            }))
            // From the file manager. The files panel copies them instead.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                for path in paths.paths() {
                    this.open_path(path, window, cx);
                }
            }))
            .relative()
            .size_full()
            .bg(c(look.bg))
            .text_color(c(look.fg))
            .text_start()
            .child(
                self.part(Part::Title, div().flex_none(), cx)
                    .child(self.render_title_bar(window, cx)),
            )
            .child(
                row()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .when(!self.focus_mode, |row| {
                        let rail = self.render_rail(window, cx);
                        row.child(self.part(Part::Rail, div().flex_none(), cx).child(rail))
                    })
                    .child(div().flex_1().min_w_0().h_full().child(middle)),
            )
            .when(!self.focus_mode, |window| {
                let bar = self.render_status_bar(cx);
                window.child(self.part(Part::Status, div().flex_none(), cx).child(bar))
            })
            .when(self.focus_mode, |window| {
                window.children(self.render_vim_line(cx))
            })
            .child(self.hints.clone())
            .children(self.palette.as_ref().map(|(palette, _)| {
                let over = div().absolute().size_full().child(palette.clone());
                come_down(over, ("palette", palette.entity_id()), cx)
            }))
            .children(self.leaving.iter().map(|view| {
                let over = div().absolute().size_full().child(view.clone());
                fade_out(over, ("leaves", view.entity_id()), cx)
            }))
            .children(self.render_invitation(cx))
            // Last, because it looks where the other parts are.
            .children(self.guided.as_ref().map(|guided| guided.view.clone()))
    }
}

type Act = Box<dyn FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>)>;

/// Commands can come from a menu or a shortcut while anything has the focus, so
/// the whole app listens and passes them to the window.
pub fn listen(window: AnyWindowHandle, workbench: WeakEntity<Workbench>, cx: &mut App) {
    let pass = move |cx: &mut App, act: Act| {
        let workbench = workbench.clone();
        // The window is busy while it hands out an action.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = workbench.update(cx, |this, cx| act(this, window, cx));
            });
        });
    };
    let open = pass.clone();
    cx.on_action(move |action: &Do, cx| {
        let Do(command) = *action;
        pass(
            cx,
            Box::new(move |this, window, cx| this.run_command(command, window, cx)),
        );
    });
    cx.on_action(move |action: &OpenPath, cx| {
        let OpenPath(path) = action.clone();
        open(
            cx,
            Box::new(move |this, window, cx| {
                this.open_file(&path, window, cx);
            }),
        );
    });
}

/// Opens what the system asks for while the app runs, such as a file that was
/// dropped on its icon.
pub fn open_when_asked(
    asked: async_channel::Receiver<Vec<String>>,
    workbench: WeakEntity<Workbench>,
    window: &mut Window,
    cx: &mut App,
) {
    window
        .spawn(cx, async move |cx| {
            while let Ok(urls) = asked.recv().await {
                let _ = workbench.update_in(cx, |this, window, cx| {
                    for url in &urls {
                        if is_for_app(url) {
                            this.open_link_from_outside(url, window, cx);
                        } else if let Some(path) = path_of(url) {
                            this.open_path(&path, window, cx);
                        }
                    }
                });
            }
        })
        .detach();
}

/// The path in an address such as `file:///Users/ada/my%20list.c`.
fn path_of(url: &str) -> Option<PathBuf> {
    let url = url::Url::parse(url).ok()?;
    // `C:/list.c` looks like an address too.
    (url.scheme() == "file").then(|| url.to_file_path().ok())?
}

/// The words of a button for a command that depends on the state.
fn is_on(this: &Workbench, command: Command, cx: &App) -> bool {
    let settings = crate::preferences::settings(cx);
    match command {
        Command::ToggleSidebar => this.side.is_some(),
        Command::ToggleTerminal => this.panel == Some(Panel::Terminal) || this.is_apart(),
        Command::TerminalWindow => this.is_apart(),
        Command::Problems => this.panel == Some(Panel::Problems),
        Command::GitPanel => this.side == Some(Side::Git),
        // Until then the menu says "Sign in", which isn't done because the panel is open.
        Command::GitHubPanel => this.side == Some(Side::GitHub) && this.is_signed_in(cx),
        Command::DebugPanel => this.side == Some(Side::Debug),
        Command::Outline => this.side == Some(Side::Outline),
        Command::Todo => this.side == Some(Side::Todo),
        Command::Tests => this.side == Some(Side::Tests),
        Command::Coverage => this.panel == Some(Panel::Coverage),
        Command::Profiler => this.panel == Some(Panel::Profiler),
        Command::DebugConsole => this.panel == Some(Panel::Console),
        Command::Memory => this.panel == Some(Panel::Memory),
        Command::MachineCode => this.panel == Some(Panel::Machine),
        Command::ToggleWrap => settings.editor.wrap,
        Command::ToggleSpelling => settings.spelling.check,
        Command::ToggleVim => settings.editor.vim,
        Command::RecordMacro => Workbench::is_recording_macro(cx),
        Command::ToggleMinimap => settings.editor.minimap,
        Command::ShowPage => this.shows(Shown::Page, cx),
        Command::ShowBoth => this.shows(Shown::Both, cx),
        Command::ShowBytes => this.shows(Shown::Bytes, cx),
        Command::FocusMode => this.focus_mode,
        Command::RunOnSave => this.rerun.is_on,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn reads_the_address_of_a_file() {
        let (url, path) = if cfg!(windows) {
            ("file:///C:/%C3%A9t%C3%A9/my%20list.c", r"C:\été\my list.c")
        } else {
            (
                "file:///Users/ada/%C3%A9t%C3%A9/my%20list.c",
                "/Users/ada/été/my list.c",
            )
        };
        assert_eq!(path_of(url), Some(path.into()));
        assert_eq!(path_of("https://clover-notebook.net/list.c"), None);
    }
}
