//! Keeps the list of what is left to do up to date while people see it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use clover_project::todos::Finder;
use gpui_kit::*;

use super::testing::is_of_others;
use super::{Side, Workbench};
use crate::notebook::{file_of, with_cells};
use crate::todo_panel::{TodoEvent, TodoPanel};

/// After the last letter that someone typed.
const PAUSE: Duration = Duration::from_millis(400);

#[derive(Default)]
pub(super) struct Todos {
    /// The list of files that was looked through last, or nothing if a text changed.
    looked_at: Option<Arc<Vec<PathBuf>>>,
    finder: Arc<Mutex<Finder>>,
    looking: Option<Task<()>>,
}

impl Workbench {
    /// Runs after every change here.
    pub(super) fn follow_todos(&mut self, cx: &mut Context<Self>) {
        let looked_at = self.todos.looked_at.as_ref();
        let is_new = looked_at.is_none_or(|files| !Arc::ptr_eq(files, &self.files));
        if self.side != Some(Side::Todo) || !is_new {
            return;
        }
        let pause = match looked_at {
            Some(_) => PAUSE,
            None => Duration::ZERO,
        };
        self.look_for_todos(pause, cx);
    }

    /// A text is different.
    pub(super) fn todos_changed(&mut self, cx: &mut Context<Self>) {
        if self.side == Some(Side::Todo) {
            self.look_for_todos(PAUSE, cx);
        } else {
            self.todos.looked_at = None;
        }
    }

    fn look_for_todos(&mut self, pause: Duration, cx: &mut Context<Self>) {
        self.todos.looked_at = Some(self.files.clone());
        self.todos.looking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let Ok((root, (mut files, mut open), finder)) = this.update(cx, |this, cx| {
                let finder = this.todos.finder.clone();
                (this.folder.clone(), this.files_and_texts(cx), finder)
            }) else {
                return;
            };
            let inside = root.clone();
            let work = cx.background_executor().spawn(async move {
                if let Some(root) = inside {
                    files.retain(|path| !is_of_others(path, &root));
                }
                let mut files = with_cells(&files, &mut open);
                // The cells of a notebook stay in their order.
                files.sort_by(|a, b| file_of(a).cmp(file_of(b)));
                let mut finder = finder.lock().unwrap_or_else(PoisonError::into_inner);
                finder.find(&files, &open)
            });
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.todo_panel
                    .update(cx, |panel, cx| panel.show(root, found, cx));
            });
        }));
    }

    pub(super) fn on_todos(
        &mut self,
        _: &Entity<TodoPanel>,
        event: &TodoEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let TodoEvent::Open(path, range) = event;
        self.open_range(path, range.clone(), window, cx);
    }
}
