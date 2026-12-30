//! Running the program again after each save, so that its output follows the code.

use std::time::Duration;

use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use super::run::Goal;
use crate::document::Document;
use crate::look::{look, u};
use crate::widgets::{Reachable, hint, row, text};

const STEP: Duration = Duration::from_millis(40);
/// A program that ends slowly gets five seconds. After that the next save tries again.
const STEPS: usize = 125;

/// Whether each save runs the program.
#[derive(Default)]
pub(super) struct Rerun {
    pub is_on: bool,
    /// This start wasn't asked for with a key, so the keyboard stays in the code.
    pub is_starting: bool,
    waiting: Option<Task<()>>,
}

impl Workbench {
    pub(super) fn toggle_rerun(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rerun = Rerun {
            is_on: !self.rerun.is_on,
            ..Rerun::default()
        };
        if self.rerun.is_on && !self.is_running(cx) {
            self.run_by_itself(window, cx);
        }
        cx.notify();
    }

    /// After someone saved a file. Saves that a run or a pause in typing makes don't count.
    pub(super) fn run_after_save(
        &mut self,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = document.read(cx);
        let is_text = document.notebook().is_some() || document.language == "markdown";
        if self.rerun.is_on && !is_text {
            self.run_by_itself(window, cx);
        }
    }

    fn run_by_itself(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop(cx);
        self.rerun.waiting = Some(cx.spawn_in(window, async move |this, cx| {
            for _ in 0..STEPS {
                let is_busy = this.read_with(cx, |this, cx| {
                    this.runner.is_building() || this.is_running(cx)
                });
                if !is_busy.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(STEP).await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.rerun.is_starting = true;
                this.run(Goal::Run, window, cx);
            });
        }));
    }

    pub(super) fn render_rerun(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.rerun.is_on {
            return None;
        }
        let look = look(cx).clone();
        let stop = t("Runs again after each save. Click to stop that");
        let button = row()
            .id("rerun")
            .role(Role::Button)
            .reachable(cx)
            .aria_label(stop)
            .child(text(t("Runs after each save"), 12., look.accent))
            .tooltip(hint(stop.to_owned()))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_rerun(window, cx)));
        Some(button.gap(u(6.)).into_any_element())
    }
}
