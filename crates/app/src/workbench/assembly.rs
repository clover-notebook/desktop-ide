//! Opens the machine code of a file beside its text and keeps it up to date.

use std::path::PathBuf;
use std::time::Duration;

use clover_words::t;
use gpui_kit::*;

use super::{Pane, Tab, Workbench};
use crate::assembly_page::{AssemblyEvent, AssemblyPage};
use crate::code::assembly::Stop;
use crate::document::Document;

/// After the last letter that someone typed.
const PAUSE: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct Shown {
    /// Nothing if the code has to be asked for again.
    file: Option<PathBuf>,
    asking: Option<(Stop, Task<()>)>,
    pause: Option<Task<()>>,
}

impl Workbench {
    pub(super) fn assembly_page(&self) -> Option<Entity<AssemblyPage>> {
        let mut tabs = self.panes.iter().flat_map(|pane| &pane.tabs);
        tabs.find_map(|tab| match tab {
            Tab::Assembly(page) => Some(page.clone()),
            _ => None,
        })
    }

    pub(super) fn is_assembly_seen(&self) -> bool {
        self.panes.iter().any(|pane| {
            let tab = pane.tabs.get(pane.active);
            matches!(tab, Some(Tab::Assembly(_)))
        })
    }

    /// The text stays in front, and the machine code comes beside it.
    pub(super) fn show_assembly(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text_pane = self.pane;
        if self.assembly_page().is_some() {
            let place = self.panes.iter().enumerate().find_map(|(pane, tabs)| {
                let mut tabs = tabs.tabs.iter();
                let tab = tabs.position(|tab| matches!(tab, Tab::Assembly(_)))?;
                Some((pane, tab))
            });
            if let Some((pane, tab)) = place {
                self.activate(pane, tab, window, cx);
            }
        } else {
            let page = cx.new(|_| AssemblyPage::default());
            cx.subscribe_in(&page, window, Self::on_assembly).detach();
            if self.panes.len() == 1 && !self.panes[0].tabs.is_empty() {
                self.panes.push(Pane::default());
            }
            self.pane = if self.panes.len() == 1 {
                0
            } else {
                1 - text_pane
            };
            self.add_tab(Tab::Assembly(page), window, cx);
        }
        if self.pane != text_pane && self.panes.len() > text_pane {
            let tab = self.panes[text_pane].active;
            self.activate(text_pane, tab, window, cx);
        }
        self.assembly.file = None;
        self.follow_assembly(cx);
    }

    /// Runs after every change here.
    pub(super) fn follow_assembly(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.assembly_page().filter(|_| self.is_assembly_seen()) else {
            return;
        };
        // With the page in front, it stays about the last file.
        let document = self.active_document().or_else(|| {
            let last = self.last_document.as_ref()?.upgrade()?;
            self.documents().contains(&last).then_some(last)
        });
        let has_code = |document: &Entity<Document>| {
            let document = document.read(cx);
            document.notebook().is_some() || matches!(document.language, "c" | "cpp")
        };
        let Some(document) = document.filter(has_code) else {
            return;
        };
        let path = document.read(cx).path.clone();
        if self.assembly.file.as_ref() != Some(&path) {
            self.assembly.file = Some(path.clone());
            self.assembly.pause = None;
            page.update(cx, |page, cx| page.look_at(path, cx));
            self.ask_assembly(document.clone(), cx);
        }
        let cursor = {
            let document = document.read(cx);
            let text = match document.notebook() {
                Some(notebook) => notebook.read(cx).path_of_chosen(),
                None => Some(document.path.clone()),
            };
            let editor = document.editor_in_use(cx);
            let line = editor.map(|editor| editor.read(cx).cursor_position().line);
            text.zip(line)
        };
        page.update(cx, |page, cx| page.follow(cursor, cx));
    }

    /// Any text can be a header of the file, so this doesn't look which one it was.
    pub(super) fn assembly_changed(&mut self, cx: &mut Context<Self>) {
        if self.assembly_page().is_none() {
            return;
        }
        self.assembly.pause = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, cx| {
                this.assembly.file = None;
                this.follow_assembly(cx);
            });
        }));
    }

    fn ask_assembly(&mut self, document: Entity<Document>, cx: &mut Context<Self>) {
        let Some(page) = self.assembly_page() else {
            return;
        };
        // It is asked again once they are known.
        if self.runner.compilers.is_none() {
            return;
        }
        let speed = page.read(cx).speed();
        let code = self.code.read(cx);
        let (stop, answer) = code.assembly(document.read(cx), speed, cx);
        let task = cx.spawn(async move |_, cx| {
            let answer = answer.await;
            page.update(cx, |page, cx| match answer {
                Ok(Some(code)) => page.show(code, cx),
                Ok(None) => {}
                Err(why) => page.fail(why, cx),
            });
        });
        self.assembly.asking = Some((stop, task));
    }

    fn on_assembly(
        &mut self,
        _: &Entity<AssemblyPage>,
        event: &AssemblyEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AssemblyEvent::Open(path, line) => self.go_to_place(path, *line + 1, 1, window, cx),
            AssemblyEvent::Ask => {
                self.assembly.file = None;
                self.follow_assembly(cx);
            }
        }
    }

    pub(super) fn name_of_assembly(page: &AssemblyPage) -> String {
        let name = page.name();
        match name.is_empty() {
            true => t("Machine code").to_owned(),
            false => t!("Machine code of {name}", name),
        }
    }
}
