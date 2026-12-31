//! Everything the app can do, in one list. The menus, the search with Ctrl K, the
//! shortcuts and later the extensions all use it.

use clover_words::t;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    File,
    Edit,
    Selection,
    View,
    Go,
    Build,
    Debug,
    Git,
    Notebook,
    Help,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Self::File => t("File"),
            Self::Edit => t("Edit"),
            Self::Selection => t("Selection||menu"),
            Self::View => t("View"),
            Self::Go => t("Go"),
            Self::Build => t("Build||menu"),
            Self::Debug => t("Debug||menu"),
            Self::Git => t("Git"),
            Self::Notebook => t("Notebook"),
            Self::Help => t("Help"),
        }
    }
}

/// The keys of a command in our set, in the one of VS Code and in the one of
/// CLion. `mod` is Ctrl, or Command on a Mac. Several keys are divided by a space.
pub(crate) type Keys = [&'static str; 3];

macro_rules! commands {
    ($($name:ident $id:literal $group:ident $label:literal [$ours:literal, $code:literal, $clion:literal];)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Command { $($name,)+ }

        impl Command {
            pub const ALL: &'static [Self] = &[$(Self::$name,)+];

            /// People have these in their settings, so they never change.
            pub fn id(self) -> &'static str {
                match self { $(Self::$name => $id,)+ }
            }
            pub fn label(self) -> &'static str {
                match self { $(Self::$name => t($label),)+ }
            }
            /// Its name in English, by which people find it in every language.
            pub fn english(self) -> &'static str {
                let label = match self { $(Self::$name => $label,)+ };
                label.split("||").next().unwrap_or(label)
            }
            pub fn group(self) -> Group {
                match self { $(Self::$name => Group::$group,)+ }
            }
            pub(crate) fn keys(self) -> Keys {
                match self { $(Self::$name => [$ours, $code, $clion],)+ }
            }
        }
    };
}

