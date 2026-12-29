//! Files side by side, also the same one twice.

use super::*;
use crate::ask::tell;
use crate::snippets;

impl Workbench {
    /// Shows the file in front a second time, in the other pane. What can only be seen
    /// once moves there.
    pub(super) fn split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first) = self.active_document() else {
            return self.move_to_side(window, cx);
        };
        let first = match &first.read(cx).beside {
            Some(beside) => beside.first.clone(),
            None => first,
        };
        let other = 1 - self.pane;
        let path = first.read(cx).path.clone();
        // One that is already there only comes to the front.
        let there = self.places_of_documents().into_iter();
        let mut there = there.filter(|(pane, _, _)| *pane == other);
        if let Some((pane, tab, _)) = there.find(|(_, _, it)| it.read(cx).path == path) {
            return self.activate(pane, tab, window, cx);
        }
        let Some(second) = self.see_again(&first, window, cx) else {
            return self.move_to_side(window, cx);
        };
        if self.panes.len() == 1 {
            self.panes.push(Pane::default());
        }
        self.pane = 1 - self.pane;
        self.add_tab(Tab::Document(second), window, cx);
    }

    /// Opens a file in the second pane, for the tabs of the last time.
    pub(super) fn open_beside(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.document_at(path, cx);
        if self.panes.len() == 1 && !self.panes[0].tabs.is_empty() {
            self.panes.push(Pane::default());
        }
        self.pane = self.panes.len() - 1;
        let second = first.and_then(|first| self.see_again(&first, window, cx));
        if let Some(second) = second {
            self.add_tab(Tab::Document(second), window, cx);
        } else if self.open_file(path, window, cx).is_none()
            && self.panes[self.pane].tabs.is_empty()
        {
            self.panes.truncate(1);
            self.pane = 0;
        }
    }

    fn see_again(
        &mut self,
        first: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Document>> {
        let second = Document::second_view(first, window, cx)?;
        self.second_views.insert(second.entity_id());
        cx.subscribe_in(&second, window, Self::on_document).detach();
        cx.observe(&second, |_, _, cx| cx.notify()).detach();
        self.code
            .update(cx, |code, cx| code.help_second_view(&second, cx));
        if let Some(editor) = second.read(cx).editor().cloned() {
            self.hints
                .update(cx, |hints, cx| hints.follow(&editor, &second, window, cx));
            snippets::all(cx).update(cx, |all, cx| all.follow(&editor, cx));
        }
        self.follow_breakpoints(&second, cx);
        self.follow_changes(&second, window, cx);
        Some(second)
    }

    /// Moves the tab in front to the other pane.
    pub(super) fn move_to_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.len() == 1 && self.panes[0].tabs.len() < 2 {
            return tell(
                t("Open a second file first. Then one of them can move to the side."),
                window,
                cx,
            );
        }
        let pane = &mut self.panes[self.pane];
        let tab = pane.tabs.remove(pane.active);
        pane.active = pane.active.min(pane.tabs.len().saturating_sub(1));
        // Beside its blocks, the code of a file is what people want to see.
        if let (Tab::Blocks(_), Some(shown)) = (&tab, &self.shown_as_blocks) {
            let is_shown = |tab: &Tab| {
                let document = tab.document();
                document.is_some_and(|document| document.read(cx).path == shown.file)
            };
            pane.active = pane.tabs.iter().position(is_shown).unwrap_or(pane.active);
        }
        let emptied = pane.tabs.is_empty();
        if self.panes.len() == 1 {
            self.panes.push(Pane::default());
        }
        let mut other = 1 - self.pane;
        self.panes[other].tabs.push(tab);
        let at = self.panes[other].tabs.len() - 1;
        if emptied {
            self.panes.remove(self.pane);
            other = 0;
        }
        self.activate(other, at, window, cx);
        self.settle_second_views(window, cx);
    }

    /// Closing one of both views loses nothing.
    pub(super) fn is_seen_twice(&self, document: &Entity<Document>, cx: &App) -> bool {
        document.read(cx).beside.is_some()
            || self.views().iter().any(|view| {
                let beside = &view.read(cx).beside;
                beside
                    .as_ref()
                    .is_some_and(|beside| beside.first == *document)
            })
    }

    /// Puts things right after tabs were closed or moved, or a file got another name: the
    /// first view of a file always stays, and no pane has both.
    pub(super) fn settle_second_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for second in self.views() {
            let Some(beside) = &second.read(cx).beside else {
                continue;
            };
            let (first, is_outdated) = (beside.first.clone(), beside.is_outdated(cx));
            let places = self.places_of_documents();
            let find = |document: &Entity<Document>| {
                let mut places = places.iter();
                let place = places.find(|(_, _, other)| other == document);
                place.map(|(pane, tab, _)| (*pane, *tab))
            };
            let Some((pane, tab)) = find(&second) else {
                continue;
            };
            match find(&first) {
                None => {
                    self.second_views.remove(&second.entity_id());
                    look_as(&first, &second, cx);
                    self.panes[pane].tabs[tab] = Tab::Document(first);
                }
                Some((other, at)) if other == pane => {
                    self.second_views.remove(&second.entity_id());
                    let pane = &mut self.panes[pane];
                    let was_active = pane.active == tab;
                    pane.tabs.remove(tab);
                    let at = if at > tab { at - 1 } else { at };
                    if was_active {
                        pane.active = at;
                        look_as(&first, &second, cx);
                    } else if pane.active > tab {
                        pane.active -= 1;
                    }
                }
                Some(_) if is_outdated => {
                    self.second_views.remove(&second.entity_id());
                    if let Some(again) = self.see_again(&first, window, cx) {
                        self.panes[pane].tabs[tab] = Tab::Document(again);
                    }
                }
                Some(_) => {}
            }
        }
        let open: HashSet<_> = self.views().iter().map(Entity::entity_id).collect();
        self.second_views.retain(|id| open.contains(id));
        cx.notify();
    }

    /// Undo goes on where the last words were written, so that both views have the same
    /// steps. The answer is whether another editor did it.
    pub(super) fn undo_elsewhere(
        &self,
        document: &Entity<Document>,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let read = document.read(cx);
        let Some(writer) = read.writer(cx).filter(|it| Some(it) != read.editor()) else {
            return false;
        };
        let focus = writer.focus_handle(cx);
        // One whose tab is hidden can't be reached.
        if !self.panes.iter().any(|pane| {
            let shown = pane.tabs.get(pane.active).and_then(Tab::document);
            shown.is_some_and(|shown| shown.read(cx).editor() == Some(&writer))
        }) {
            return false;
        }
        let action = action.boxed_clone();
        // It comes through this window again, which is busy with the question now.
        window.defer(cx, move |window, cx| {
            focus.dispatch_action(action.as_ref(), window, cx);
        });
        true
    }
}

/// Gives a document the cursor and the place on the screen that another one has.
fn look_as(document: &Entity<Document>, other: &Entity<Document>, cx: &mut App) {
    let editor = |document: &Entity<Document>, cx: &App| document.read(cx).editor().cloned();
    let (Some(to), Some(from)) = (editor(document, cx), editor(other, cx)) else {
        return;
    };
    let from = from.read(cx);
    let (cursor, scroll) = (from.selected_range(), from.scroll_offset());
    to.update(cx, |editor, cx| {
        editor.set_selected_range(cursor, cx);
        editor.set_scroll_offset(scroll, cx);
    });
}
