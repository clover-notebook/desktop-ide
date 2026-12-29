//! The menus at the top: a few things in each, and the rest one step further.

use clover_settings::commands::{Command, Group};
use clover_words::{msg, t};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{prelude::*, *};

use super::{Workbench, is_on};
use crate::github;
use crate::look::zoom;
use crate::preferences::Do;
use crate::widgets::menu_item;

/// More than this fills the screen of a laptop. A test counts.
#[cfg(test)]
const MOST_ROWS: usize = 14;

actions!(menus, [Unavailable]);

pub enum Entry {
    Line,
    Do(Command),
    /// A command under a name that says more at this moment.
    Named(Command, &'static str),
    More(&'static str, Vec<Entry>),
}

/// What decides which entries make sense.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub is_signed_in: bool,
    pub has_repository: bool,
}

impl Global for Facts {}

impl Facts {
    /// Commands that need a repository and nothing to explain why there is none.
    fn allows(self, command: Command) -> bool {
        use Command::*;
        let needs_none = matches!(
            command,
            GitPanel | GitHubPanel | PullRequests | Issues | Publish | Sync
        );
        self.has_repository || command.group() != Group::Git || needs_none
    }

    fn allow(self, entry: &Entry) -> bool {
        match entry {
            Entry::Line => true,
            Entry::Do(command) | Entry::Named(command, _) => self.allows(*command),
            Entry::More(_, entries) => entries
                .iter()
                .any(|entry| !matches!(entry, Entry::Line) && self.allow(entry)),
        }
    }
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
pub fn menus(facts: Facts) -> Vec<(Group, Vec<Entry>)> {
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
        more(msg("Open from elsewhere"), entries![OpenZip, OpenLink]),
        CloseFolder,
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
                PreviousTab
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
                ChangeParameters,
                MoveCode,
                Line,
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
        Line,
        more(
            msg("Show this file as"),
            entries![ShowPage, ShowBoth, Blocks, ShowBytes]
        ),
        more(
            msg("Compare"),
            entries![CompareFile, CompareClipboard, CompareSaved]
        ),
        SplitEditor,
        FocusMode,
        Line,
        ChooseTheme,
        more(
            msg("Editor"),
            entries![ToggleWrap, ToggleMinimap, FoldAll, UnfoldAll]
        ),
        more(msg("Size"), entries![ZoomIn, ZoomOut, ZoomReset]),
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
            entries![RunChecked, RunRaces, RunCovered, RunProfiled, RunBoxed]
        ),
        Stop,
        Line,
        BuildOnly,
        BuildAll,
        more(msg("Find mistakes"), entries![CheckProject, LookDeeper]),
        Line,
        more(
            msg("Tests"),
            entries![
                RunTests,
                RunTestHere,
                RunFailedTests,
                RunTestsCovered,
                Line,
                NewTest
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
            entries![PutAside, SolveConflicts, AddSubmodule]
        ),
        Line,
    ];
    git.push(match facts.is_signed_in {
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
    let facts = workbench.read(cx).facts(cx);
    // Where the window has no room for a menu, it scrolls.
    let room = window.viewport_size().height - px(60. * zoom(cx));
    let is_long = entries.len() > 8;
    let menu = if is_long { menu.max_h(room) } else { menu };
    entries.into_iter().fold(menu, |menu, entry| {
        let is_allowed = facts.allow(&entry);
        let (command, name) = match entry {
            Entry::Line => return menu.separator(),
            Entry::More(name, _) if !is_allowed => {
                return menu.item(menu_item(t(name)).disabled(true));
            }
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
                .disabled(!is_allowed)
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
    let others = menus(facts)
        .into_iter()
        .map(|(group, entries)| of_system(group.label(), entries, facts));
    cx.set_menus(std::iter::once(app).chain(others).collect::<Vec<_>>());
}

fn of_system(name: &'static str, entries: Vec<Entry>, facts: Facts) -> Menu {
    let item = |entry: Entry| {
        let is_allowed = facts.allow(&entry);
        let (command, name) = match entry {
            Entry::Line => return MenuItem::separator(),
            Entry::More(name, entries) if is_allowed => {
                return MenuItem::submenu(of_system(t(name), entries, facts));
            }
            // A Mac asks the app again whether an entry can be used, and only looks at whether
            // anything answers its action.
            Entry::More(name, _) => return MenuItem::action(t(name), Unavailable).disabled(true),
            Entry::Do(command) => (command, command.label()),
            Entry::Named(command, name) => (command, t(name)),
        };
        match is_allowed {
            true => MenuItem::action(name, Do(command)),
            false => MenuItem::action(name, Unavailable).disabled(true),
        }
    };
    Menu {
        name: name.into(),
        items: entries.into_iter().map(item).collect(),
        disabled: false,
    }
}

impl Workbench {
    pub(super) fn facts(&self, cx: &App) -> Facts {
        Facts {
            is_signed_in: *self.github.read(cx).state() == github::State::SignedIn,
            has_repository: self.git.read(cx).is_ready(),
        }
    }

    /// Call it when one of the facts may have changed.
    pub(super) fn follow_facts(&self, cx: &mut App) {
        let facts = self.facts(cx);
        if cx.try_global::<Facts>() != Some(&facts) {
            cx.set_global(facts);
            show_system_menus(cx);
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

    const EVERYTHING: Facts = Facts {
        is_signed_in: true,
        has_repository: true,
    };

    #[test]
    fn every_command_is_in_one_menu() {
        let all: Vec<_> = (menus(EVERYTHING).iter())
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
        for (group, entries) in menus(EVERYTHING) {
            check(group.label(), &entries);
        }
    }

    #[test]
    fn github_waits_for_an_account() {
        let git = |facts| {
            let all = menus(facts).into_iter();
            let git = all.filter(|(group, _)| *group == Group::Git);
            git.flat_map(|(_, entries)| commands(&entries))
                .collect::<Vec<_>>()
        };
        let before = git(Facts::default());
        assert!(!before.contains(&Command::PullRequests));
        assert!(before.contains(&Command::GitHubPanel));
        assert!(git(EVERYTHING).contains(&Command::PullRequests));
        assert!(!Facts::default().allows(Command::Commit));
        assert!(Facts::default().allows(Command::GitPanel));
        assert!(Facts::default().allows(Command::Save));
    }
}
