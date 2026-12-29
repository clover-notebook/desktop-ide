//! What a program draws with `plot.h`, `picture.h` and `sound.h`, beside its output.

use std::path::Path;
use std::sync::Arc;

use clover_cells::alone::Event;
use clover_words::t;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u};
use crate::notebook::{ChartView, PictureView, SoundView};
use crate::sides::Sides;
use crate::widgets::{column, icon_button, paragraph, row, text};

pub struct DrawnPanel {
    /// Where saved pictures go first.
    folder: Arc<Path>,
    charts: Vec<Entity<ChartView>>,
    pictures: Vec<Entity<PictureView>>,
    sounds: Vec<Entity<SoundView>>,
    /// What was wrong with a drawing. The program goes on.
    problem: Option<String>,
}

pub enum DrawnPanelEvent {
    Hide,
}

impl EventEmitter<DrawnPanelEvent> for DrawnPanel {}

impl DrawnPanel {
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.into(),
            charts: Vec::new(),
            pictures: Vec::new(),
            sounds: Vec::new(),
            problem: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.charts.is_empty()
            && self.pictures.is_empty()
            && self.sounds.is_empty()
            && self.problem.is_none()
    }

    pub fn add(&mut self, event: Event, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        match event {
            Event::Charts(charts) => {
                self.charts.truncate(charts.len());
                for (index, chart) in charts.into_iter().enumerate() {
                    match self.charts.get(index) {
                        // It keeps its picture until the new one is ready.
                        Some(view) => view.update(cx, |view, cx| view.change(chart, cx)),
                        None => {
                            let chart = Arc::new(chart);
                            let view = cx.new(|cx| ChartView::new(chart, &folder, false, cx));
                            self.charts.push(view);
                        }
                    }
                }
            }
            Event::Picture(picture) => {
                let view = cx.new(|cx| PictureView::new(picture, folder, cx));
                self.pictures.push(view);
            }
            Event::Sound(sound) => {
                let view = cx.new(|cx| SoundView::new(sound, folder, cx));
                self.sounds.push(view);
            }
            Event::Refused(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }
}

impl Render for DrawnPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let hide = icon_button("hide-drawn", "x", t("Hide what the program draws"), cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawnPanelEvent::Hide)));
        let head = row()
            .flex_none()
            .h(u(36.))
            .ps(u(14.))
            .pe(u(6.))
            .child(text(t("Drawn by the program"), 12., look.muted).truncate())
            .child(div().flex_1())
            .child(hide);
        let problem = self.problem.clone().map(|problem| {
            let words = t!("{problem} Nothing after it is shown.", problem);
            paragraph(words, 12.5, look.bad)
        });
        let list = column()
            .w_full()
            .px(u(14.))
            .pb(u(14.))
            .gap(u(16.))
            .children(problem)
            .children(self.charts.clone())
            .children(self.pictures.clone())
            .children(self.sounds.clone());
        column()
            .size_full()
            .border_start()
            .border_color(c(look.edge))
            .child(head)
            .child(
                div()
                    .id("drawn")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(list),
            )
    }
}
