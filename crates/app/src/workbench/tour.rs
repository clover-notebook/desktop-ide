//! The guided tour: when it is offered, and the panels that it opens for a while.

use clover_settings::commands::Command;
use gpui_kit::*;

use super::{Panel, Side, Workbench};
use crate::look::zoom;
use crate::sides::Sides;
use crate::tour::{Opens, Tour, TourEvent, invitation};

/// Below this width, a panel would leave no room for the card.
const ROOM_FOR_PANELS: f32 = 800.;

/// The tour while it is open, and how the window was before it.
pub(super) struct Guided {
    pub(super) view: Entity<Tour>,
    before: (Option<Side>, Option<Panel>, bool),
    _events: Subscription,
}

impl Workbench {
    pub(super) fn start_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.answer_invitation(cx);
        let view = cx.new(|cx| Tour::new(window, cx));
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            TourEvent::Moved => this.follow_tour(window, cx),
            TourEvent::End => this.end_tour(window, cx),
            TourEvent::Run(command) => this.run_command(*command, window, cx),
        });
        self.guided = Some(Guided {
            view,
            before: (self.side, self.panel, self.focus_mode),
            _events: events,
        });
        self.focus_mode = false;
        self.follow_tour(window, cx);
    }

    /// Opens what the current stop shows, and closes what the last one opened.
    fn follow_tour(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(guided) = &self.guided else { return };
        let has_room = f32::from(window.viewport_size().width) / zoom(cx) >= ROOM_FOR_PANELS;
        let opens = guided.view.read(cx).opens().filter(|_| has_room);
        (self.side, self.panel, _) = guided.before;
        if !has_room {
            self.side = None;
        }
        match opens {
            Some(Opens::Files) => self.side = Some(Side::Files),
            // The terminals can be in a window of their own.
            Some(Opens::Terminal) if self.is_apart() => self.panel = Some(Panel::Problems),
            Some(Opens::Terminal) => self.panel = Some(Panel::Terminal),
            None => {}
        }
        cx.notify();
    }

    pub(super) fn end_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(guided) = self.guided.take() {
            (self.side, self.panel, self.focus_mode) = guided.before;
            self.focus_editor(window, cx);
            cx.notify();
        }
    }

    /// Any other command ends the tour, because people want to see what it does.
    pub(super) fn leave_tour_for(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stays = [
            Command::ZoomIn,
            Command::ZoomOut,
            Command::ZoomReset,
            Command::Quit,
        ];
        if !stays.contains(&command) {
            self.end_tour(window, cx);
        }
    }

    fn answer_invitation(&mut self, cx: &mut Context<Self>) {
        self.session.tour_offered = true;
        self.save_session(cx);
        cx.notify();
    }

    /// Only for people who never opened anything, and only over the start page.
    pub(super) fn render_invitation(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let is_new = !self.session.tour_offered
            && self.session.recent_files.is_empty()
            && self.session.recent_folders.is_empty();
        if !is_new || self.active_tab().is_some() || self.guided.is_some() {
            return None;
        }
        let card = invitation(
            cx.listener(|this, _, window, cx| this.start_tour(window, cx)),
            cx.listener(|this, _, _, cx| this.answer_invitation(cx)),
            cx,
        );
        let place = div().absolute().end(crate::look::u(18.));
        Some(
            place
                .bottom(crate::look::u(45.))
                .child(card)
                .into_any_element(),
        )
    }
}
