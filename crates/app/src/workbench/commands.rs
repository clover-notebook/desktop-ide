//! What every command does.

use std::path::{Path, PathBuf};

use clover_settings::commands::Command;
use clover_toolchain::language::{self, Language};
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input;
use gpui_kit::{prelude::*, *};

use super::refactoring::Change;
use super::run::Goal;
use super::{Panel, Side, Tab, Workbench};
use crate::ask::{self, tell};
use crate::code::{Origin, explain_at_cursor};
use crate::edits;
use crate::look::{look, u, zoom};
use crate::pages::Shown;
use crate::palette::Mode;
use crate::places;
use crate::preferences::{change, settings};
use crate::settings_view::Page;
use crate::setup;
use crate::widgets::{column, logo, paragraph, row, text};

/// The other file of a pair such as `list.c` and `list.h`: the one beside it
/// first, then one anywhere in the project.
fn counterpart(path: &Path, files: &[PathBuf]) -> Option<PathBuf> {
    let from_source = language::of_source(path).is_some();
    let fits = |other: &&PathBuf| {
        other.file_stem() == path.file_stem()
            && if from_source {
                language::is_header(other)
            } else {
                language::of_source(other).is_some()
            }
    };
    let found: Vec<_> = files.iter().filter(fits).collect();
    let beside = found.iter().find(|other| other.parent() == path.parent());
    beside.or(found.first()).map(|&other| other.clone())
}

