//! Every command with its keys in the settings. A click and the new keys are all that a
//! change needs.

use clover_settings::commands::Command;
use clover_settings::shortcuts::{display, from_pressed, is_for_writing};
use clover_words::t;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u};
use crate::preferences::{change, settings};
use crate::widgets::{column, heading, icon, icon_button, main_button, quiet_button, row, text};

const MAC: bool = cfg!(target_os = "macos");

/// The command that gets new keys now, and those that were pressed last.
struct Asking {
    command: Command,
    keys: Option<String>,
    is_wrong: bool,
}

pub struct ShortcutSettings {
    filter: Entity<InputState>,
    asking: Option<Asking>,
    /// Keys only count as an answer while this has the keyboard.
    focus: FocusHandle,
    _events: [Subscription; 2],
}

fn name(command: Command) -> &'static str {
    command.label().trim_end_matches('…')
}

/// Finds commands by their name, also the English one, and by their keys.
fn fits(command: Command, keys: &[String], wanted: &str) -> bool {
    let shown = keys.iter().map(|keys| display(keys, MAC));
    let shown = shown.collect::<Vec<_>>().join(" ").replace('+', " ");
    // A Mac shows signs, but people also write "shift".
    let written = keys.join(" ").replace('-', " ");
    let all = [
        name(command),
        command.english(),
        command.group().label(),
        &shown,
        &written,
    ];
    let all = all.join(" ").to_lowercase();
    let wanted = wanted.to_lowercase().replace('+', " ");
    wanted.split_whitespace().all(|word| all.contains(word))
}

fn read(keystroke: &Keystroke) -> Option<String> {
    let modifiers = keystroke.modifiers;
    // The key of the system belongs to the system, except on a Mac.
    if modifiers.platform && !MAC {
        return None;
    }
    let held = [
        (modifiers.control, "ctrl"),
        (modifiers.platform, "cmd"),
        (modifiers.alt, "alt"),
        (modifiers.shift, "shift"),
    ];
    let held: Vec<_> = held
        .into_iter()
        .filter_map(|(is_held, name)| is_held.then_some(name))
        .collect();
    from_pressed(&held, &keystroke.key, MAC)
}

