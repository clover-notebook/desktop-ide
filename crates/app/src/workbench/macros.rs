//! Macros: keys that someone recorded, to press them again.
//!
//! They are never written to the disk, because people can type anything while one is
//! recorded, also a password.

use std::time::Duration;

use clover_settings::commands::Command;
use clover_settings::shortcuts::for_system;
use clover_words::{msg, t};
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::EditorState;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::ask::{ask_words, failed, tell};
use crate::document::Stores;
use crate::look::{c, look, u};
use crate::preferences::settings;
use crate::widgets::{Reachable, hint, hint_of, row, text};

/// Enough for every line of a large file. More is most likely a slip.
const MOST_TIMES: u32 = 10_000;

/// Long enough for one picture of the window.
const SETTLE: Duration = Duration::from_millis(50);

/// How many times that long to wait for a place that takes keys.
const PATIENCE: u32 = 5;

const ELSEWHERE: &str =
    msg("The macro stopped, because the keys went to another part of the window.");

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Recording(Vec<Keystroke>),
    Playing {
        /// The key that is pressed now comes from the macro.
        is_sending: bool,
        /// Everything it writes here is one step for Undo.
        editor: Option<Entity<EditorState>>,
        _work: Task<()>,
    },
}

#[derive(Default)]
pub struct Macros {
    last: Vec<Keystroke>,
    state: State,
}

impl Global for Macros {}

/// While a macro is recorded or played, nothing may depend on how fast the computer
/// is, such as a list that comes by itself and takes Enter.
pub fn is_active(cx: &App) -> bool {
    cx.try_global::<Macros>()
        .is_some_and(|macros| !matches!(macros.state, State::Idle))
}

/// Sees each key first. While a macro plays, only Escape counts, which stops it.
pub(super) fn listen(cx: &mut Context<Workbench>) -> Subscription {
    cx.set_global(Macros::default());
    let this = cx.weak_entity();
    cx.intercept_keystrokes(
        move |event, window, cx| match &cx.global::<Macros>().state {
            State::Playing {
                is_sending: false, ..
            } => {
                cx.stop_propagation();
                if event.keystroke.key == "escape" {
                    let _ = this.update(cx, |this, cx| this.stop_macro(cx));
                }
            }
            State::Recording(_) => {
                let is_elsewhere = this
                    .update(cx, |this, cx| !this.takes_macro(window, cx))
                    .unwrap_or(true);
                if let State::Recording(keys) = &mut cx.global_mut::<Macros>().state
                    && !is_elsewhere
                {
                    keys.push(event.keystroke.clone());
                }
            }
            _ => {}
        },
    )
}

/// Whether this key is the shortcut of a command.
fn is_shortcut(key: &Keystroke, command: Command, cx: &App) -> bool {
    let keys = settings(cx).shortcuts.keys(command);
    keys.iter()
        .any(|keys| is_key(key, &for_system(keys, cfg!(target_os = "macos"))))
}

/// `written` is a shortcut such as "ctrl-alt-r".
fn is_key(key: &Keystroke, written: &str) -> bool {
    let (held, name) = match written.strip_suffix("--") {
        Some(held) => (held, "-"),
        None => written.rsplit_once('-').unwrap_or(("", written)),
    };
    let has = |name: &str| held.split('-').any(|own| own == name);
    let modifiers = key.modifiers;
    key.key == name
        && modifiers.control == has("ctrl")
        && modifiers.alt == has("alt")
        && modifiers.shift == has("shift")
        && modifiers.platform == (has("cmd") || has("super") || has("win"))
}

fn set_sending(is_now: bool, cx: &mut App) {
    if let State::Playing { is_sending, .. } = &mut cx.global_mut::<Macros>().state {
        *is_sending = is_now;
    }
}

/// How often someone wants it.
fn times(written: &str) -> Result<u32, String> {
    match written.trim().parse() {
        Ok(0) | Err(_) => Err(t("Write a number, such as 10.").into()),
        Ok(times) if times > MOST_TIMES => Err(t!(
            "A macro can play {MOST_TIMES} times at most.",
            MOST_TIMES
        )),
        Ok(times) => Ok(times),
    }
}

