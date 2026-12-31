//! The terminals in a window of their own, such as on a second screen. They stay
//! part of the main window, which this one only draws a second place for.

use clover_words::{msg, t};
use gpui_kit::component::{Root, TitleBar};
use gpui_kit::{prelude::*, *};

use clover_settings::commands::Command;

use super::{Panel, Workbench};
use crate::look::{c, look, u};
use crate::sides::Sides;
use crate::widgets::{command_button, row};

const TITLE: &str = msg("Terminal - Clover Notebook");

/// Where the terminals are.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Place {
    /// In the panel of the main window.
    #[default]
    Panel,
    /// The system is still making their window.
    Opening,
    Window(AnyWindowHandle),
}

struct TerminalWindow {
    workbench: WeakEntity<Workbench>,
    _changes: [Subscription; 2],
}

impl Render for TerminalWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::spoken::start_picture(window);
        let work = self.workbench.update(cx, Workbench::render_apart);
        div().size_full().children(work.ok())
    }
}

/// Commands whose result people see without going to the main window.
fn stays(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        Run | RunChecked
            | RunRaces
            | RunCovered
            | RunProfiled
            | RunMemory
            | TryFunction
            | RunTimed
            | CompareLevels
            | RunBoxed
            | BuildOnly
            | CleanBuild
            | BuildAll
            | Share
            | Stop
            | NewTerminal
            | ToggleTerminal
            | TerminalWindow
            | CloseTab
            | ZoomIn
            | ZoomOut
            | ZoomReset
            | SaveAll
            | Quit
    )
}

impl Workbench {
    pub(super) fn is_apart(&self) -> bool {
        self.terminal_place != Place::Panel
    }

    /// Whether the keyboard is in the window of the terminals.
    fn is_apart_active(&self, cx: &mut Context<Self>) -> bool {
        let Place::Window(window) = self.terminal_place else {
            return false;
        };
        let active = window.update(cx, |_, window, _| window.is_window_active());
        active.unwrap_or(false)
    }

    /// A command that was given in the window of the terminals can need the main
    /// one. Says whether it is done already.
    pub(super) fn run_apart(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_apart_active(cx) {
            return false;
        }
        match command {
            Command::CloseTab => {
                self.close_terminal(self.terminal, window, cx);
                return true;
            }
            Command::ToggleTerminal => {
                window.activate_window();
                self.focus_editor(window, cx);
                return true;
            }
            _ if !stays(command) => window.activate_window(),
            _ => {}
        }
        false
    }

    pub(super) fn move_terminals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.terminal_place {
            Place::Opening => {}
            Place::Window(_) => self.dock_terminals(cx),
            Place::Panel => {
                if self.terminals.is_empty() {
                    self.new_terminal(window, cx);
                }
                if !self.terminals.is_empty() {
                    self.open_apart(window, cx);
                }
            }
        }
    }

    fn open_apart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal_place = Place::Opening;
        let (width, height) = self.session.terminal_window.unwrap_or((900., 520.));
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(320.), px(180.))),
            app_id: Some("clover-notebook".into()),
            ..TitleBar::window_options()
        };
        let workbench = cx.entity();
        let opened = cx.open_window(options, move |window, cx| {
            window.set_window_title(t(TITLE));
            let weak = workbench.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.dock_terminals(cx));
                true
            });
            workbench.update(cx, |this, cx| {
                this.terminal_place = Place::Window(window.window_handle());
                if this.panel == Some(Panel::Terminal) {
                    this.panel = None;
                }
                this.reveal_terminal(window, cx);
                cx.notify();
            });
            let content = cx.new(|cx| TerminalWindow {
                _changes: [
                    cx.observe(&workbench, |_, _, cx| cx.notify()),
                    cx.observe_window_bounds(window, |this: &mut TerminalWindow, window, cx| {
                        // A window over the whole screen has no size worth keeping.
                        if let WindowBounds::Windowed(bounds) = window.window_bounds() {
                            let kept = (bounds.size.width.into(), bounds.size.height.into());
                            let _ = this.workbench.update(cx, |this, _| {
                                this.session.terminal_window = Some(kept);
                            });
                        }
                    }),
                ],
                workbench: workbench.downgrade(),
            });
            cx.new(|cx| Root::new(content, window, cx))
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Err(error) = opened.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.terminal_place = Place::Panel;
                    let message = t!(
                        "The window for the terminal can't open: {error}",
                        error = format!("{:#}", error)
                    );
                    crate::ask::failed(message, window, cx);
                });
            }
        })
        .detach();
    }

    /// Brings the terminals back into the panel of the main window.
    pub(super) fn dock_terminals(&mut self, cx: &mut Context<Self>) {
        let Place::Window(apart) = self.terminal_place else {
            return;
        };
        self.terminal_place = Place::Panel;
        if !self.terminals.is_empty() {
            self.show_panel(Panel::Terminal, cx);
        }
        let (main, this) = (self.window, cx.weak_entity());
        // One of the two windows is busy now.
        cx.defer(move |cx| {
            let _ = apart.update(cx, |_, window, _| window.remove_window());
            let _ = main.update(cx, |_, window, cx| {
                window.activate_window();
                let _ = this.update(cx, |this, cx| this.focus_terminal(window, cx));
            });
        });
        cx.notify();
    }

    /// Shows the current terminal and gives it the keyboard, wherever it is.
    pub(super) fn reveal_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.terminal_place {
            Place::Panel => {
                self.show_panel(Panel::Terminal, cx);
                self.focus_terminal(window, cx);
            }
            // The new window does it once it is there.
            Place::Opening => {}
            Place::Window(apart) => {
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = apart.update(cx, |_, window, cx| {
                        window.activate_window();
                        let _ = this.update(cx, |this, cx| this.focus_terminal(window, cx));
                    });
                });
            }
        }
    }

    fn focus_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.terminals.get(self.terminal) {
            Some(terminal) => terminal.update(cx, |terminal, cx| terminal.focus(window, cx)),
            None => self.focus_editor(window, cx),
        }
    }

    fn render_apart(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let bar = TitleBar::new()
            .h(u(40.))
            .bg(c(look.side))
            .border_color(c(look.edge))
            .on_close_window(cx.listener(|this, _, _, cx| this.dock_terminals(cx)))
            .child(
                row()
                    .size_full()
                    .pe(u(8.))
                    .child(self.render_terminal_tabs(true, cx))
                    .child(command_button("plus", Command::NewTerminal, cx))
                    .child(div().flex_1().min_w(u(24.)))
                    .child(command_button("panel-bottom", Command::TerminalWindow, cx)),
            );
        let terminal = self.terminals.get(self.terminal).cloned();
        div()
            .key_context("Workbench")
            .size_full()
            .flex()
            .flex_col()
            .bg(c(look.bg))
            .text_color(c(look.fg))
            .child(bar)
            .child(div().flex_1().min_h_0().children(terminal))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn only_goes_to_the_main_window_for_what_shows_there() {
        assert!(stays(Command::Run));
        assert!(stays(Command::Stop));
        assert!(!stays(Command::Palette));
        assert!(!stays(Command::Settings));
    }
}
