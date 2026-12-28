//! Shows how a type lies in the memory, and again after the code changed.

use std::time::Duration;

use clover_language::layout::Layout;
use clover_language::lsp_types::Location;
use gpui_kit::*;

use super::{Panel, Workbench};
use crate::ask::tell;
use crate::code::hierarchy::known_place;
use crate::code::layout::Wanted;
use crate::type_layout::{TypeLayout, TypeLayoutEvent};

/// After the last letter that someone typed.
const PAUSE: Duration = Duration::from_millis(500);

impl Workbench {
    pub(super) fn show_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((asked, _)) = self.at_cursor(window, cx) else {
            return;
        };
        let wanted = Wanted::At(asked.place());
        let answer = self.code.update(cx, |code, cx| code.layout(wanted, cx));
        self.asking_layout = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(layout) => {
                    this.put_layout(layout, cx);
                    this.show_panel(Panel::TypeLayout, cx);
                }
                Err(why) => tell(why, window, cx),
            });
        }));
    }

    fn put_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        let sheets = self.code.read(cx).sheets();
        let uri = &layout.place.uri;
        let parts = layout.parts.iter();
        let places = parts.map(|part| known_place(Location::new(uri.clone(), part.place), &sheets));
        let places = places.collect();
        self.type_layout
            .update(cx, |view, cx| view.show(layout, places, cx));
    }

    /// Any file can change how large something is, so this doesn't look which one it was.
    pub(super) fn layout_changed(&mut self, cx: &mut Context<Self>) {
        if self.panel == Some(Panel::TypeLayout) {
            self.ask_layout_again(PAUSE, cx);
        }
    }

    pub(super) fn ask_layout_again(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let layout = self.type_layout.read(cx).layout();
        let Some(known) = layout.map(|it| (it.place.uri.clone(), it.name.clone())) else {
            return;
        };
        self.asking_layout = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let answer = this.update(cx, |this, cx| {
                let wanted = Wanted::Known(known.0, known.1);
                this.code.update(cx, |code, cx| code.layout(wanted, cx))
            });
            let Ok(answer) = answer else { return };
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(layout) => this.put_layout(layout, cx),
                Err(why) => this.type_layout.update(cx, |view, cx| view.fail(why, cx)),
            });
        }));
    }

    pub(super) fn on_type_layout(
        &mut self,
        _: &Entity<TypeLayout>,
        event: &TypeLayoutEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let TypeLayoutEvent::Open(path, place) = event;
        self.show_place(path, *place, window, cx);
    }
}
