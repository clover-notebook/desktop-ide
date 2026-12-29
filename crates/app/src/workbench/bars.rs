//! The bars around the work: the title with the menus, the side and the status.

use clover_settings::commands::Command;
use clover_toolchain::diagnostics::Severity;
use clover_words::t;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu};
use gpui_kit::component::{Sizable, TitleBar};
use gpui_kit::{prelude::*, *};

use super::commands::menus;
use super::run::State;
use super::{Panel, Side, Workbench, is_on};
use crate::look::{c, look, u, zoom};
use crate::preferences::{Do, settings, shortcut};
use crate::settings_view::Page;
use crate::sides::{Sides, is_right_to_left};
use crate::tour::{Spot, mark};
use crate::widgets::menu_item;
use crate::widgets::{column, command_button, hint, icon, logo, main_button, row, text};

fn send(command: Command) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |_, window, cx| window.dispatch_action(Box::new(Do(command)), cx)
}

/// The width that the menus, the search field and Run need beside each other.
const ROOM_FOR_MENUS: f32 = 980.;

fn filled(
    menu: PopupMenu,
    commands: &[Option<Command>],
    workbench: &Entity<Workbench>,
    window: &Window,
    cx: &App,
) -> PopupMenu {
    // A long menu only scrolls where the window has no room for it.
    let menu = menu.max_h(window.viewport_size().height - px(60. * zoom(cx)));
    commands.iter().fold(menu, |menu, command| match command {
        None => menu.separator(),
        Some(command) => menu.item(
            menu_item(command.label())
                .checked(is_on(workbench.read(cx), *command, cx))
                .action(Box::new(Do(*command))),
        ),
    })
}

