//! The menus at the top: a few things in each, and the rest one step further.

use clover_settings::commands::{Command, Group};
use clover_words::{msg, t};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{prelude::*, *};

use super::facts::{Fact, Facts};
use super::{Workbench, is_on};
use crate::look::zoom;
use crate::preferences::Do;
use crate::widgets::menu_item;

/// More than this fills the screen of a laptop. A test counts.
#[cfg(test)]
const MOST_ROWS: usize = 14;

pub enum Entry {
    Line,
    Do(Command),
    /// A command under a name that says more at this moment.
    Named(Command, &'static str),
    More(&'static str, Vec<Entry>),
}

/// The entries that can be used now. Lines only stay between two of them, and a submenu
/// with a single entry becomes that entry.
fn usable(entries: Vec<Entry>, facts: Facts) -> Vec<Entry> {
    let mut kept: Vec<Entry> = Vec::new();
    let mut has_line = false;
    for entry in entries {
        let entry = match entry {
            Entry::Line => {
                has_line = !kept.is_empty();
                continue;
            }
            Entry::More(name, entries) => {
                let mut entries = usable(entries, facts);
                match entries.len() {
                    0 => continue,
                    1 => entries.remove(0),
                    _ => Entry::More(name, entries),
                }
            }
            Entry::Do(command) | Entry::Named(command, _) if !facts.allows(command) => continue,
            entry => entry,
        };
        if std::mem::take(&mut has_line) {
            kept.push(Entry::Line);
        }
        kept.push(entry);
    }
    kept
}

/// The menus as people see them: without anything that they can't use.
pub fn usable_menus(facts: Facts) -> Vec<(Group, Vec<Entry>)> {
    let all = menus(facts.has(Fact::SignedIn)).into_iter();
    let usable = all.map(|(group, entries)| (group, usable(entries, facts)));
    usable.filter(|(_, entries)| !entries.is_empty()).collect()
}

macro_rules! entries {
    ($($entry:expr),+ $(,)?) => { vec![$(Entry::from($entry)),+] };
}

impl From<Command> for Entry {
    fn from(command: Command) -> Self {
        Self::Do(command)
    }
}

/// A submenu.
fn more(name: &'static str, entries: Vec<Entry>) -> Entry {
    Entry::More(name, entries)
}

/// All menus, in the order of the bar. Every command is in one of them.
fn menus(is_signed_in: bool) -> Vec<(Group, Vec<Entry>)> {
    use Command::*;
    use Entry::Line;
    let mut file = entries![
        NewFile,
        NewProject,
        more(
            msg("New"),
            entries![NewNotebook, NewCppNotebook, NewCode, NewFolder]
        ),
        Line,
        OpenFile,
        OpenFolder,
        more(
            msg("Open from elsewhere"),
            entries![OpenZip, OpenLink, BringBack]
        ),
        Together,
        Line,
        Save,
        SaveAs,
        SaveAll,
        more(
            msg("Export and print"),
            entries![Print, PrintDesign, Line, ExportPage, SaveZip, CopyLink]
        ),
        Line,
        more(
            msg("Tabs||menu"),
            entries![
                CloseTab,
                CloseAllTabs,
                ReopenTab,
                PinTab,
                Line,
                NextTab,
                PreviousTab,
                Line,
                CloseFolder
            ]
        ),
    ];
    // A Mac has these in the menu with the name of the app.
    if !cfg!(target_os = "macos") {
        file.extend(entries![Line, Settings, Quit]);
    }
    let edit = entries![
        Undo,
        Redo,
        PasteEarlier,
        Line,
        Find,
        FindNext,
        FindPrevious,
        FindInFiles,
        Line,
        Rename,
        ShowFixes,
        Format,
        more(
            msg("Refactor"),
            entries![
                ExtractFunction,
                ExtractVariable,
                InlineVariable,
                CreateFunction,
                WriteMembers,
                ChangeParameters,
                ChangeColor,
                MoveCode,
                Line,
                TidyIncludes,
                DocumentFunction,
            ]
        ),
        Line,
        more(
            msg("While you type"),
            entries![
                Complete,
                ShowParameters,
                Explain,
                Line,
                ToggleSpelling,
                ToggleVim
            ]
        ),
        more(
            msg("Snippets"),
            entries![InsertSnippet, Surround, NewSnippet]
        ),
        more(
            msg("Macros"),
            entries![RecordMacro, PlayMacro, PlayMacroOften]
        ),
    ];
    let selection = entries![
        GrowSelection,
        ShrinkSelection,
        SelectNext,
        SelectEverywhere,
        MatchingBracket,
        Line,
        ToggleComment,
        BlockComment,
        Line,
        more(
            msg("Lines"),
            entries![
                FinishLine,
                DuplicateLine,
                MoveLineUp,
                MoveLineDown,
                DeleteLine,
                JoinLines,
                SortLines,
                Line,
                ChangeCase,
            ]
        ),
    ];
    let view = entries![
        Palette,
        Line,
        ToggleSidebar,
        ToggleTerminal,
        Problems,
        more(
            msg("Panels"),
            entries![
                NextPart,
                PreviousPart,
                Line,
                Outline,
                Tests,
                Libraries,
                Todo,
                Bookmarks,
                History,
                Line,
                Coverage,
                ClearCoverage,
                Profiler,
                ClearProfile,
                Line,
                NewTerminal,
                TerminalWindow,
            ]
        ),
        CodeMap,
        ProjectNumbers,
        Line,
        more(
            msg("Show this file as"),
            entries![ShowPage, ShowBoth, Blocks, Assembly, ShowBytes]
        ),
        more(
            msg("Compare"),
            entries![CompareFile, CompareClipboard, CompareSaved, CompareFolders]
        ),
        SplitEditor,
        FocusMode,
        Line,
        ChooseTheme,
        more(
            msg("Editor"),
            entries![ToggleWrap, ToggleMinimap, FoldAll, UnfoldAll]
        ),
        more(
            msg("Size"),
            entries![ZoomIn, ZoomOut, ZoomReset, Line, FullScreen]
        ),
    ];
    let go = entries![
        GoToFile,
        GoToLine,
        GoToName,
        GoToNameInProject,
        Line,
        GoToDefinition,
        PeekDefinition,
        FindReferences,
        SwitchHeader,
        more(
            msg("More about this name"),
            entries![
                GoToType,
                GoToImplementations,
                CallHierarchy,
                TypeHierarchy,
                TypeLayout,
                ExplainMacro,
                Line,
                IncludeHierarchy,
            ]
        ),
        Line,
        NextProblem,
        PreviousProblem,
        more(
            msg("Bookmarks"),
            entries![ToggleBookmark, NoteBookmark, NextBookmark, PreviousBookmark]
        ),
        Line,
        Back,
        Forward,
    ];
    let build = entries![
        Run,
        more(
            msg("Other ways to run"),
            entries![
                TryFunction,
                RunChecked,
                RunRaces,
                RunCovered,
                RunProfiled,
                RunMemory,
                RunTimed,
                CompareLevels,
                RunBoxed,
                Line,
                RunOnSave
            ]
        ),
        Stop,
        Line,
        BuildOnly,
        BuildAll,
        Share,
        more(
            msg("Find mistakes"),
            entries![CheckProject, LookDeeper, FindUnused]
        ),
        Line,
        more(
            msg("Tests"),
            entries![
                RunTests,
                RunTestHere,
                RunFailedTests,
                RunTestsCovered,
                Line,
                NewTest,
                NewInput
            ]
        ),
        more(msg("Tasks"), entries![RunTask, RepeatTask, ChangeTask]),
        Line,
        ProgramOptions,
        ProjectSettings,
        more(msg("Project"), entries![CleanBuild, ReadCMake, AddLibrary]),
    ];
    let debug = entries![
        Debug,
        more(
            msg("Other ways to debug"),
            entries![Record, DebugTestHere, JoinProgram]
        ),
        Continue,
        PauseProgram,
        RestartDebug,
        Line,
        StepOver,
        StepInto,
        StepOut,
        RunToCursor,
        Line,
        ToggleBreakpoint,
        more(
            msg("Other places to stop"),
            entries![
                BreakpointOptions,
                StopInFunction,
                StopAtChange,
                Line,
                RemoveBreakpoints
            ]
        ),
        Line,
        DebugPanel,
        more(
            msg("Inside the program"),
            entries![
                DebugConsole,
                Drawing,
                Memory,
                MachineCode,
                Line,
                StepInstruction,
                StepIntoInstruction,
            ]
        ),
    ];
    let mut git = entries![
        GitPanel,
        Commit,
        CommitAndPush,
        Line,
        Pull,
        Push,
        Fetch,
        Line,
        Commits,
        more(
            msg("Branches"),
            entries![Branches, NewBranch, NewBranchBeside]
        ),
        more(
            msg("This file"),
            entries![
                CompareCommitted,
                FileCommits,
                LineAuthors,
                UndoFile,
                Line,
                NextChange,
                PreviousChange,
                ChooseChange,
                UndoChange,
            ]
        ),
        more(
            msg("More"),
            entries![TidyCommits, PutAside, SolveConflicts, AddSubmodule]
        ),
        Line,
    ];
    git.push(match is_signed_in {
        true => more(
            "GitHub",
            entries![
                GitHubPanel,
                PullRequests,
                Issues,
                Line,
                NewPullRequest,
                NewIssue,
                CopyPage,
                Line,
                Publish,
                Sync,
            ],
        ),
        false => Entry::Named(GitHubPanel, msg("Sign in to GitHub")),
    });
    let notebook = entries![
        RunCell,
        RunCellAndNext,
        RunThrough,
        DebugCell,
        Line,
        AddCodeCell,
        AddMarkdownCell,
        more(
            msg("Cell"),
            entries![
                DuplicateCell,
                MoveCellUp,
                MoveCellDown,
                Line,
                DeleteCell,
                RestoreCell
            ]
        ),
        Line,
        ClearOutputs,
        RestartNotebook,
        SaveAsSource,
    ];
    let help = entries![
        Tutorial,
        NotebookTutorial,
        Tour,
        Setup,
        Shortcuts,
        Line,
        News,
        LookForUpdates,
        Licenses,
        About,
    ];
    vec![
        (Group::File, file),
        (Group::Edit, edit),
        (Group::Selection, selection),
        (Group::View, view),
        (Group::Go, go),
        (Group::Build, build),
        (Group::Debug, debug),
        (Group::Git, git),
        (Group::Notebook, notebook),
        (Group::Help, help),
    ]
}

/// The menu that opens in the window.
pub fn filled(
    menu: PopupMenu,
    entries: Vec<Entry>,
    workbench: &Entity<Workbench>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    // Where the window has no room for a menu, it scrolls.
    let room = window.viewport_size().height - px(60. * zoom(cx));
    let is_long = entries.len() > 8;
    let menu = if is_long { menu.max_h(room) } else { menu };
    entries.into_iter().fold(menu, |menu, entry| {
        let (command, name) = match entry {
            Entry::Line => return menu.separator(),
            Entry::More(name, entries) => {
                let workbench = workbench.clone();
                let entries = std::cell::Cell::new(entries);
                return menu.submenu(t(name), window, cx, move |menu, window, cx| {
                    filled(menu, entries.take(), &workbench, window, cx)
                });
            }
            Entry::Do(command) => (command, command.label()),
            Entry::Named(command, name) => (command, t(name)),
        };
        menu.item(
            menu_item(name)
                .checked(is_on(workbench.read(cx), command, cx))
                .action(Box::new(Do(command))),
        )
    })
}

/// The menus of the system, which a Mac shows at the top of the screen.
pub fn show_system_menus(cx: &mut App) {
    let facts = cx.try_global::<Facts>().copied().unwrap_or_default();
    // The first menu of a Mac has the name of the app.
    let app = Menu {
        name: "Clover Notebook".into(),
        items: vec![
            MenuItem::action(Command::About.label(), Do(Command::About)),
            MenuItem::separator(),
            MenuItem::action(Command::Settings.label(), Do(Command::Settings)),
            MenuItem::separator(),
            MenuItem::action(t("Quit Clover Notebook"), Do(Command::Quit)),
        ],
        disabled: false,
    };
    let others = usable_menus(facts)
        .into_iter()
        .map(|(group, entries)| of_system(group.label(), entries));
    cx.set_menus(std::iter::once(app).chain(others).collect::<Vec<_>>());
}

fn of_system(name: &'static str, entries: Vec<Entry>) -> Menu {
    let item = |entry: Entry| match entry {
        Entry::Line => MenuItem::separator(),
        Entry::More(name, entries) => MenuItem::submenu(of_system(t(name), entries)),
        Entry::Do(command) => MenuItem::action(command.label(), Do(command)),
        Entry::Named(command, name) => MenuItem::action(t(name), Do(command)),
    };
    Menu {
        name: name.into(),
        items: entries.into_iter().map(item).collect(),
        disabled: false,
    }
}

impl Workbench {
    /// The menus of the system change only when one of the facts did.
    pub(super) fn follow_facts(facts: Facts, cx: &mut App) {
        if cx.try_global::<Facts>() != Some(&facts) {
            cx.defer(move |cx| {
                cx.set_global(facts);
                show_system_menus(cx);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn commands(entries: &[Entry]) -> Vec<Command> {
        let each = |entry: &Entry| match entry {
            Entry::Line => Vec::new(),
            Entry::Do(command) | Entry::Named(command, _) => vec![*command],
            Entry::More(_, entries) => commands(entries),
        };
        entries.iter().flat_map(each).collect()
    }

    #[test]
    fn every_command_is_in_one_menu() {
        let all: Vec<_> = (menus(true).iter())
            .flat_map(|(_, entries)| commands(entries))
            .collect();
        for &command in Command::ALL {
            let count = all.iter().filter(|&&other| other == command).count();
            // A Mac has these two beside the others.
            let is_apart =
                cfg!(target_os = "macos") && matches!(command, Command::Settings | Command::Quit);
            assert_eq!(count, usize::from(!is_apart), "{}", command.id());
        }
    }

    #[test]
    fn no_menu_is_long() {
        fn check(name: &str, entries: &[Entry]) {
            let rows = entries.iter().filter(|it| !matches!(it, Entry::Line));
            assert!(rows.count() <= MOST_ROWS, "{name}");
            for entry in entries {
                if let Entry::More(name, entries) = entry {
                    check(name, entries);
                }
            }
        }
        for (group, entries) in menus(true) {
            check(group.label(), &entries);
        }
    }

    #[test]
    fn only_shows_what_can_be_used() {
        let nothing = usable_menus(Facts::default());
        let groups: Vec<_> = nothing.iter().map(|(group, _)| *group).collect();
        assert!(!groups.contains(&Group::Selection) && !groups.contains(&Group::Notebook));
        let shown: Vec<_> = nothing.iter().flat_map(|(_, it)| commands(it)).collect();
        assert!(shown.contains(&Command::NewFile) && shown.contains(&Command::GitHubPanel));
        assert!(!shown.contains(&Command::Save) && !shown.contains(&Command::PullRequests));
        assert!(shown.iter().all(|&it| Facts::default().allows(it)));

        let all = usable_menus(Facts::EVERYTHING);
        let count = all.iter().flat_map(|(_, it)| commands(it)).count();
        assert!(count + 2 >= Command::ALL.len());
    }

    #[test]
    fn lines_are_only_between_entries() {
        fn check(entries: &[Entry]) {
            let is_line = |entry: Option<&Entry>| matches!(entry, Some(Entry::Line));
            assert!(!is_line(entries.first()) && !is_line(entries.last()));
            for pair in entries.windows(2) {
                assert!(!is_line(pair.first()) || !is_line(pair.last()));
            }
            for entry in entries {
                if let Entry::More(_, entries) = entry {
                    assert!(entries.len() > 1);
                    check(entries);
                }
            }
        }
        for facts in [Facts::default(), Facts::EVERYTHING] {
            for (_, entries) in usable_menus(facts) {
                check(&entries);
            }
        }
    }
}