impl Workbench {
    pub(super) fn has_macro(cx: &App) -> bool {
        !cx.global::<Macros>().last.is_empty()
    }

    /// Only what is typed in a file counts, or in a field such as that of Find.
    fn takes_macro(&self, window: &mut Window, cx: &mut App) -> bool {
        self.palette.is_none()
            && !window.has_active_dialog(cx)
            && window
                .context_stack()
                .iter()
                .any(|place| place.contains("Input"))
    }

    /// Undo forgets everything once the file is closed. The history keeps the text as it was
    /// before so many changes.
    fn keep_before_macro(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(document) = self.active_document() else {
            return false;
        };
        let document = document.read(cx);
        if document.untitled {
            return true;
        }
        let history = cx.global::<Stores>().history.clone();
        let kept = history.keep(&document.path, &document.bytes(cx));
        if let Err(error) = &kept {
            let words = t!(
                "The macro wasn't played, because the text as it is can't be kept in the history: {error}",
                error
            );
            failed(words, window, cx);
        }
        kept.is_ok()
    }

    pub(super) fn run_macro_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::RecordMacro => self.record_macro(window, cx),
            Command::PlayMacro => self.play_macro(1, window, cx),
            _ => {
                if !self.can_play(window, cx) {
                    return;
                }
                let this = cx.weak_entity();
                ask_words(
                    t("Play the macro"),
                    t("How many times? Escape stops it."),
                    "10".into(),
                    t("Play"),
                    move |written, window, cx| match times(&written) {
                        Ok(times) => {
                            let _ = this.update(cx, |this, cx| {
                                this.focus_editor(window, cx);
                                this.play_macro(times, window, cx);
                            });
                        }
                        Err(problem) => tell(problem, window, cx),
                    },
                    window,
                    cx,
                );
            }
        }
    }

    /// Starts to record, or stops and keeps what was recorded.
    fn record_macro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_document().is_none() && !is_active(cx) {
            return tell(t("Open a file first."), window, cx);
        }
        let macros = cx.global_mut::<Macros>();
        match std::mem::take(&mut macros.state) {
            State::Idle => {
                macros.state = State::Recording(Vec::new());
                self.focus_editor(window, cx);
            }
            State::Recording(mut keys) => {
                // The key that stopped it isn't a part of it.
                if keys
                    .last()
                    .is_some_and(|key| is_shortcut(key, Command::RecordMacro, cx))
                {
                    keys.pop();
                }
                if keys.is_empty() {
                    tell(t("No keys were recorded."), window, cx);
                } else {
                    cx.global_mut::<Macros>().last = keys;
                }
            }
            playing @ State::Playing { .. } => macros.state = playing,
        }
        cx.notify();
    }

    /// A search takes the keys that come now, and they wouldn't mean the same later.
    pub(super) fn leave_out_of_macro(&self, cx: &mut Context<Self>) {
        let keys = cx.global::<Macros>();
        let State::Recording(keys) = &keys.state else {
            return;
        };
        let opens = [
            Command::Palette,
            Command::GoToFile,
            Command::GoToLine,
            Command::GoToName,
            Command::GoToNameInProject,
        ];
        let is_opening = keys
            .last()
            .is_some_and(|key| opens.iter().any(|&command| is_shortcut(key, command, cx)));
        if is_opening && let State::Recording(keys) = &mut cx.global_mut::<Macros>().state {
            keys.pop();
        }
    }

    fn can_play(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let macros = cx.global::<Macros>();
        let problem = match &macros.state {
            State::Recording(_) => t("Stop the recording first."),
            State::Playing { .. } => return false,
            State::Idle if macros.last.is_empty() => {
                t("Record a macro first, with Edit > Macros > Record a macro.")
            }
            State::Idle if self.active_document().is_none() => t("Open a file first."),
            State::Idle => return true,
        };
        tell(problem, window, cx);
        false
    }

    fn play_macro(&mut self, times: u32, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_play(window, cx) {
            return;
        }
        if times > 1 && !self.keep_before_macro(window, cx) {
            return;
        }
        self.focus_editor(window, cx);
        let editor = self.active_document();
        let editor = editor.and_then(|document| document.read(cx).editor_in_use(cx));
        if let Some(editor) = &editor {
            editor.update(cx, |editor, _| editor.begin_undo_group());
        }
        let keys = cx.global::<Macros>().last.clone();
        let work = cx.spawn_in(window, async move |this, cx| {
            // The window has to know first that the file has the keys again.
            cx.background_executor().timer(SETTLE).await;
            for _ in 0..times {
                // Lets the window show how far it is and take an Escape.
                cx.background_executor()
                    .timer(Duration::from_millis(1))
                    .await;
                for key in &keys {
                    let takes = async |cx: &mut AsyncWindowContext| {
                        let takes =
                            this.update_in(cx, |this, window, cx| this.takes_macro(window, cx));
                        takes.unwrap_or(false)
                    };
                    // A bar that just opened or closed has to be drawn first.
                    let mut waited = 0;
                    while !takes(cx).await {
                        if waited == PATIENCE {
                            // Someone clicked on the terminal, for example.
                            let _ = this.update_in(cx, |this, window, cx| {
                                this.stop_macro(cx);
                                tell(t(ELSEWHERE), window, cx);
                            });
                            return;
                        }
                        waited += 1;
                        cx.background_executor().timer(SETTLE).await;
                    }
                    // Not from inside the workbench, which the key may want to change.
                    let sent = cx.update(|window, cx| {
                        set_sending(true, cx);
                        window.dispatch_keystroke(key.clone(), cx);
                        set_sending(false, cx);
                    });
                    if sent.is_err() {
                        return;
                    }
                }
            }
            let _ = this.update(cx, |this, cx| this.stop_macro(cx));
        });
        cx.global_mut::<Macros>().state = State::Playing {
            is_sending: false,
            editor,
            _work: work,
        };
        cx.notify();
    }

    fn stop_macro(&mut self, cx: &mut Context<Self>) {
        let state = std::mem::take(&mut cx.global_mut::<Macros>().state);
        if let State::Playing {
            editor: Some(editor),
            ..
        } = state
        {
            editor.update(cx, |editor, _| editor.end_undo_group());
        }
        cx.notify();
    }

    pub(super) fn is_recording_macro(cx: &App) -> bool {
        matches!(cx.global::<Macros>().state, State::Recording(_))
    }

    /// Says in the status bar what goes on. A click ends a recording.
    pub(super) fn render_macro(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let words = match &cx.global::<Macros>().state {
            State::Idle => return None,
            State::Playing { .. } => {
                let words = t("Playing the macro. Escape stops it");
                return Some(text(words, 12., look.accent).into_any_element());
            }
            State::Recording(_) => t("Recording a macro"),
        };
        let stop = hint_of(t("Stop and keep it"), Some(Command::RecordMacro), cx);
        let button = row()
            .id("macro")
            .role(Role::Button)
            .reachable(cx)
            .aria_label(stop.clone())
            .gap(u(6.))
            .child(div().size(u(8.)).rounded_full().bg(c(look.bad)))
            .child(text(words, 12., look.fg))
            .tooltip(hint(stop))
            .on_click(cx.listener(|this, _, window, cx| this.record_macro(window, cx)));
        Some(button.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn knows_shortcuts() {
        let key = Keystroke::parse("ctrl-alt-r").unwrap();
        assert!(is_key(&key, "ctrl-alt-r") && is_key(&key, "alt-ctrl-r"));
        assert!(!is_key(&key, "ctrl-r") && !is_key(&key, "ctrl-alt-shift-r"));
        assert!(!is_key(&key, "ctrl-alt-p"));
        let minus = Keystroke::parse("ctrl--").unwrap();
        assert!(is_key(&minus, "ctrl--"));
        assert!(is_key(&Keystroke::parse("f8").unwrap(), "f8"));
    }

    #[test]
    fn reads_how_often() {
        assert_eq!(times(" 12 "), Ok(12));
        assert!(times("0").is_err() && times("many").is_err() && times("99999999").is_err());
    }
}
