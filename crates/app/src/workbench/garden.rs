//! Opens the project as a garden.

use gpui_kit::*;

use super::{Tab, Workbench};
use crate::garden_page::{GardenEvent, GardenPage};

impl Workbench {
    pub(super) fn show_garden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.folder.clone() else {
            return;
        };
        let mut places = self.panes.iter().enumerate().flat_map(|(pane, tabs)| {
            let tabs = tabs.tabs.iter().enumerate();
            tabs.map(move |(tab, content)| (pane, tab, content))
        });
        let open = places.find_map(|(pane, tab, content)| match content {
            Tab::Garden(page) if page.read(cx).is_of(&root) => Some((pane, tab)),
            _ => None,
        });
        if let Some((pane, tab)) = open {
            return self.activate(pane, tab, window, cx);
        }
        let git = self.git.read(cx);
        let repository = git.repository().filter(|_| git.is_ready()).cloned();
        let page = cx.new(|cx| GardenPage::new(root, repository, cx));
        cx.subscribe_in(&page, window, |this, _, event, window, cx| {
            let GardenEvent::Open(path) = event;
            this.open_file(path, window, cx);
        })
        .detach();
        self.add_tab(Tab::Garden(page), window, cx);
    }
}
