//! Opens the drawing of the memory, starts recordings and shows their lines.

use std::path::Path;

use gpui_kit::*;

use super::run::Goal;
use super::{Tab, Workbench};
use crate::drawing_page::{DrawingEvent, DrawingPage};
use crate::notebook::{cell_of, file_of};

impl Workbench {
    pub(super) fn place_of_drawing(&self) -> Option<(usize, usize, Entity<DrawingPage>)> {
        let mut panes = self.panes.iter().enumerate();
        panes.find_map(|(pane, tabs)| {
            let mut tabs = tabs.tabs.iter().enumerate();
            tabs.find_map(|(tab, it)| match it {
                Tab::Drawing(page) => Some((pane, tab, page.clone())),
                _ => None,
            })
        })
    }

    /// Shows it beside the code, because both belong together.
    pub(super) fn show_drawing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.panes[self.pane].active;
        let page = match self.place_of_drawing() {
            Some((pane, tab, page)) => {
                self.activate(pane, tab, window, cx);
                page
            }
            None => {
                let debugger = self.debugger.clone();
                let page = cx.new(|cx| DrawingPage::new(debugger, cx));
                cx.subscribe_in(&page, window, Self::on_drawing).detach();
                self.add_tab(Tab::Drawing(page.clone()), window, cx);
                page
            }
        };
        if self.panes.len() == 1 && self.panes[0].tabs.len() > 1 {
            let was_in_front = self.place_of_drawing().is_some_and(|it| it.1 == before);
            self.split(window, cx);
            // The file that was in front stays there.
            if !was_in_front && let [code, _] = &mut self.panes[..] {
                code.active = before.min(code.tabs.len().saturating_sub(1));
            }
        }
        window.focus(&page.focus_handle(cx), cx);
        self.follow_drawing(cx);
    }

    /// Runs after every change here.
    pub(super) fn follow_drawing(&mut self, cx: &mut Context<Self>) {
        let is_seen = self
            .place_of_drawing()
            .is_some_and(|(pane, tab, _)| self.panes[pane].active == tab);
        let debugger = self.debugger.clone();
        // It tells everyone about a change, also this window.
        if debugger.read(cx).draws() != is_seen {
            debugger.update(cx, |debugger, cx| debugger.set_drawing(is_seen, cx));
        }
    }

    pub(super) fn record_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_drawing(window, cx);
        // What runs is the file in front, on the other side.
        if self.panes.len() > 1 {
            self.pane = 1 - self.pane;
        }
        self.debugger.update(cx, |debugger, _| {
            debugger.forget_cursor();
            debugger.record_next(true);
        });
        self.run(Goal::Debug, window, cx);
    }

    fn on_drawing(
        &mut self,
        _: &Entity<DrawingPage>,
        event: &DrawingEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DrawingEvent::Record => self.record_run(window, cx),
            // Now the keys are for its steps.
            DrawingEvent::Finished => self.show_drawing(window, cx),
            DrawingEvent::Open(path, line) => self.mark_recorded(path, *line, window, cx),
        }
    }

    /// Shows the line of a recording in the code beside it. The keys stay with the
    /// timeline.
    pub(super) fn mark_recorded(
        &mut self,
        path: &Path,
        line: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pane, _, page)) = self.place_of_drawing() else {
            return;
        };
        if self.panes.len() < 2 {
            return;
        }
        let (before, focused) = (self.pane, window.focused(cx));
        let is_open = self.document_at(file_of(path), cx).is_some();
        if !is_open || before == pane {
            self.pane = 1 - pane;
        }
        let Some(document) = self.open_place(path, window, cx) else {
            return;
        };
        if cell_of(path).is_none() {
            document.update(cx, |document, cx| document.go_to(line, 1, window, cx));
        } else if let Some((_, cell)) = cell_of(path) {
            document.update(cx, |document, cx| {
                document.go_to_cell(cell, line, 1, window, cx);
            });
        }
        if before == pane {
            self.pane = pane;
            let focus = page.focus_handle(cx);
            window.focus(&focused.unwrap_or(focus), cx);
            // A cell would take the keys once it is drawn.
            if let Some(notebook) = document.read(cx).notebook().cloned() {
                notebook.update(cx, |notebook, _| notebook.leave_focus());
            }
        }
    }
}
