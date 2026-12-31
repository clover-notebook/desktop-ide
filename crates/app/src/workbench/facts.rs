//! What can be used right now. The menus, the buttons beside the panels, the search over
//! everything and the panels themselves all ask here, and what can't be used isn't shown.

use clover_cells::file::is_notebook;
use clover_settings::commands::Command;
use clover_toolchain::diagnostics::Severity;
use clover_words::t;
use gpui_kit::*;

use super::{Side, Workbench};
use crate::ask::tell;
use crate::code_colors;
use crate::debugger::State;
use crate::document::Document;
use crate::github;
use crate::together::relay;
use crate::topics::own_repository;

/// Something that a command can need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fact {
    Folder,
    /// Files can be added to it, also as a guest.
    OpenToChange,
    /// There is a relay for coding together.
    Relay,
    /// A folder or a file.
    Anything,
    Tab,
    ClosedTab,
    /// A file is in front, of any kind.
    File,
    /// It is on the disk, not only in the window.
    SavedFile,
    /// Someone can write in it.
    Text,
    /// C or C++, also in a cell.
    Code,
    /// The cursor is on a color.
    Color,
    /// Its spaces and lines can be put in order.
    Layout,
    /// The same as code, without notebooks.
    Source,
    Notebook,
    /// It can also be shown as a page, a tree or a table.
    Page,
    /// There is something for Run to run.
    Program,
    /// The app builds it itself, without CMake or another tool.
    OwnBuild,
    /// The program isn't a notebook.
    NotCells,
    BuildTool,
    SafeBox,
    /// Something is being built or runs.
    Busy,
    Idle,
    Debugging,
    /// The debugger lets the program run.
    Going,
    Stopped,
    /// There is code that tests can be about.
    Testable,
    TestsHere,
    FailedTests,
    Breakpoints,
    Bookmarks,
    Problems,
    Coverage,
    Profile,
    Copies,
    Macro,
    LastTask,
    Back,
    Forward,
    Repository,
    /// Commits that no server has.
    OwnCommits,
    Changes,
    /// The file in front isn't as in the last commit.
    ChangedFile,
    /// It belongs to the open repository, and not to one inside of it.
    OwnFile,
    Conflicts,
    SignedIn,
    OnGitHub,
    /// The project has a folder and isn't on GitHub.
    NotOnGitHub,
}

/// Everything that is true at this moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts(u64);

impl Global for Facts {}

impl Facts {
    /// While the tour shows the window, all of it is there.
    pub const EVERYTHING: Self = Self(u64::MAX);

    pub fn has(self, fact: Fact) -> bool {
        self.0 & (1 << fact as u32) != 0
    }

    fn note(&mut self, fact: Fact, is_true: bool) {
        self.0 |= u64::from(is_true) << fact as u32;
    }

    pub fn allows(self, command: Command) -> bool {
        needs(command).iter().all(|&fact| self.has(fact))
    }

    /// A panel at the side goes away together with its button, and comes back with it.
    pub fn allows_side(self, side: Side) -> bool {
        command_of(side).is_none_or(|command| self.allows(command))
    }
}

fn command_of(side: Side) -> Option<Command> {
    match side {
        Side::Files => None,
        Side::Git => Some(Command::GitPanel),
        Side::GitHub => Some(Command::GitHubPanel),
        Side::Outline => Some(Command::Outline),
        Side::Todo => Some(Command::Todo),
        Side::History => Some(Command::History),
        Side::Debug => Some(Command::DebugPanel),
        Side::Tests => Some(Command::Tests),
    }
}