commands! {
    NewFile "file.new" File "New file" ["mod-n", "mod-n", "mod-n"];
    NewCode "file.new-code" File "New class or header…" ["", "", ""];
    NewNotebook "file.new-notebook" File "New C notebook" ["", "", ""];
    NewCppNotebook "file.new-cpp-notebook" File "New C++ notebook" ["", "", ""];
    NewProject "file.new-project" File "New project…" ["", "", ""];
    CompareFile "file.compare" File "Compare with another file…" ["", "", ""];
    CompareClipboard "file.compare-clipboard" File "Compare with what you copied" ["", "", ""];
    CompareSaved "file.compare-saved" File "Compare with the saved file" ["", "", ""];
    CompareFolders "file.compare-folders" File "Compare the folder with another one…" ["", "", ""];
    CopyLink "file.copy-link" File "Copy a link to this file" ["", "", ""];
    SaveZip "file.save-zip" File "Save the project as a ZIP file…" ["", "", ""];
    ExportPage "file.export-page" File "Export as a web page…" ["", "", ""];
    Print "file.print" File "Print or save as PDF…" ["", "", ""];
    PrintDesign "file.print-design" File "Print with a design…" ["", "", ""];
    NewFolder "file.new-folder" File "New folder" ["mod-shift-n", "", ""];
    OpenFile "file.open" File "Open file…" ["mod-o", "mod-o", "mod-o"];
    OpenFolder "file.open-folder" File "Open folder…" ["mod-shift-o", "", "mod-shift-o"];
    OpenLink "file.open-link" File "Open a link…" ["", "", ""];
    BringBack "file.bring-back" File "Bring back a deleted file…" ["", "", ""];
    OpenZip "file.open-zip" File "Open a ZIP file…" ["", "", ""];
    Save "file.save" File "Save" ["mod-s", "mod-s", "mod-s"];
    SaveAs "file.save-as" File "Save as…" ["mod-shift-s", "mod-shift-s", ""];
    SaveAll "file.save-all" File "Save all" ["mod-alt-s", "", "mod-alt-shift-s"];
    CloseTab "file.close-tab" File "Close tab" ["mod-w", "mod-w", "mod-f4"];
    CloseAllTabs "file.close-all" File "Close all tabs" ["", "", ""];
    PinTab "file.pin-tab" File "Pin the tab" ["", "", ""];
    ReopenTab "file.reopen-tab" File "Reopen closed tab" ["mod-shift-t", "mod-shift-t", ""];
    Together "together.show" File "Code together…" ["", "", ""];
    CloseFolder "file.close-folder" File "Close folder" ["", "", ""];
    Settings "app.settings" File "Settings" ["mod-,", "mod-,", "mod-alt-s"];
    Quit "app.quit" File "Quit" ["mod-q", "mod-q", "mod-q"];

    Undo "edit.undo" Edit "Undo" ["", "", ""];
    Redo "edit.redo" Edit "Redo" ["", "", ""];
    Find "edit.find" Edit "Find" ["mod-f", "mod-f", "mod-f"];
    FindNext "edit.find-next" Edit "Find next" ["f3", "f3", "f3"];
    FindPrevious "edit.find-previous" Edit "Find previous" ["shift-f3", "shift-f3", "shift-f3"];
    FindInFiles "edit.find-in-files" Edit "Find in all files" ["mod-shift-f", "mod-shift-f", "mod-shift-f"];
    PasteEarlier "edit.paste-earlier" Edit "Paste an earlier copy…" ["mod-alt-v", "", "mod-shift-v"];
    InsertSnippet "edit.snippet" Edit "Insert a snippet…" ["", "", "mod-j"];
    Surround "edit.surround" Edit "Surround with…" ["", "", "mod-alt-t"];
    NewSnippet "edit.new-snippet" Edit "New snippet from the selection…" ["", "", ""];
    RecordMacro "edit.record-macro" Edit "Record a macro" ["mod-alt-r", "mod-alt-r", "mod-alt-r"];
    PlayMacro "edit.play-macro" Edit "Play the macro" ["mod-alt-p", "mod-alt-p", "mod-alt-p"];
    PlayMacroOften "edit.play-macro-often" Edit "Play the macro several times…" ["", "", ""];
    Format "edit.format" Edit "Format code" ["alt-shift-f", "alt-shift-f", "mod-alt-l"];
    Complete "edit.complete" Edit "Complete name" ["ctrl-space", "ctrl-space", "ctrl-space"];
    ShowParameters "edit.parameters" Edit "Show parameters" ["ctrl-shift-space", "ctrl-shift-space", "ctrl-shift-space"];
    Explain "edit.explain" Edit "Explain the name at the cursor" ["f1", "ctrl-f1", "f1"];
    ShowFixes "edit.fixes" Edit "Show corrections" ["mod-.", "mod-.", "alt-enter"];
    Rename "edit.rename" Edit "Rename symbol" ["f2", "f2", "shift-f6"];
    ExtractFunction "edit.extract-function" Edit "Extract a function…" ["", "", "mod-alt-m"];
    ExtractVariable "edit.extract-variable" Edit "Extract a variable…" ["", "", "mod-alt-v"];
    InlineVariable "edit.inline-variable" Edit "Inline the variable" ["", "", "mod-alt-n"];
    CreateFunction "edit.create-function" Edit "Create the missing function" ["", "", ""];
    ChangeColor "edit.color" Edit "Change the color…" ["", "", ""];
    WriteMembers "edit.write-members" Edit "Write functions for the type…" ["", "", "alt-insert"];
    ChangeParameters "edit.change-parameters" Edit "Change the parameters…" ["", "", "mod-f6"];
    MoveCode "edit.move-code" Edit "Move to another file…" ["", "", "f6"];
    TidyIncludes "edit.tidy-includes" Edit "Tidy up the includes" ["alt-shift-o", "alt-shift-o", "mod-alt-o"];
    DocumentFunction "edit.document" Edit "Describe the function" ["", "", ""];
    ToggleSpelling "edit.spelling" Edit "Check spelling" ["", "", ""];
    ToggleVim "edit.vim" Edit "Vim keys" ["", "", ""];

    GrowSelection "selection.grow" Selection "Grow the selection" ["alt-shift-right", "alt-shift-right", "mod-w"];
    ShrinkSelection "selection.shrink" Selection "Shrink the selection" ["alt-shift-left", "alt-shift-left", "mod-shift-w"];
    SelectNext "selection.next" Selection "Select the next place too" ["alt-j", "mod-d", "alt-j"];
    SelectEverywhere "selection.everywhere" Selection "Select every such place" ["mod-shift-l", "mod-shift-l", "mod-alt-shift-j"];
    MatchingBracket "selection.bracket" Selection "Go to the other bracket" ["alt-m", "mod-shift-\\", "mod-shift-m"];
    DuplicateLine "edit.duplicate" Selection "Duplicate line" ["mod-d", "shift-alt-down", "mod-d"];
    MoveLineUp "edit.move-up" Selection "Move line up" ["alt-up", "alt-up", "alt-shift-up"];
    MoveLineDown "edit.move-down" Selection "Move line down" ["alt-down", "alt-down", "alt-shift-down"];
    DeleteLine "selection.delete-line" Selection "Delete line" ["mod-shift-k", "mod-shift-k", "mod-y"];
    FinishLine "selection.finish-line" Selection "Finish the line" ["alt-shift-enter", "alt-shift-enter", "mod-shift-enter"];
    JoinLines "selection.join" Selection "Join lines" ["mod-shift-j", "", "mod-shift-j"];
    SortLines "selection.sort" Selection "Sort lines" ["", "", ""];
    ChangeCase "selection.case" Selection "Large or small letters" ["", "", "mod-shift-u"];
    ToggleComment "edit.comment" Selection "Comment lines" ["mod-/", "mod-/", "mod-/"];
    BlockComment "selection.block-comment" Selection "Comment the selection" ["alt-shift-a", "alt-shift-a", "mod-shift-/"];

    Palette "view.palette" View "Search everything" ["mod-k mod-shift-p", "mod-shift-p f1", "mod-shift-a"];
    ToggleSidebar "view.sidebar" View "Side panel" ["mod-b", "mod-b", "alt-1"];
    ToggleTerminal "view.terminal" View "Terminal panel" ["ctrl-`", "ctrl-`", "alt-f12"];
    History "view.history" View "History of the file" ["", "", ""];
    Outline "view.outline" View "Outline" ["", "", "alt-7"];
    Todo "view.todo" View "To do" ["", "", ""];
    Tests "view.tests" View "Tests" ["", "", ""];
    Libraries "view.libraries" View "Libraries" ["", "", ""];
    AddLibrary "libraries.add-own" View "Add your own library…" ["", "", ""];
    NewTerminal "view.new-terminal" View "New terminal" ["ctrl-shift-`", "ctrl-shift-`", ""];
    TerminalWindow "view.terminal-window" View "Terminal in its own window" ["", "", ""];
    Problems "view.problems" View "Problems" ["mod-shift-m", "mod-shift-m", "alt-6"];
    Bookmarks "view.bookmarks" View "Bookmarks" ["", "", "shift-f11"];
    Coverage "view.coverage" View "Coverage" ["", "", ""];
    ClearCoverage "view.clear-coverage" View "Forget the coverage" ["", "", ""];
    Profiler "view.profiler" View "Profiler" ["", "", ""];
    ClearProfile "view.clear-profile" View "Forget what the profiler found" ["", "", ""];
    SplitEditor "view.split" View "Open to the side" ["mod-\\", "mod-\\", ""];
    ChooseTheme "view.theme" View "Choose a theme…" ["", "", ""];
    ToggleWrap "view.wrap" View "Wrap long lines" ["alt-z", "alt-z", ""];
    FoldAll "view.fold-all" View "Fold everything" ["", "", "mod-shift--"];
    UnfoldAll "view.unfold-all" View "Unfold everything" ["", "", "mod-shift-="];
    ToggleMinimap "view.minimap" View "Minimap" ["", "", ""];
    ZoomIn "view.zoom-in" View "Zoom in" ["mod-=", "mod-=", "mod-="];
    ZoomOut "view.zoom-out" View "Zoom out" ["mod--", "mod--", "mod--"];
    ZoomReset "view.zoom-reset" View "Normal size" ["mod-0", "mod-0", "mod-0"];
    ShowPage "view.page" View "Preview" ["mod-shift-v", "mod-shift-v", ""];
    ShowBoth "view.page-beside" View "Preview beside the text" ["", "", ""];
    ShowBytes "view.bytes" View "Bytes of the file" ["", "", ""];
    FullScreen "view.full-screen" View "Full screen" ["", "", ""];
    NextPart "view.next-part" View "Go to the next part of the window" ["mod-f6", "mod-f6", "alt-f6"];
    PreviousPart "view.previous-part" View "Go to the previous part of the window" ["mod-shift-f6", "mod-shift-f6", "alt-shift-f6"];
    FocusMode "view.focus" View "Focus on the code" ["mod-shift-enter", "", "mod-shift-f12"];

    GoToFile "go.file" Go "Go to file…" ["mod-p", "mod-p", "mod-shift-n"];
    GoToLine "go.line" Go "Go to line…" ["mod-g", "mod-g", "mod-g"];
    GoToName "go.name" Go "Go to name in this file…" ["mod-f12", "mod-shift-o", "mod-f12"];
    GoToNameInProject "go.name-in-project" Go "Go to name in the project…" ["mod-t", "mod-t", "mod-alt-shift-n"];
    GoToDefinition "go.definition" Go "Go to definition" ["f12", "f12", "mod-b"];
    PeekDefinition "go.peek" Go "Show the definition here" ["alt-f12", "alt-f12", "mod-shift-i"];
    GoToType "go.type-definition" Go "Go to its type" ["", "", "mod-shift-b"];
    GoToImplementations "go.implementations" Go "Go to implementations" ["", "mod-f12", "mod-alt-b"];
    FindReferences "go.references" Go "Find references" ["shift-f12", "shift-f12", "alt-f7"];
    CallHierarchy "go.calls" Go "Call hierarchy" ["ctrl-alt-h", "shift-alt-h", "ctrl-alt-h"];
    TypeHierarchy "go.types" Go "Type hierarchy" ["", "", "ctrl-h"];
    ProjectNumbers "go.numbers" Go "Numbers of the project" ["", "", ""];
    CodeMap "go.map" Go "Code map" ["", "", ""];
    Assembly "go.assembly" Go "Machine code of the file" ["", "", ""];
    Blocks "go.blocks" Go "Code as blocks" ["", "", ""];
    TypeLayout "go.layout" Go "Type layout" ["", "", ""];
    ExplainMacro "go.macro" Go "What a macro becomes" ["", "", ""];
    IncludeHierarchy "go.includes" Go "Include hierarchy" ["", "", ""];
    SwitchHeader "go.header" Go "Switch between source and header" ["f4", "alt-o", "f10"];
    Back "go.back" Go "Back" ["alt-left", "alt-left", "mod-alt-left"];
    Forward "go.forward" Go "Forward" ["alt-right", "alt-right", "mod-alt-right"];
    NextTab "go.next-tab" Go "Next tab" ["ctrl-tab", "ctrl-tab", "ctrl-tab"];
    PreviousTab "go.previous-tab" Go "Previous tab" ["ctrl-shift-tab", "ctrl-shift-tab", "ctrl-shift-tab"];
    ToggleBookmark "go.bookmark" Go "Bookmark" ["mod-alt-k", "mod-alt-k", "f11"];
    NoteBookmark "go.bookmark-note" Go "Bookmark with a note…" ["", "", "mod-f11"];
    NextBookmark "go.next-bookmark" Go "Next bookmark" ["alt-pagedown", "alt-pagedown", ""];
    PreviousBookmark "go.previous-bookmark" Go "Previous bookmark" ["alt-pageup", "alt-pageup", ""];
    NextProblem "go.next-problem" Go "Next problem" ["alt-f8", "f8", "f2"];
    PreviousProblem "go.previous-problem" Go "Previous problem" ["shift-alt-f8", "shift-f8", "shift-f2"];

    Run "build.run" Build "Run" ["ctrl-f5 f8", "ctrl-f5", "shift-f10"];
    RunChecked "build.run-checked" Build "Run with checks" ["ctrl-shift-f5", "", ""];
    RunRaces "build.run-races" Build "Run with checks for threads" ["", "", ""];
    RunCovered "build.run-covered" Build "Run with coverage" ["", "", ""];
    RunProfiled "build.run-profiled" Build "Run with the profiler" ["", "", ""];
    RunMemory "build.run-memory" Build "Run and measure its memory" ["", "", ""];
    TryFunction "build.try-function" Build "Try this function" ["", "", ""];
    RunTimed "build.run-timed" Build "Measure how fast it is" ["", "", ""];
    CompareLevels "build.compare-levels" Build "Compare optimizations" ["", "", ""];
    RunBoxed "build.run-boxed" Build "Run in the safe box" ["", "", ""];
    RunOnSave "build.run-on-save" Build "Run again after each save" ["", "", ""];
    BuildOnly "build.build" Build "Build" ["f7", "mod-shift-b", "mod-f9"];
    Stop "build.stop" Build "Stop" ["shift-f5 shift-f8", "shift-f5", "mod-f2"];
    CleanBuild "build.clean" Build "Build everything again" ["", "", ""];
    BuildAll "build.all" Build "Build the whole project" ["", "", ""];
    Share "build.share" Build "Pack the program for others…" ["", "", ""];
    ReadCMake "build.cmake" Build "Read the project again" ["", "", ""];
    CheckProject "build.check-project" Build "Check the whole project" ["", "", ""];
    FindUnused "build.find-unused" Build "Find functions that nothing uses" ["", "", ""];
    LookDeeper "build.look-deeper" Build "Look for deeper mistakes" ["", "", ""];
    NewTest "tests.new" Build "New test…" ["", "", ""];
    NewInput "tests.new-input" Build "New input for a program…" ["", "", ""];
    RunTests "tests.run-all" Build "Run all tests" ["", "", ""];
    RunTestsCovered "tests.run-covered" Build "Run all tests with coverage" ["", "", ""];
    RunFailedTests "tests.run-failed" Build "Run the failed tests again" ["", "", ""];
    RunTestHere "tests.run-here" Build "Run the test at the cursor" ["", "", "ctrl-shift-f10"];
    RunTask "build.task" Build "Run a task…" ["", "", ""];
    RepeatTask "build.repeat-task" Build "Run the last task again" ["", "", ""];
    ChangeTask "build.change-task" Build "Change a task…" ["", "", ""];
    ProjectSettings "project.settings" Build "Settings of this project…" ["", "", ""];
    ProgramOptions "build.options" Build "Arguments and options…" ["", "", ""];

    Debug "debug.start" Debug "Debug" ["f5", "f5", "shift-f9"];
    Continue "debug.continue" Debug "Continue" ["", "", "f9"];
    Record "debug.record" Debug "Record a run step by step" ["", "", ""];
    JoinProgram "debug.join" Debug "Debug a running program…" ["", "", ""];
    PauseProgram "debug.pause" Debug "Pause" ["f6", "f6", ""];
    RestartDebug "debug.restart" Debug "Start again" ["", "ctrl-shift-f5", ""];
    StepOver "debug.over" Debug "Step over" ["f10", "f10", "f8"];
    StepInto "debug.into" Debug "Step into" ["f11", "f11", "f7"];
    StepOut "debug.out" Debug "Step out" ["shift-f11", "shift-f11", "shift-f8"];
    StepInstruction "debug.instruction" Debug "Next instruction" ["", "", ""];
    StepIntoInstruction "debug.into-instruction" Debug "Next instruction, also into a function" ["", "", ""];
    RunToCursor "debug.to-cursor" Debug "Run to the cursor" ["ctrl-f10", "ctrl-f10", "alt-f9"];
    DebugTestHere "tests.debug-here" Debug "Debug the test at the cursor" ["", "", ""];
    ToggleBreakpoint "debug.breakpoint" Debug "Breakpoint" ["f9", "f9", "mod-f8"];
    BreakpointOptions "debug.breakpoint-options" Debug "Breakpoint with a condition…" ["shift-f9", "shift-f9", "mod-shift-f8"];
    StopInFunction "debug.function" Debug "Stop in a function…" ["", "", ""];
    StopAtChange "debug.change" Debug "Stop when this value changes" ["", "", ""];
    RemoveBreakpoints "debug.remove-breakpoints" Debug "Remove all breakpoints" ["", "mod-shift-f9", ""];
    DebugPanel "debug.panel" Debug "Values and breakpoints" ["mod-shift-d", "mod-shift-d", "alt-5"];
    DebugConsole "debug.console" Debug "Debug console" ["mod-shift-y", "mod-shift-y", ""];
    Memory "debug.memory" Debug "Memory" ["", "", ""];
    Drawing "debug.drawing" Debug "Memory as a drawing" ["", "", ""];
    MachineCode "debug.machine-code" Debug "Machine code" ["", "", ""];

    GitPanel "git.panel" Git "Changes" ["mod-shift-g", "ctrl-shift-g", "alt-0"];
    GitHubPanel "github.panel" Git "GitHub" ["", "", ""];
    PullRequests "github.pulls" Git "Pull requests" ["", "", ""];
    Issues "github.issues" Git "Issues" ["", "", ""];
    NewPullRequest "github.new-pull" Git "New pull request…" ["", "", ""];
    NewIssue "github.new-issue" Git "New issue…" ["", "", ""];
    CopyPage "github.copy-page" Git "Copy the address of these lines on GitHub" ["", "", ""];
    Publish "github.publish" Git "Put this project on GitHub…" ["", "", ""];
    Sync "github.sync" Git "Sync with your other computers…" ["", "", ""];
    Commit "git.commit" Git "Commit" ["", "", "mod-k"];
    CommitAndPush "git.commit-and-push" Git "Commit and push" ["", "", "mod-alt-k"];
    Pull "git.pull" Git "Pull" ["", "", "mod-t"];
    Push "git.push" Git "Push" ["", "", "mod-shift-k"];
    Fetch "git.fetch" Git "Look for new commits" ["", "", ""];
    Commits "git.commits" Git "Commits" ["", "", "alt-9"];
    TidyCommits "git.tidy" Git "Tidy up your commits…" ["", "", ""];
    Branches "git.branches" Git "Branches" ["", "", "ctrl-shift-`"];
    NewBranch "git.new-branch" Git "New branch…" ["", "", ""];
    NewBranchBeside "git.new-branch-beside" Git "New branch in a folder of its own…" ["", "", ""];
    CompareCommitted "git.compare" Git "Show what changed in this file" ["", "", ""];
    FileCommits "git.file-commits" Git "Commits of this file" ["", "", ""];
    LineAuthors "git.line-authors" Git "Who wrote each line" ["", "", ""];
    UndoFile "git.undo-file" Git "Undo the changes of this file" ["", "", "mod-alt-z"];
    NextChange "git.next-change" Git "Next change" ["alt-f3", "alt-f3", "ctrl-alt-shift-down"];
    PreviousChange "git.previous-change" Git "Previous change" ["alt-shift-f3", "alt-shift-f3", "ctrl-alt-shift-up"];
    ChooseChange "git.choose-change" Git "Put this change in the next commit" ["", "", ""];
    UndoChange "git.undo-change" Git "Undo this change" ["", "", ""];
    PutAside "git.put-aside" Git "Put all changes aside…" ["", "", ""];
    AddSubmodule "git.add-submodule" Git "Add a repository inside this one…" ["", "", ""];
    SolveConflicts "git.solve-conflicts" Git "Solve conflicts" ["", "", ""];

    RunCell "notebook.run" Notebook "Run cell" ["mod-enter", "mod-enter", "mod-enter"];
    RunCellAndNext "notebook.run-next" Notebook "Run cell and go to the next" ["shift-enter", "shift-enter", "shift-enter"];
    RunThrough "notebook.run-through" Notebook "Run all to this cell" ["", "", ""];
    DebugCell "notebook.debug" Notebook "Debug cell" ["", "", ""];
    AddCodeCell "notebook.add-code" Notebook "Add code below" ["", "", ""];
    AddMarkdownCell "notebook.add-markdown" Notebook "Add Markdown below" ["", "", ""];
    DuplicateCell "notebook.duplicate" Notebook "Duplicate cell" ["", "", ""];
    MoveCellUp "notebook.move-up" Notebook "Move cell up" ["", "", ""];
    MoveCellDown "notebook.move-down" Notebook "Move cell down" ["", "", ""];
    DeleteCell "notebook.delete" Notebook "Delete cell" ["", "", ""];
    RestoreCell "notebook.undo-delete" Notebook "Undo delete" ["", "", ""];
    ClearOutputs "notebook.clear-outputs" Notebook "Clear outputs" ["", "", ""];
    SaveAsSource "notebook.save-source" Notebook "Save as a source file…" ["", "", ""];
    RestartNotebook "notebook.restart" Notebook "Restart and forget the variables" ["", "", ""];

    Tutorial "help.tutorial" Help "Source file tutorial" ["", "", ""];
    NotebookTutorial "help.notebook-tutorial" Help "Notebook tutorial" ["", "", ""];
    Tour "help.tour" Help "Guided tour" ["", "", ""];
    Setup "help.setup" Help "Set up C and C++…" ["", "", ""];
    Shortcuts "help.shortcuts" Help "Shortcuts" ["", "", ""];
    LookForUpdates "help.updates" Help "Look for a new version" ["", "", ""];
    Licenses "help.licenses" Help "Licenses" ["", "", ""];
    News "help.news" Help "What's new" ["", "", ""];
    About "help.about" Help "About Clover Notebook" ["", "", ""];
}

impl Command {
    pub fn find(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|command| command.id() == id)
    }
}
