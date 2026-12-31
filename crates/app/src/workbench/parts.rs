//! The parts of the window, for people who go through it with the keyboard. In the
//! code, Tab writes, so other keys lead from part to part. Inside of a part, Tab goes
//! from button to button, and Escape leads back to the code.

use super::*;
use gpui_kit::component::WindowExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Title,
    Rail,
    Side,
    /// The lines over the code about others who write along.
    Others,
    Code,
    Panel,
    Status,
}

const ALL: [Part; 7] = [
    Part::Title,
    Part::Rail,
    Part::Side,
    Part::Others,
    Part::Code,
    Part::Panel,
    Part::Status,
];

impl Part {
    /// What screen readers call it.
    fn name(self) -> &'static str {
        match self {
            Part::Title => t("Top bar"),
            Part::Rail => t("Buttons for the side panels"),
            Part::Side => t("Side panel"),
            Part::Others => t("Code together"),
            Part::Code => t("Code"),
            Part::Panel => t("Lower panel"),
            Part::Status => t("Status bar"),
        }
    }
}

/// What has the keyboard while nothing inside of a part has it.
pub(super) struct Parts {
    handles: [FocusHandle; ALL.len()],
    /// What had the keyboard in the last picture, and whether that is new.
    keyboard: Option<FocusHandle>,
    has_moved: bool,
}

impl Parts {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            handles: ALL.map(|_| cx.focus_handle()),
            keyboard: None,
            has_moved: false,
        }
    }

    pub(super) fn of(&self, part: Part) -> &FocusHandle {
        &self.handles[part as usize]
    }

    /// Each picture calls this.
    pub(super) fn note_keyboard(&mut self, window: &Window, cx: &App) {
        let now = window.focused(cx);
        self.has_moved = now != self.keyboard;
        self.keyboard = now;
    }
}

/// The part after this one that is shown, or the one before it.
fn beside(part: Part, forward: bool, is_shown: impl Fn(Part) -> bool) -> Part {
    let count = ALL.len();
    let step = if forward { 1 } else { count - 1 };
    let others = (1..count).map(|far| ALL[(part as usize + far * step) % count]);
    others.into_iter().find(|it| is_shown(*it)).unwrap_or(part)
}

impl Workbench {
    /// Goes around a part when it is drawn.
    pub(super) fn part(&self, part: Part, content: Div, cx: &mut Context<Self>) -> Stateful<Div> {
        content
            .id(("part", part as usize))
            .role(Role::Group)
            .aria_label(part.name())
            .track_focus(self.parts.of(part))
            // A click beside everything leaves the keyboard where it was.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if part == Part::Code {
                    return;
                }
                // A program in the terminal can want it.
                let is_terminal = part == Part::Panel && this.panel == Some(Panel::Terminal);
                if event.keystroke.key == "escape" && !is_terminal {
                    this.focus_editor(window, cx);
                    cx.stop_propagation();
                }
            }))
    }

    /// When a line or a button with the keyboard goes away, its part gets it, or no
    /// shortcut would work anymore.
    pub(super) fn keep_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // It can go to something that only the next picture has, such as a search field.
        if self.parts.has_moved || window.has_active_dialog(cx) {
            return;
        }
        let Some(target) = window.focus_lost_restore_target(cx) else {
            return;
        };
        // An editor out of view gets the keyboard back when it is seen again.
        let parts = ALL.iter().filter(|part| **part != Part::Code);
        if parts
            .map(|part| self.parts.of(*part))
            .any(|part| part.contains(&target, window))
        {
            window.focus(&target, cx);
            window.defer(cx, |window, _| window.refresh());
        } else if !self.parts.of(Part::Code).contains(&target, window) {
            // The whole part went away, such as the last question about someone.
            self.focus_editor(window, cx);
        }
    }

    pub(super) fn go_to_part(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = ALL
            .into_iter()
            .find(|part| self.parts.of(*part).contains_focused(window, cx))
            .unwrap_or(Part::Code);
        let has_side = self.visible_side(self.facts(cx)).is_some();
        let next = beside(now, forward, |part| match part {
            Part::Title | Part::Code => true,
            Part::Rail | Part::Status => !self.focus_mode,
            Part::Side => has_side && !self.focus_mode,
            Part::Others => self.has_together_bars,
            Part::Panel => self.panel.is_some() && !self.focus_mode,
        });
        self.enter_part(next, window, cx);
    }

    /// For a part that was opened a moment ago. The next picture is drawn after this
    /// is called for it, so only the one after that knows what is new.
    pub(super) fn enter_when_shown(&self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, move |_, window, cx| {
            cx.notify();
            cx.on_next_frame(window, move |this, window, cx| {
                if this.focus.contains(this.parts.of(part), window) {
                    this.enter_part(part, window, cx);
                } else if this.side.is_some() {
                    this.enter_when_shown(part, window, cx);
                }
            });
        });
    }

    fn enter_part(&self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let terminal = self.terminals.get(self.terminal);
        match part {
            Part::Code => return self.focus_editor(window, cx),
            Part::Side if self.side == Some(Side::Files) => {
                let explorer = self.explorer.focus_handle(cx);
                return window.focus(&explorer, cx);
            }
            Part::Panel if self.panel == Some(Panel::Terminal) => {
                if let Some(terminal) = terminal {
                    return window.focus(&terminal.focus_handle(cx), cx);
                }
            }
            _ => {}
        }
        // Its first button, or the part itself if it has none.
        let part = self.parts.of(part).clone();
        window.focus(&part, cx);
        window.focus_next(cx);
        if !part.contains_focused(window, cx) {
            window.focus(&part, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn goes_around_and_leaves_out_what_is_hidden() {
        let all = |_| true;
        assert_eq!(beside(Part::Code, true, all), Part::Panel);
        assert_eq!(beside(Part::Status, true, all), Part::Title);
        assert_eq!(beside(Part::Title, false, all), Part::Status);
        let without = |part| !matches!(part, Part::Side | Part::Others | Part::Panel);
        assert_eq!(beside(Part::Rail, true, without), Part::Code);
        assert_eq!(beside(Part::Code, false, without), Part::Rail);
        assert_eq!(beside(Part::Code, true, without), Part::Status);
        assert_eq!(beside(Part::Code, true, |_| false), Part::Code);
    }
}