/// All of these have to be true for a command to do something.
fn needs(command: Command) -> &'static [Fact] {
    use Command::*;
    use Fact::*;
    match command {
        NewFile | NewNotebook | NewCppNotebook | NewProject | OpenFile | OpenFolder | OpenLink
        | OpenZip | Settings | Quit => &[],
        Together => &[Relay],
        NewCode | NewFolder | BringBack => &[Folder, OpenToChange],
        CloseFolder | SaveZip | CompareFolders => &[Folder],
        Save | SaveAll | SaveAs => &[File],
        CloseTab | CloseAllTabs | PinTab | NextTab | PreviousTab => &[Tab],
        ReopenTab => &[ClosedTab],
        CompareFile | CompareClipboard => &[Text],
        CompareSaved => &[Text, SavedFile],
        ExportPage | Print | PrintDesign => &[Text],
        CopyLink | CopyPage => &[SavedFile, OnGitHub],

        Undo | Redo | Find | FindNext | FindPrevious => &[File],
        FindInFiles => &[Anything],
        PasteEarlier => &[Text, Copies],
        InsertSnippet | Surround | NewSnippet | RecordMacro => &[Text],
        PlayMacro | PlayMacroOften => &[Text, Macro],
        Complete | Explain => &[Text],
        // Every text can have a word or a character to correct.
        ShowFixes => &[Text],
        Format => &[Layout],
        ShowParameters | Rename | ExtractFunction | ExtractVariable | InlineVariable
        | CreateFunction | ChangeParameters | WriteMembers | DocumentFunction => &[Code],
        ChangeColor => &[Color],
        MoveCode | TidyIncludes => &[Source],
        ToggleSpelling | ToggleVim => &[],

        TryFunction => &[Source],
        FinishLine => &[Code],
        GrowSelection | ShrinkSelection | SelectNext | SelectEverywhere | MatchingBracket
        | DuplicateLine | MoveLineUp | MoveLineDown | DeleteLine | JoinLines | SortLines
        | ChangeCase | ToggleComment | BlockComment => &[Text],

        Palette
        | ToggleSidebar
        | NextPart
        | PreviousPart
        | ToggleTerminal
        | NewTerminal
        | TerminalWindow
        | Command::Problems
        | Libraries
        | AddLibrary
        | ChooseTheme
        | ToggleWrap
        | ToggleMinimap
        | ZoomIn
        | ZoomOut
        | ZoomReset
        | FullScreen => &[],
        History => &[SavedFile],
        Outline | FoldAll | UnfoldAll => &[Text],
        Todo => &[Folder],
        Tests | NewTest | NewInput | RunTests | RunTestsCovered => &[Testable],
        Command::Bookmarks | NextBookmark | PreviousBookmark => &[Fact::Bookmarks],
        Command::Coverage | ClearCoverage => &[Fact::Coverage],
        Profiler | ClearProfile => &[Profile],
        SplitEditor => &[Tab],
        ShowPage | ShowBoth => &[Page],
        ShowBytes => &[SavedFile],
        FocusMode => &[File],

        GoToFile | GoToNameInProject => &[Folder],
        GoToLine | GoToName => &[Text],
        GoToDefinition | PeekDefinition | GoToType | GoToImplementations | FindReferences
        | CallHierarchy | TypeHierarchy | CodeMap | Blocks | Assembly | TypeLayout
        | ExplainMacro => &[Code],
        IncludeHierarchy | SwitchHeader => &[Source],
        Command::Back => &[Fact::Back],
        Command::Forward => &[Fact::Forward],
        ToggleBookmark | NoteBookmark => &[Text, SavedFile],
        NextProblem | PreviousProblem => &[Fact::Problems],

        Run | RunChecked | RunRaces | RunCovered | RunProfiled | RunMemory | BuildOnly | Share
        | CleanBuild | ProgramOptions => &[Program],
        RunOnSave => &[Program],
        RunTimed => &[Program, NotCells],
        CompareLevels => &[Program, NotCells, OwnBuild],
        RunBoxed => &[Program, OwnBuild, SafeBox],
        Stop => &[Busy],
        BuildAll | ReadCMake => &[BuildTool],
        CheckProject | LookDeeper | FindUnused | ProjectNumbers | RunTask | ChangeTask
        | ProjectSettings => &[Folder],
        RepeatTask => &[Folder, LastTask],
        RunFailedTests => &[FailedTests],
        RunTestHere | DebugTestHere => &[TestsHere],

        Debug | Record => &[Program, Idle],
        JoinProgram => &[Idle],
        Continue | StepOver | StepInto | StepOut | StepInstruction | StepIntoInstruction
        | StopAtChange => &[Stopped],
        PauseProgram => &[Going],
        RestartDebug | DebugConsole | Memory | Drawing | MachineCode => &[Debugging],
        RunToCursor | ToggleBreakpoint | BreakpointOptions => &[Code],
        StopInFunction | DebugPanel => &[Program],
        RemoveBreakpoints => &[Breakpoints],

        GitPanel => &[Folder],
        GitHubPanel => &[],
        PullRequests | Issues | Sync => &[SignedIn],
        NewPullRequest | NewIssue => &[SignedIn, OnGitHub],
        Publish => &[SignedIn, NotOnGitHub],
        Commit | CommitAndPush | PutAside => &[Repository, Changes],
        Pull | Push | Fetch | Commits | Branches | NewBranch | NewBranchBeside | AddSubmodule => {
            &[Repository]
        }
        TidyCommits => &[Repository, OwnCommits],
        FileCommits => &[Repository, SavedFile, OwnFile],
        LineAuthors => &[Repository, SavedFile],
        CompareCommitted | UndoFile | NextChange | PreviousChange | UndoChange => {
            &[Repository, ChangedFile]
        }
        ChooseChange => &[Repository, ChangedFile, OwnFile],
        SolveConflicts => &[Conflicts],

        RunCell | RunCellAndNext | RunThrough | DebugCell | AddCodeCell | AddMarkdownCell
        | DuplicateCell | MoveCellUp | MoveCellDown | DeleteCell | RestoreCell | ClearOutputs
        | SaveAsSource | RestartNotebook => &[Notebook],

        Tutorial | NotebookTutorial | Tour | Setup | Shortcuts | LookForUpdates | Licenses
        | About | News => &[],
    }
}