impl Workbench {
    pub(super) fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let this = cx.entity();
        // A Mac has its menus at the top of the screen.
        let width = f32::from(window.viewport_size().width) / zoom(cx);
        let bar = if cfg!(target_os = "macos") {
            None
        } else if width < ROOM_FOR_MENUS {
            Some(self.render_one_menu(cx))
        } else {
            Some(self.render_menus(cx))
        };
        let keys = shortcut(Command::Palette, cx).unwrap_or_default();
        let hover = c(look.hover);
        let search = row()
            .id("search-everything")
            .role(Role::Button)
            .aria_label(t("Search everything"))
            .h(u(29.))
            .w(u(270.))
            .min_w(u(60.))
            .px(u(10.))
            .gap(u(8.))
            .rounded(u(8.))
            .overflow_hidden()
            .bg(c(look.field))
            .border_1()
            .border_color(c(look.edge))
            .hover(move |style| style.bg(hover))
            .child(icon("search", 14., look.muted))
            .child(text(t("Search everything"), 12.5, look.muted).flex_1())
            .child(text(keys, 11., look.hint))
            .children(mark(Spot::Search, cx))
            .on_click(send(Command::Palette));
        TitleBar::new()
            // On Linux the app can draw this button itself. Without this, it closes
            // the window before the last letters are kept.
            .on_close_window(move |_, window, cx| {
                this.update(cx, |this, cx| this.before_closing(cx));
                window.remove_window();
            })
            .h(u(46.))
            .bg(c(look.bar))
            .border_color(c(look.edge))
            .child(
                row()
                    .h_full()
                    // It takes the width that is there. With one of its own, it
                    // grows past a narrow window and takes Run with it.
                    .w_0()
                    .flex_1()
                    .gap(u(10.))
                    .pe(u(8.))
                    // The bar of the toolkit only leaves this space on the left.
                    .when(is_right_to_left(), |bar| bar.ps(u(12.)))
                    .child(logo(23., cx))
                    .children(bar)
                    .child(div().flex_1())
                    .child(search)
                    .child(div().flex_1())
                    .child(self.render_run(cx)),
            )
            .into_any_element()
    }

    fn render_menus(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let this = cx.entity();
        row()
            .gap(u(1.))
            .flex_none()
            .children(mark(Spot::Menus, cx))
            .children(menus().into_iter().map(|(group, commands)| {
                let this = this.clone();
                Button::new(group.label())
                    .ghost()
                    .small()
                    .label(group.label())
                    .text_size(u(13.))
                    .text_color(c(look.soft))
                    .dropdown_menu(move |menu, window, cx| {
                        filled(menu, &commands, &this, window, cx)
                    })
            }))
            .into_any_element()
    }

    /// All menus behind one button, for a narrow window or a large zoom.
    fn render_one_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let button = Button::new("menus")
            .ghost()
            .small()
            .label(t("Menu"))
            .dropdown_caret(true)
            .text_size(u(13.))
            .text_color(c(look(cx).soft))
            .dropdown_menu(move |mut menu, window, cx| {
                for (group, commands) in menus() {
                    let this = this.clone();
                    menu = menu.submenu(group.label(), window, cx, move |menu, window, cx| {
                        filled(menu, &commands, &this, window, cx)
                    });
                }
                menu
            });
        div()
            .relative()
            .flex_none()
            .child(button)
            .children(mark(Spot::Menus, cx))
            .into_any_element()
    }

    fn render_run(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let button = if self.runner.is_building() || self.is_running(cx) {
            let words = if self.runner.is_building() {
                t("Building")
            } else {
                t("Stop")
            };
            let stop = shortcut(Command::Stop, cx).unwrap_or_default();
            row()
                .id("stop")
                .role(Role::Button)
                .aria_label(t("Stop"))
                .tooltip(hint(t!("Stop  ({stop})", stop)))
                .h(u(30.))
                .px(u(14.))
                .gap(u(8.))
                .flex_none()
                .rounded(u(8.))
                .bg(c(look.bad).opacity(0.16))
                .child(icon("square", 12., look.bad))
                .child(text(words, 13., look.bad).font_weight(FontWeight::SEMIBOLD))
                .on_click(send(Command::Stop))
        } else {
            let run = shortcut(Command::Run, cx).unwrap_or_default();
            main_button("run", "play", t("Run"), cx)
                .tooltip(hint(t!("Build and run  ({run})", run)))
                .on_click(send(Command::Run))
        };
        row()
            .gap(u(6.))
            .flex_none()
            .child(
                command_button("shield-check", Command::RunChecked, cx)
                    .children(mark(Spot::Checks, cx)),
            )
            .children(self.render_programs(cx))
            .children(
                (!self.debugger.read(cx).is_active()).then(|| {
                    command_button("bug", Command::Debug, cx).children(mark(Spot::Debug, cx))
                }),
            )
            .child(button.children(mark(Spot::Run, cx)))
            .into_any_element()
    }

    pub(super) fn render_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let side = |sign: &'static str, words: &'static str, side: Side, cx: &mut Context<Self>| {
            let on = self.side == Some(side);
            rail_button(sign, words, on, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.side = if this.side == Some(side) {
                    None
                } else {
                    Some(side)
                };
                this.focus_mode = false;
                if this.side == Some(Side::Search) {
                    this.search
                        .update(cx, |search, cx| search.focus(None, window, cx))
                } else {
                    this.focus_editor(window, cx);
                }
                cx.notify();
            }))
        };
        let files = side("files", t("Files"), Side::Files, cx);
        let search = side("search", t("Search in all files"), Side::Search, cx);
        let git = side("git-commit-horizontal", "Git", Side::Git, cx);
        let github = side("folder-git-2", "GitHub", Side::GitHub, cx);
        let outline = side("list-tree", t("Outline"), Side::Outline, cx);
        let todo = side("list-todo", t("To do"), Side::Todo, cx);
        let history = side("clock", t("History of the file"), Side::History, cx);
        let debug = side("bug", t("Debug||menu"), Side::Debug, cx);
        let tests = side("flask-conical", t("Tests"), Side::Tests, cx);
        let in_front = matches!(self.active_tab(), Some(super::Tab::Libraries(_)));
        let libraries =
            rail_button("boxes", t("Libraries"), in_front, cx).on_click(send(Command::Libraries));
        let problems = rail_button(
            "list-checks",
            t("Problems"),
            self.panel == Some(Panel::Problems),
            cx,
        )
        .on_click(send(Command::Problems));
        let terminal = rail_button(
            "square-terminal",
            t("Terminal"),
            self.panel == Some(Panel::Terminal),
            cx,
        )
        .on_click(send(Command::ToggleTerminal));
        let themes = rail_button("palette", t("Choose a theme"), false, cx)
            .on_click(send(Command::ChooseTheme));
        let settings =
            rail_button("settings", t("Settings"), false, cx).on_click(send(Command::Settings));
        column()
            .w(u(50.))
            .h_full()
            .flex_none()
            .items_center()
            .py(u(8.))
            .gap(u(4.))
            .bg(c(look.rail))
            .border_end()
            .border_color(c(look.edge))
            .child(files.children(mark(Spot::FilesButton, cx)))
            .child(search)
            .child(git.children(mark(Spot::Git, cx)))
            .child(github.children(mark(Spot::GitHub, cx)))
            .child(debug)
            .child(tests)
            .child(outline)
            .child(todo)
            .child(history.children(mark(Spot::History, cx)))
            .child(libraries.children(mark(Spot::Libraries, cx)))
            .child(problems)
            .child(terminal.children(mark(Spot::TerminalButton, cx)))
            .child(div().flex_1())
            .child(themes.children(mark(Spot::Themes, cx)))
            .child(settings.children(mark(Spot::Settings, cx)))
            .into_any_element()
    }

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let word = |words: String| text(words, 12., look.muted);
        let errors = self.count(Severity::Error, cx);
        let warnings = self.count(Severity::Warning, cx);
        let problems = row()
            .id("problem-count")
            .role(Role::Button)
            .aria_label(t!(
                "Mistakes: {errors}, warnings: {warnings}",
                errors,
                warnings
            ))
            .gap(u(5.))
            .child(icon(
                "circle-x",
                13.,
                if errors > 0 { look.bad } else { look.muted },
            ))
            .child(word(errors.to_string()))
            .child(icon(
                "triangle-alert",
                13.,
                if warnings > 0 { look.warn } else { look.muted },
            ))
            .child(word(warnings.to_string()))
            .on_click(send(Command::Problems));
        let compiler = match (&self.runner.compilers, self.compiler(cx)) {
            (None, _) => t("Looking for the compiler").to_owned(),
            (_, Some(compiler)) => compiler.name(),
            (_, None) => t("No compiler").to_owned(),
        };
        let debugging = self.debugger.read(cx).status();
        let (state, color) = match &self.runner.state {
            _ if debugging.is_some() => {
                let (words, good) = debugging.unwrap_or_default();
                (Some(words), if good { look.accent } else { look.bad })
            }
            State::Idle | State::Done(..) if self.builder_status(cx).is_some() => {
                (self.builder_status(cx).map(str::to_owned), look.muted)
            }
            State::Idle => (None, look.muted),
            State::Building => {
                let libraries = self.libraries.read(cx).status();
                let words = libraries.or_else(|| self.runner.progress.clone());
                (
                    Some(words.unwrap_or(t("Building…").to_owned())),
                    look.accent,
                )
            }
            State::Done(words, good) => (
                Some(words.clone()),
                if *good { look.accent } else { look.bad },
            ),
        };
        let reading = self.code_status(cx).map(|words| {
            row()
                .id("code-status")
                .role(Role::Button)
                .aria_label(words.clone())
                .child(word(words))
                .on_click(cx.listener(|this, _, window, cx| this.explain_code(window, cx)))
        });
        let mut file = row().gap(u(16.));
        if let Some(document) = self.active_document() {
            let document = document.read(cx);
            let cell = document.notebook().map(|view| view.read(cx).place());
            file = file.children(cell.map(word));
            if let Some(editor) = document.editor_in_use(cx) {
                let editor = editor.read(cx);
                let position = editor.cursor_position();
                let tabs = document.tabs_of(editor.text(), cx);
                let kind = if tabs.hard_tabs {
                    t("Tabs")
                } else {
                    t("Spaces")
                };
                let indentation = format!("{kind}: {}", tabs.tab_size);
                // Those of the project, if it has its own.
                let options = self.code.read(cx).options();
                let options = options.unwrap_or(&settings(cx).build.options);
                let language = match document.language {
                    "c" => options.c_standard.label(),
                    "cpp" => options.cpp_standard.label(),
                    "notebook" if document.path.extension().is_some_and(|it| it == "ccnb") => {
                        options.c_standard.label()
                    }
                    "notebook" => options.cpp_standard.label(),
                    "cmake" => "CMake",
                    "make" => "Makefile",
                    "json" => "JSON",
                    "markdown" => "Markdown",
                    "bash" => t("Shell"),
                    "python" if document.path.extension().is_none_or(|it| it != "py") => "Meson",
                    "python" => "Python",
                    "yaml" => "YAML",
                    "toml" => "TOML",
                    _ => t("Text"),
                };
                // In a project with a build tool, its files say it and not the settings.
                let by_tool = self.known_standard(&document.path, cx);
                let is_ours =
                    by_tool.is_none() && matches!(document.language, "c" | "cpp" | "notebook");
                let language = word(by_tool.unwrap_or(language).to_owned());
                let language = match is_ours {
                    false => language.into_any_element(),
                    true => row()
                        .id("standard")
                        .role(Role::Button)
                        .aria_label(t("Standard of the language"))
                        .child(language)
                        .on_click(cx.listener(|this, _, window, cx| match this.folder {
                            Some(_) => this.project_settings(window, cx),
                            None => this.open_settings(Page::Building, window, cx),
                        }))
                        .into_any_element(),
                };
                let place = row()
                    .id("place")
                    .role(Role::Button)
                    .aria_label(t("Go to line"))
                    .child(word(t!(
                        "Line {line}, column {character}",
                        line = position.line + 1,
                        character = position.character + 1
                    )))
                    .on_click(send(Command::GoToLine));
                // Behind a table or a tree, nobody sees where the cursor is.
                let is_seen = !document.shown().hides_text();
                file = file
                    .when(is_seen, |file| file.child(place).child(word(indentation)))
                    .child(word(document.format.encoding.name().to_owned()))
                    .child(word(document.format.line_ending.name().to_owned()))
                    .child(language);
            }
        }
        let vim = self.vim_status(cx);
        // The line after a colon can be long.
        let is_asking = vim.as_ref().is_some_and(|status| status.is_asking);
        row()
            .h(u(27.))
            .flex_none()
            .px(u(14.))
            .gap(u(16.))
            .overflow_hidden()
            .bg(c(look.bar))
            .border_t_1()
            .border_color(c(look.edge))
            .children(
                vim.as_ref()
                    .map(|status| self.render_vim_status(status, cx)),
            )
            .when(!is_asking, |bar| {
                bar.children(self.render_git_status(cx)).child(problems)
            })
            .child(
                row()
                    .id("compiler")
                    .role(Role::Button)
                    .aria_label(t("Compiler"))
                    .gap(u(6.))
                    .child(icon("hammer", 12., look.muted))
                    .child(word(compiler))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_settings(Page::Building, window, cx);
                    })),
            )
            .children(state.map(|words| text(words, 12., color)))
            .children(reading)
            .children(self.render_macro(cx))
            .child(div().flex_1())
            .children(self.render_update(cx))
            .child(file)
            .into_any_element()
    }
}

fn rail_button(sign: &'static str, words: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    let look = look(cx);
    let hover = c(look.hover);
    let accent = c(look.accent);
    row()
        .id(words)
        .role(Role::Button)
        .aria_label(words)
        .tooltip(hint(words))
        .relative()
        .justify_center()
        .size(u(38.))
        .flex_none()
        .rounded(u(9.))
        .when(on, |button| {
            button.bg(accent.opacity(0.13)).child(
                div()
                    .absolute()
                    .start(u(-6.))
                    .top(u(9.))
                    .w(u(3.))
                    .h(u(20.))
                    .rounded(u(2.))
                    .bg(accent),
            )
        })
        .when(!on, |button| button.hover(move |style| style.bg(hover)))
        .child(icon(sign, 19., if on { look.accent } else { look.muted }))
}