impl Workbench {
    pub(super) fn run_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) && command != Command::Quit {
            crate::ask::come_forward(window, cx);
            return;
        }
        self.leave_tour_for(command, window, cx);
        if self.explain_missing_panel(command, window, cx) {
            return;
        }
        if command == Command::Find && self.find_in_terminal(window, cx) {
            return;
        }
        if self.run_apart(command, window, cx) {
            cx.notify();
            return;
        }
        if self.run_in_blocks(command, window, cx) {
            return;
        }
        if self.leave_page_for(command, window, cx) {
            return;
        }
        match command {
            Command::NewFile if self.folder.is_some() => {
                self.show_side(Side::Files, cx);
                self.explorer
                    .update(cx, |explorer, cx| explorer.new_file(window, cx));
            }
            Command::NewFile => self.new_program(false, window, cx),
            Command::NewCode => self.new_code(None, window, cx),
            Command::NewTest => self.new_test(window, cx),
            Command::NewInput => self.new_input(window, cx),
            Command::NewNotebook => self.new_untitled("ccnb", "", window, cx),
            Command::NewCppNotebook => self.new_untitled("cppcnb", "", window, cx),
            Command::CompareFolders => {
                if let Some(folder) = self.folder.clone() {
                    self.choose_other_folder(folder, window, cx);
                }
            }
            Command::CompareFile | Command::CompareClipboard | Command::CompareSaved => {
                self.run_compare_command(command, window, cx);
            }
            Command::InsertSnippet | Command::Surround | Command::NewSnippet => {
                self.run_snippet_command(command, window, cx);
            }
            Command::RunTask | Command::RepeatTask | Command::ChangeTask => {
                self.run_task_command(command, window, cx);
            }
            Command::RecordMacro | Command::PlayMacro | Command::PlayMacroOften => {
                self.run_macro_command(command, window, cx);
            }
            Command::OpenLink => self.ask_link(window, cx),
            Command::CopyLink | Command::CopyPage => self.run_link_command(command, window, cx),
            Command::OpenZip | Command::SaveZip => self.run_zip_command(command, window, cx),
            Command::NewProject => self.new_project(window, cx),
            Command::NewFolder if self.folder.is_some() => {
                self.show_side(Side::Files, cx);
                self.explorer
                    .update(cx, |explorer, cx| explorer.new_folder(window, cx));
            }
            Command::NewFolder => tell(t("Open a folder first."), window, cx),
            Command::OpenFile => self.ask_for_path(false, window, cx),
            Command::OpenFolder => self.ask_for_path(true, window, cx),
            Command::Save => {
                if let Some(document) = self.active_document() {
                    self.save(&document, window, cx);
                }
            }
            Command::SaveAs => {
                if let Some(document) = self.active_document() {
                    self.save_as(document, false, window, cx);
                }
            }
            Command::SaveAll => {
                for document in self.documents() {
                    let read = document.read(cx);
                    if read.dirty && !read.untitled {
                        self.save(&document, window, cx);
                    }
                }
            }
            Command::CloseTab => {
                let (pane, tab) = (self.pane, self.panes[self.pane].active);
                self.close_tab(pane, tab, window, cx);
            }
            Command::ReopenTab => self.reopen_tab(window, cx),
            Command::BringBack => self.choose_deleted(window, cx),
            Command::FullScreen => window.toggle_fullscreen(),
            Command::Together => self.show_together(None, window, cx),
            Command::CloseFolder => self.close_folder(window, cx),
            Command::Settings => self.open_settings(Page::Appearance, window, cx),
            Command::Rename if self.explorer.focus_handle(cx).contains_focused(window, cx) => {
                self.explorer
                    .update(cx, |explorer, cx| explorer.rename_selected(window, cx));
            }
            Command::Tour => self.start_tour(window, cx),
            Command::Tutorial => self.open_tutorial(window, cx),
            Command::NotebookTutorial => self.open_notebook_tutorial(window, cx),
            Command::Setup => {
                let language = self
                    .active_document()
                    .map(|document| document.read(cx).language);
                let language = match language {
                    Some("cpp") => Language::Cpp,
                    _ => Language::C,
                };
                setup::open(language, window, cx);
            }
            Command::Shortcuts => self.open_settings(Page::Shortcuts, window, cx),
            Command::Quit => {
                self.before_closing(cx);
                cx.quit();
            }

            Command::Undo => self.pass_to_editor(Box::new(input::Undo), window, cx),
            Command::Redo => self.pass_to_editor(Box::new(input::Redo), window, cx),
            Command::Find => {
                let notebook = self
                    .active_document()
                    .and_then(|document| document.read(cx).notebook().cloned());
                if let Some(notebook) = notebook {
                    notebook.update(cx, |notebook, cx| notebook.open_finder(window, cx));
                    return cx.notify();
                }
                if let Some(editor) = self
                    .active_document()
                    .and_then(|document| document.read(cx).editor_in_use(cx))
                {
                    editor.update(cx, |editor, cx| {
                        editor.focus(window, cx);
                        editor.open_search(true, cx);
                    });
                }
            }
            Command::FindNext => self.find_again(true, window, cx),
            Command::FindPrevious => self.find_again(false, window, cx),
            Command::FindInFiles => {
                let chosen = self.selected_text(cx);
                self.is_searching = true;
                self.focus_mode = false;
                self.search
                    .update(cx, |search, cx| search.focus(chosen, window, cx));
            }
            Command::ToggleComment => {
                if let Some(document) = self.active_document() {
                    let sign = document.read(cx).comment_sign();
                    self.edit(window, cx, |text, at| {
                        Some(edits::toggle_comment(text, at, sign))
                    });
                }
            }
            Command::GrowSelection
            | Command::ShrinkSelection
            | Command::SelectNext
            | Command::SelectEverywhere
            | Command::MatchingBracket
            | Command::DeleteLine
            | Command::FinishLine
            | Command::JoinLines
            | Command::SortLines
            | Command::ChangeCase
            | Command::BlockComment
            | Command::FoldAll
            | Command::UnfoldAll => self.run_selection_command(command, window, cx),
            Command::DuplicateLine => {
                self.edit(window, cx, |text, at| Some(edits::duplicate(text, at)))
            }
            Command::MoveLineUp => {
                self.edit(window, cx, |text, at| edits::move_lines(text, at, false))
            }
            Command::MoveLineDown => {
                self.edit(window, cx, |text, at| edits::move_lines(text, at, true))
            }

            Command::Palette => self.open_palette(Mode::Everything, window, cx),
            Command::GoToFile => self.open_palette(Mode::Files, window, cx),
            Command::GoToName => self.open_palette(Mode::Names, window, cx),
            Command::GoToNameInProject => self.open_palette(Mode::ProjectNames, window, cx),
            Command::GoToLine => self.open_palette(Mode::Line, window, cx),
            Command::ChooseTheme => self.open_palette(Mode::Themes, window, cx),
            Command::ToggleSidebar => {
                self.side = if self.visible_side(self.facts(cx)).is_some() {
                    None
                } else {
                    Some(Side::Files)
                };
                self.focus_mode = false;
                if self.side.is_none() {
                    self.focus_editor(window, cx);
                }
            }
            Command::ToggleTerminal if self.panel == Some(Panel::Terminal) => {
                self.panel = None;
                self.focus_editor(window, cx);
            }
            Command::ToggleTerminal if self.terminals.is_empty() => self.new_terminal(window, cx),
            Command::ToggleTerminal => self.reveal_terminal(window, cx),
            Command::Problems if self.panel == Some(Panel::Problems) => {
                self.panel = None;
                self.focus_editor(window, cx);
            }
            Command::Problems => self.show_panel(Panel::Problems, cx),
            Command::Coverage if self.panel == Some(Panel::Coverage) => {
                self.panel = None;
                self.focus_editor(window, cx);
            }
            Command::Coverage => self.show_panel(Panel::Coverage, cx),
            Command::ClearCoverage => {
                self.forget_coverage(cx);
                if self.panel == Some(Panel::Coverage) {
                    self.panel = None;
                    self.focus_editor(window, cx);
                }
            }
            Command::Profiler if self.panel == Some(Panel::Profiler) => {
                self.panel = None;
                self.focus_editor(window, cx);
            }
            Command::Profiler => self.show_panel(Panel::Profiler, cx),
            Command::ClearProfile => {
                self.forget_profile(cx);
                if self.panel == Some(Panel::Profiler) {
                    self.panel = None;
                    self.focus_editor(window, cx);
                }
            }
            Command::Outline if self.side == Some(Side::Outline) => {
                self.side = None;
                self.focus_editor(window, cx);
            }
            Command::Outline => self.show_side(Side::Outline, cx),
            Command::Todo if self.side == Some(Side::Todo) => {
                self.side = None;
                self.focus_editor(window, cx);
            }
            Command::Todo => self.show_side(Side::Todo, cx),
            Command::History if self.side == Some(Side::History) => {
                self.side = None;
                self.focus_editor(window, cx);
            }
            Command::History => self.show_side(Side::History, cx),
            Command::Libraries => self.open_libraries(None, window, cx),
            Command::AddLibrary => self.ask_for_own_library(window, cx),
            Command::NewTerminal => self.new_terminal(window, cx),
            Command::TerminalWindow => self.move_terminals(window, cx),
            Command::ShowPage => self.toggle_page(Shown::Page, window, cx),
            Command::ShowBoth => self.toggle_page(Shown::Both, window, cx),
            Command::ShowBytes => self.toggle_bytes(window, cx),
            Command::SplitEditor => self.split(window, cx),
            Command::ToggleWrap => change(cx, |values| values.editor.wrap ^= true),
            Command::DocumentFunction => self.document_function(window, cx),
            Command::ToggleSpelling => change(cx, |values| values.spelling.check ^= true),
            Command::ToggleVim => change(cx, |values| values.editor.vim ^= true),
            Command::ToggleMinimap => change(cx, |values| values.editor.minimap ^= true),
            Command::ZoomIn | Command::ZoomOut | Command::ZoomReset => {
                let steps = match command {
                    Command::ZoomIn => 1,
                    Command::ZoomOut => -1,
                    _ => 0,
                };
                let zoom = settings(cx).zoomed(steps);
                change(cx, |values| values.appearance.zoom = zoom);
            }
            Command::NextPart => self.go_to_part(true, window, cx),
            Command::PreviousPart => self.go_to_part(false, window, cx),
            Command::FocusMode => {
                self.focus_mode ^= true;
                self.focus_editor(window, cx);
            }

            Command::SwitchHeader => {
                let Some(document) = self.active_document() else {
                    return;
                };
                let path = document.read(cx).path.clone();
                let beside = path.parent().map(std::fs::read_dir).and_then(Result::ok);
                let beside = beside
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.path());
                let files: Vec<_> = self.files.iter().cloned().chain(beside).collect();
                match counterpart(&path, &files) {
                    Some(other) => drop(self.open_file(&other, window, cx)),
                    None => tell(
                        t("This file has no source or header with the same name."),
                        window,
                        cx,
                    ),
                }
            }
            Command::Back => self.travel(true, window, cx),
            Command::Forward => self.travel(false, window, cx),
            Command::NextTab | Command::PreviousTab => {
                let pane = &self.panes[self.pane];
                let count = pane.tabs.len();
                if count > 1 {
                    let step = if command == Command::NextTab {
                        1
                    } else {
                        count - 1
                    };
                    self.activate(self.pane, (pane.active + step) % count, window, cx);
                }
            }
            Command::Bookmarks
            | Command::ToggleBookmark
            | Command::NoteBookmark
            | Command::NextBookmark
            | Command::PreviousBookmark => self.run_bookmark_command(command, window, cx),
            Command::NextProblem => self.next_problem(false, window, cx),
            Command::PreviousProblem => self.next_problem(true, window, cx),
            Command::CloseAllTabs => self.close_tabs(window, cx),
            Command::PinTab => self.pin_tab(self.pane, self.panes[self.pane].active, cx),
            Command::PasteEarlier => self.paste_earlier(window, cx),

            Command::Run => {
                self.rerun.is_starting = false;
                self.run(Goal::Run, window, cx)
            }
            Command::RunOnSave => self.toggle_rerun(window, cx),
            Command::RunChecked => self.run(Goal::RunChecked, window, cx),
            Command::RunRaces => self.run(Goal::RunRaces, window, cx),
            Command::RunCovered => self.run(Goal::RunCovered, window, cx),
            Command::RunTimed => self.run_timed(window, cx),
            Command::CompareLevels => self.compare_levels(window, cx),
            Command::RunMemory => self.run(Goal::RunMemory, window, cx),
            Command::RunProfiled => self.run(Goal::RunProfiled, window, cx),
            Command::RunBoxed => self.run(Goal::RunBoxed, window, cx),
            Command::BuildOnly => self.run(Goal::Build, window, cx),
            Command::Stop => self.stop(cx),
            Command::CleanBuild => self.clean_build(window, cx),
            Command::Share => self.run(Goal::Share, window, cx),
            Command::BuildAll => self.build_all(window, cx),
            Command::CheckProject => self.check_project(window, cx),
            Command::TryFunction => self.try_function(window, cx),
            Command::FindUnused => self.find_unused(window, cx),
            Command::LookDeeper => self.look_deeper(window, cx),
            Command::ReadCMake => self.read_project(window, cx),
            Command::ProgramOptions => self.program_options(window, cx),
            Command::ProjectSettings => self.project_settings(window, cx),
            Command::Debug
            | Command::Continue
            | Command::PauseProgram
            | Command::RestartDebug
            | Command::StepOver
            | Command::StepInto
            | Command::StepOut
            | Command::RunToCursor
            | Command::ToggleBreakpoint
            | Command::BreakpointOptions
            | Command::Record
            | Command::Drawing
            | Command::JoinProgram
            | Command::StopInFunction
            | Command::StopAtChange
            | Command::RemoveBreakpoints
            | Command::DebugPanel
            | Command::StepInstruction
            | Command::StepIntoInstruction
            | Command::Memory
            | Command::MachineCode
            | Command::DebugConsole => self.run_debug_command(command, window, cx),
            Command::Tests
            | Command::RunTests
            | Command::RunTestsCovered
            | Command::RunFailedTests
            | Command::RunTestHere
            | Command::DebugTestHere => self.run_test_command(command, window, cx),
            Command::PullRequests
            | Command::Issues
            | Command::NewPullRequest
            | Command::NewIssue => self.run_topic_command(command, window, cx),
            Command::Sync => self.show_sync(window, cx),
            Command::GitHubPanel | Command::Publish => self.run_github_command(command, window, cx),
            Command::GitPanel
            | Command::Commit
            | Command::CommitAndPush
            | Command::Pull
            | Command::Push
            | Command::Fetch
            | Command::Branches
            | Command::NewBranch
            | Command::CompareCommitted
            | Command::UndoFile
            | Command::Commits
            | Command::TidyCommits
            | Command::FileCommits
            | Command::LineAuthors
            | Command::NextChange
            | Command::PreviousChange
            | Command::ChooseChange
            | Command::UndoChange
            | Command::PutAside
            | Command::NewBranchBeside
            | Command::AddSubmodule
            | Command::SolveConflicts => self.run_git_command(command, window, cx),
            Command::RunCell
            | Command::RunCellAndNext
            | Command::RunThrough
            | Command::DebugCell
            | Command::AddCodeCell
            | Command::AddMarkdownCell
            | Command::DuplicateCell
            | Command::MoveCellUp
            | Command::MoveCellDown
            | Command::DeleteCell
            | Command::RestoreCell
            | Command::ClearOutputs
            | Command::RestartNotebook => self.run_notebook_command(command, window, cx),
            Command::ExportPage | Command::Print | Command::SaveAsSource => {
                self.run_export_command(command, window, cx);
            }
            Command::PrintDesign => self.print_with_design(window, cx),
            Command::LookForUpdates => self.look_now(window, cx),
            Command::Licenses => match places::licenses() {
                Some(page) => cx.open_with_system(&page),
                None => tell(
                    t(
                        "The list of licenses is part of the installed app. This one was built from source.",
                    ),
                    window,
                    cx,
                ),
            },
            Command::News => crate::news::show(0, window, cx),
            Command::About => about(window, cx),
            Command::Complete => {
                self.focus_editor(window, cx);
                window.dispatch_action(Box::new(input::ShowCompletions), cx);
            }
            Command::ShowFixes => {
                self.focus_editor(window, cx);
                window.dispatch_action(Box::new(input::ToggleCodeActions), cx);
            }
            Command::Rename => self.rename(window, cx),
            Command::ExtractFunction => self.refactor(Change::Function, window, cx),
            Command::ExtractVariable => self.refactor(Change::Variable, window, cx),
            Command::InlineVariable => self.refactor(Change::Inline, window, cx),
            Command::ChangeParameters => self.change_parameters(window, cx),
            Command::ChangeColor => self.change_color(window, cx),
            Command::WriteMembers => self.write_members(window, cx),
            Command::MoveCode => self.move_code(window, cx),
            Command::TidyIncludes => self.tidy_includes(window, cx),
            Command::CreateFunction => self.refactor(Change::Create, window, cx),
            Command::GoToDefinition => self.go_to_definition(Origin::Definition, window, cx),
            Command::GoToType => self.go_to_definition(Origin::Type, window, cx),
            Command::GoToImplementations => {
                self.go_to_definition(Origin::Implementations, window, cx);
            }
            Command::PeekDefinition => self.go_to_definition(Origin::Here, window, cx),
            Command::FindReferences => self.find_uses(window, cx),
            Command::CallHierarchy => self.show_calls(window, cx),
            Command::TypeHierarchy => self.show_types(window, cx),
            Command::ProjectNumbers => self.show_numbers(window, cx),
            Command::CodeMap => self.show_code_map(window, cx),
            Command::Assembly => self.show_assembly(window, cx),
            Command::Blocks => self.show_blocks(window, cx),
            Command::ExplainMacro => self.explain_macro(window, cx),
            Command::TypeLayout => self.show_layout(window, cx),
            Command::IncludeHierarchy => self.show_includes(window, cx),
            Command::ShowParameters => {
                self.focus_editor(window, cx);
                if let Some(document) = self.active_document() {
                    let document = document.downgrade();
                    self.hints.update(cx, |hints, cx| hints.ask(&document, cx));
                }
            }
            Command::Explain => {
                self.focus_editor(window, cx);
                let editor = self
                    .active_document()
                    .and_then(|document| document.read(cx).editor_in_use(cx));
                if let Some(editor) = editor {
                    explain_at_cursor(&editor, window, cx);
                }
            }
            Command::Format => self.format_code(window, cx),
        }
        cx.notify();
    }

    pub(super) fn edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        make: impl FnOnce(&str, std::ops::Range<usize>) -> Option<edits::Edit>,
    ) {
        if let Some(document) = self.active_document() {
            document.update(cx, |document, cx| document.edit(window, cx, make));
        }
    }

    /// Undo and the like belong to the field with the keyboard, or to the file.
    pub(super) fn pass_to_editor(
        &self,
        action: Box<dyn Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.has_focused_input(cx) {
            self.focus_editor(window, cx);
        }
        window.dispatch_action(action, cx);
    }

    /// The selection, if it is short enough to look for.
    fn selected_text(&self, cx: &App) -> Option<String> {
        let document = self.active_document()?;
        let document = document.read(cx);
        let editor = document.editor_in_use(cx)?;
        let editor = editor.read(cx);
        let text = editor.text().to_string();
        let text = text.get(editor.selected_range())?.to_owned();
        Some(text).filter(|text| !text.is_empty() && !text.contains('\n'))
    }

    pub(super) fn open_settings(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_view
            .update(cx, |view, cx| view.show(page, cx));
        self.show_settings(window, cx);
    }

    /// Opens the settings where they were.
    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (pane, tabs) in self.panes.iter().enumerate() {
            let found = tabs
                .tabs
                .iter()
                .position(|tab| matches!(tab, Tab::Settings(_)));
            if let Some(tab) = found {
                return self.activate(pane, tab, window, cx);
            }
        }
        self.add_tab(Tab::Settings(self.settings_view.clone()), window, cx);
    }

    fn ask_for_path(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) if folder => {
                    if let Some(path) = paths.first() {
                        this.open_folder(path, window, cx);
                    }
                }
                Ok(Ok(Some(paths))) => {
                    for path in paths {
                        this.open_path(&path, window, cx);
                    }
                }
                Ok(Err(error)) => {
                    ask::no_file_window(&error, window, cx);
                }
                _ => {}
            });
        })
        .detach();
    }
}

fn about(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        let look = look(cx);
        dialog.w(px(400. * zoom(cx))).child(
            column()
                .items_center()
                .gap(u(10.))
                .py(u(14.))
                .child(logo(64., cx))
                .child(text("Clover Notebook", 21., look.fg).font_weight(FontWeight::BOLD))
                .child(text(
                    t!("Version {env}", env = env!("CARGO_PKG_VERSION")),
                    13.,
                    look.muted,
                ))
                .child(
                    paragraph(
                        t("A free and open source IDE for C and C++, by Simon Céleste VANDAMME."),
                        13.,
                        look.soft,
                    )
                    .text_center(),
                )
                .child(row().child(text("MIT license", 12., look.hint))),
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn finds_the_header() {
        let files = [
            "/a/x/list.h",
            "/a/src/list.hpp",
            "/a/src/list.c",
            "/a/src/main.c",
        ];
        let files = files.map(PathBuf::from);
        let of = |path| counterpart(Path::new(path), &files);
        assert_eq!(of("/a/src/list.c"), Some("/a/src/list.hpp".into()));
        assert_eq!(of("/a/x/list.h"), Some("/a/src/list.c".into()));
        assert_eq!(of("/a/src/main.c"), None);
    }
}