impl Workbench {
    pub(super) fn facts(&self, cx: &App) -> Facts {
        if self.guided.is_some() {
            return Facts::EVERYTHING;
        }
        let mut facts = Facts::default();
        let mut note = |fact, is_true| facts.note(fact, is_true);
        let has_folder = self.folder.is_some();
        let has_tab = self.active_tab().is_some();
        note(Fact::Folder, has_folder);
        let only_looks = self.together.read(cx).only_looks();
        note(Fact::OpenToChange, !only_looks);
        note(Fact::Relay, relay().is_some());
        note(Fact::Tab, has_tab);
        note(Fact::ClosedTab, !self.closed.is_empty());
        note(Fact::Back, !self.back.is_empty());
        note(Fact::Forward, !self.forward.is_empty());

        // The blocks of a file are the file, too.
        let file = self
            .active_document()
            .or_else(|| self.document_of_blocks(cx));
        let file = file.as_ref().map(|file| file.read(cx));
        note(Fact::Anything, has_folder || file.is_some());
        let mut is_source = false;
        if let Some(file) = file {
            let is_notebook = file.notebook().is_some();
            is_source = matches!(file.language, "c" | "cpp");
            note(Fact::File, true);
            note(Fact::SavedFile, !file.untitled);
            note(Fact::Text, is_notebook || file.editor().is_some());
            note(Fact::Source, is_source);
            note(Fact::Code, is_source || is_notebook);
            let has_layout = is_source || is_notebook || file.language == "json";
            note(Fact::Layout, has_layout);
            note(Fact::Notebook, is_notebook);
            let editor = file.editor_in_use(cx);
            let is_color = editor.is_some_and(|it| code_colors::is_at_cursor(&it, cx));
            note(Fact::Color, is_color);
            note(Fact::Page, file.kind_of_page().is_some());
            let marks = self.active_document();
            let marks = marks.and_then(|file| self.changes.get(&file.entity_id()));
            let is_marked = marks.is_some_and(|marks| marks.read(cx).has_any());
            note(Fact::ChangedFile, is_marked || self.is_changed(file, cx));
            let is_inside = self.git.read(cx).folder_inside(&file.path).is_some();
            note(Fact::OwnFile, !is_inside);
        }
        let signs = self.active_document();
        let signs = signs.and_then(|file| self.test_signs.get(&file.entity_id()));
        note(
            Fact::TestsHere,
            signs.is_some_and(|signs| signs.read(cx).has_any()),
        );
        note(Fact::Testable, has_folder || is_source);
        let tests = self.tests.read(cx);
        note(Fact::FailedTests, !tests.failed().is_empty());

        let has_tool = self.builder.read(cx).system().is_some();
        let state = self.debugger.read(cx).state();
        note(Fact::BuildTool, has_tool);
        note(Fact::OwnBuild, !has_tool);
        let cells = self.open_program(cx).filter(|it| is_notebook(&it.main));
        note(
            Fact::NotCells,
            self.has_chosen_program(cx) || cells.is_none(),
        );
        note(Fact::SafeBox, self.safe_box().is_some());
        note(
            Fact::Program,
            has_tool
                || state.is_some()
                || self.has_chosen_program(cx)
                || self.open_program(cx).is_some(),
        );
        note(
            Fact::Busy,
            self.runner.is_building() || self.is_running(cx) || state.is_some(),
        );
        note(Fact::Idle, state.is_none());
        note(Fact::Debugging, state.is_some());
        note(Fact::Going, state == Some(State::Running));
        note(Fact::Stopped, state == Some(State::Stopped));
        let [ours, others] = self.debugger.read(cx).listed_breakpoints();
        note(Fact::Breakpoints, !ours.is_empty() || !others.is_empty());

        note(Fact::Bookmarks, self.bookmarks.read(cx).has_listed());
        let problems = self.count(Severity::Error, cx) + self.count(Severity::Warning, cx);
        note(Fact::Problems, problems > 0);
        note(Fact::Coverage, !self.covered.read(cx).is_empty());
        note(Fact::Profile, !self.measured.read(cx).is_empty());
        note(Fact::Copies, !self.copies.is_empty());
        note(Fact::Macro, Self::has_macro(cx));
        note(Fact::LastTask, self.last_task.is_some());

        let git = self.git.read(cx);
        let is_on_github = own_repository(&self.git, &self.github, cx).is_some();
        let status = &git.picture().status;
        note(Fact::Repository, git.is_ready());
        let is_own = status.commit.is_some() && status.branch.is_some() && !status.is_sent();
        note(Fact::OwnCommits, is_own && status.doing.is_none());
        note(Fact::Changes, !status.changes.is_empty());
        note(Fact::Conflicts, status.has_conflicts());
        note(
            Fact::SignedIn,
            *self.github.read(cx).state() == github::State::SignedIn,
        );
        note(Fact::OnGitHub, is_on_github);
        note(Fact::NotOnGitHub, has_folder && !is_on_github);
        facts
    }