impl ShortcutSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("Find a command or keys")));
        let this = cx.weak_entity();
        let events = [
            cx.subscribe(&filter, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.intercept_keystrokes(move |event, window, cx| {
                let taken = this.update(cx, |this, cx| this.press(&event.keystroke, window, cx));
                if taken.unwrap_or(false) {
                    cx.stop_propagation();
                }
            }),
        ];
        Self {
            filter,
            asking: None,
            focus: cx.focus_handle(),
            _events: events,
        }
    }

    fn ask(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = Some(Asking {
            command,
            keys: None,
            is_wrong: false,
        });
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.asking = None;
        cx.notify();
    }

    /// Whether the key was an answer.
    fn press(&mut self, key: &Keystroke, window: &Window, cx: &mut Context<Self>) -> bool {
        if !self.focus.is_focused(window) {
            return false;
        }
        let Some(asking) = &mut self.asking else {
            return false;
        };
        let is_plain = !key.modifiers.modified();
        match key.key.as_str() {
            "escape" if is_plain => self.close(cx),
            "enter" if is_plain && asking.keys.is_some() => self.take(cx),
            // The keyboard has to reach the buttons.
            "tab" if !key.modifiers.control && !key.modifiers.alt => return false,
            _ => {
                let command = asking.command;
                asking.keys = read(key).filter(|keys| !is_for_writing(keys, command));
                asking.is_wrong = asking.keys.is_none();
                cx.notify();
            }
        }
        true
    }

    fn take(&mut self, cx: &mut Context<Self>) {
        if let Some(Asking {
            command,
            keys: Some(keys),
            ..
        }) = self.asking.take()
        {
            change(cx, |values| values.shortcuts.add(command, &keys));
        }
        cx.notify();
    }

    fn question(&self, asking: &Asking, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let shown = match &asking.keys {
            Some(keys) => text(display(keys, MAC), 14., look.fg),
            None => text(t("Press the new keys"), 13., look.muted),
        };
        let taken_from = asking.keys.as_ref().and_then(|keys| {
            let other = settings(cx).shortcuts.used_by(keys, asking.command)?;
            Some(t!(
                "{name} has these keys now and would lose them.",
                name = name(other)
            ))
        });
        let note = match taken_from {
            Some(note) => Some(note),
            None if asking.is_wrong => {
                let held = if MAC { "Cmd" } else { "Ctrl" };
                Some(t!(
                    "Hold {held} or Alt with another key, or use one such as F9.",
                    held
                ))
            }
            None => None,
        };
        row()
            .w_full()
            .flex_wrap()
            .gap(u(8.))
            .p(u(8.))
            .mb(u(6.))
            .rounded(u(8.))
            .bg(c(look.hover))
            .child(
                row()
                    .id("new-keys")
                    .track_focus(&self.focus)
                    .role(Role::Button)
                    .aria_label(t("Press the new keys"))
                    .h(u(30.))
                    .min_w(u(170.))
                    .px(u(12.))
                    .rounded(u(8.))
                    .border_1()
                    .border_color(c(look.accent))
                    .bg(c(look.bg))
                    .child(shown),
            )
            .child(div().flex_1())
            .child(
                quiet_button("no-keys", "x", t("Cancel"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            )
            .when(asking.keys.is_some(), |line| {
                line.child(
                    main_button("use-keys", "check", t("Use these keys"), cx)
                        .on_click(cx.listener(|this, _, _, cx| this.take(cx))),
                )
            })
            .children(note.map(|note| {
                row()
                    .w_full()
                    .gap(u(6.))
                    .child(icon("info", 13., look.muted))
                    .child(crate::widgets::paragraph(note, 12., look.soft).min_w_0())
            }))
    }

    fn line(&self, command: Command, keys: &[String], cx: &mut Context<Self>) -> Stateful<Div> {
        let look = look(cx).clone();
        let id = |part: &str| SharedString::from(format!("{part} {}", command.id()));
        let hover = c(look.hover);
        let is_changed = settings(cx).shortcuts.is_changed(command);
        let chips = keys.iter().enumerate().map(|(index, own)| {
            let taken = own.clone();
            row()
                .h(u(22.))
                .pl(u(7.))
                .pr(u(2.))
                .gap(u(2.))
                .rounded(u(5.))
                .bg(c(look.hover))
                .child(text(display(own, MAC), 12., look.soft))
                .child(
                    icon_button(id(&format!("remove{index}")), "x", t("Remove"), cx)
                        .size(u(18.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            change(cx, |values| values.shortcuts.remove(command, &taken));
                            cx.notify();
                        })),
                )
        });
        let chips: Vec<_> = chips.collect();
        row()
            .id(id("shortcut"))
            .role(Role::Button)
            .aria_label(t!("Add keys for {name}", name = name(command)))
            .tab_index(0)
            .min_h(u(32.))
            .pl(u(6.))
            .gap(u(6.))
            .rounded(u(6.))
            .border_b_1()
            .border_color(c(look.edge))
            .hover(move |style| style.bg(hover))
            .child(
                text(name(command), 13., look.fg)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .children(chips)
            .when(is_changed, |line| {
                line.child(
                    icon_button(id("usual"), "rotate-ccw", t("Use the usual keys again"), cx)
                        .size(u(24.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            change(cx, |values| values.shortcuts.reset(command));
                            cx.notify();
                        })),
                )
            })
            .child(
                icon_button(id("add"), "plus", t("Add keys"), cx)
                    .size(u(24.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.ask(command, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.ask(command, window, cx)))
    }
}

impl Render for ShortcutSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Someone who clicked elsewhere no longer answers.
        if self.asking.is_some() && !self.focus.contains_focused(window, cx) {
            let is_near = self
                .asking
                .as_ref()
                .is_some_and(|asking| asking.keys.is_some());
            if !is_near {
                self.asking = None;
            }
        }
        let wanted = self.filter.read(cx).value();
        let mut rows = column().w_full();
        let mut group = None;
        for &command in Command::ALL {
            let keys = settings(cx).shortcuts.keys(command);
            let asking = self.asking.take_if(|asking| asking.command == command);
            if asking.is_none() && !fits(command, &keys, &wanted) {
                continue;
            }
            if group != Some(command.group()) {
                group = Some(command.group());
                rows = rows.child(heading(command.group().label(), cx).pt(u(12.)).pb(u(5.)));
            }
            rows = rows.child(self.line(command, &keys, cx));
            if let Some(asking) = asking {
                rows = rows.child(self.question(&asking, cx));
                self.asking = Some(asking);
            }
        }
        let nothing = group.is_none().then(|| {
            text(
                t("No command has this name or these keys."),
                13.,
                look(cx).muted,
            )
            .pt(u(12.))
        });
        column()
            .w_full()
            .child(Input::new(&self.filter).cleanable(true))
            .child(rows)
            .children(nothing)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn finds_commands_by_name_and_keys() {
        let keys = ["mod-shift-f".to_owned()];
        assert!(fits(Command::Find, &keys, "find"));
        assert!(fits(Command::Find, &keys, "shift f"));
        assert!(!fits(Command::Find, &keys, "nothing like it"));
        assert!(fits(Command::Find, &[], ""));
        #[cfg(not(target_os = "macos"))]
        assert!(fits(Command::Find, &keys, "Ctrl+Shift+F"));
    }

    #[test]
    fn reads_the_keys_of_a_keyboard() {
        let key = |written: &'static str| read(&Keystroke::parse(written).unwrap());
        #[cfg(not(target_os = "macos"))]
        assert_eq!(key("ctrl-shift-k").as_deref(), Some("mod-shift-k"));
        #[cfg(target_os = "macos")]
        assert_eq!(key("cmd-shift-k").as_deref(), Some("mod-shift-k"));
        assert_eq!(key("f9").as_deref(), Some("f9"));
        assert_eq!(key("k"), None);
    }
}