    fn is_changed(&self, file: &Document, cx: &App) -> bool {
        file.dirty || self.git.read(cx).kind_of(&file.path).is_some()
    }

    /// The panel at the side, unless it has nothing to show for what is open.
    pub(super) fn visible_side(&self, facts: Facts) -> Option<Side> {
        self.side.filter(|&side| facts.allows_side(side))
    }

    /// Someone can still ask for a panel with its shortcut. Then they learn what it needs.
    pub(super) fn explain_missing_panel(
        &self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_panel = matches!(
            command,
            Command::GitPanel
                | Command::Outline
                | Command::Todo
                | Command::History
                | Command::Tests
                | Command::DebugPanel
        );
        if !is_panel || self.facts(cx).allows(command) {
            return false;
        }
        let words = match command {
            Command::GitPanel | Command::Todo => t("Open the folder of your project first."),
            Command::Tests | Command::DebugPanel => {
                t("Open the C or C++ file that has main, then run it.")
            }
            _ => t("Open a file first."),
        };
        tell(words, window, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn with(facts: &[Fact]) -> Facts {
        let mut all = Facts::default();
        for &fact in facts {
            all.note(fact, true);
        }
        all
    }

    #[test]
    fn nothing_open_leaves_what_opens_something() {
        let nothing = Facts::default();
        for command in [
            Command::NewFile,
            Command::OpenFolder,
            Command::Libraries,
            Command::Settings,
            Command::GitHubPanel,
        ] {
            assert!(nothing.allows(command), "{}", command.id());
        }
        for command in [
            Command::Save,
            Command::Run,
            Command::Debug,
            Command::Tests,
            Command::Rename,
            Command::Commit,
            Command::PullRequests,
            Command::RunCell,
        ] {
            assert!(!nothing.allows(command), "{}", command.id());
        }
        assert!(nothing.allows_side(Side::Files));
        assert!(!nothing.allows_side(Side::Tests));
    }

    #[test]
    fn facts_are_apart_from_each_other() {
        let facts = with(&[Fact::Folder, Fact::NotOnGitHub]);
        assert!(facts.has(Fact::Folder) && facts.has(Fact::NotOnGitHub));
        assert!(!facts.has(Fact::Anything) && !facts.has(Fact::OnGitHub));
        assert!(facts.allows_side(Side::Git));
        assert!(!facts.allows(Command::Commit));
        let command = with(&[Fact::Program, Fact::Idle]);
        assert!(command.allows(Command::Debug) && !command.allows(Command::Continue));
        assert!(Command::ALL.iter().all(|&it| Facts::EVERYTHING.allows(it)));
    }
}
