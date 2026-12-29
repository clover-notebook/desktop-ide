//! What each version brought, for the start page and a window with all of it.
//!
//! These texts stay in English, like those of the web IDE.

mod entries;

use std::sync::Arc;

use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u, zoom};
use crate::widgets::{Titled, column, medium, paragraph, row, text};

pub use entries::NEWS;

pub struct News {
    pub version: &'static str,
    pub title: &'static str,
    /// One or two sentences, all that the start page has room for.
    pub text: &'static str,
    pub details: &'static [&'static str],
    tone: Tone,
    /// Shapes on 320 × 80 units. `tone`, `back` and `surface` stand for colors.
    drawing: &'static str,
}

/// The color of the theme that a banner is drawn in.
#[derive(Clone, Copy)]
enum Tone {
    Accent,
    Keyword,
    Type,
    Function,
    String,
    Number,
}

impl Tone {
    fn color(self, look: &Look) -> Color {
        match self {
            Self::Accent => look.accent,
            Self::Keyword => look.keyword,
            Self::Type => look.type_,
            Self::Function => look.func,
            Self::String => look.string,
            Self::Number => look.number,
        }
    }
}

impl News {
    fn svg(&self, look: &Look) -> String {
        let tone = self.tone.color(look);
        let css = |color: Color| format!("#{:06x}", color.0 >> 8);
        let surface = css(look.bg.mix(tone, 0.14));
        let drawing = self.drawing.replace("surface", &surface);
        let drawing = drawing.replace("back", &css(look.bg));
        let drawing = drawing.replace("tone", &css(tone));
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="160" viewBox="0 0 320 80"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="0.4"><stop offset="0" stop-color="{}"/><stop offset="0.75" stop-color="{}"/></linearGradient></defs><rect width="320" height="80" fill="url(#g)"/><g fill="none" stroke="{}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{drawing}</g></svg>"#,
            css(look.bg.mix(tone, 0.2)),
            css(look.bg),
            css(tone),
        )
    }

    /// Fills the width that it gets.
    pub fn banner(&self, height: f32, cx: &App) -> Img {
        let picture = Image::from_bytes(ImageFormat::Svg, self.svg(look(cx)).into_bytes());
        img(Arc::new(picture))
            .w_full()
            .h(u(height))
            .object_fit(ObjectFit::Cover)
    }
}

/// The window with everything, which starts at one of them.
pub fn show(first: usize, window: &mut Window, cx: &mut App) {
    let scroll = ScrollHandle::new();
    scroll.scroll_to_top_of_item(first);
    window.open_dialog(cx, move |dialog, window, cx| {
        let room = window.viewport_size().height - px(220. * zoom(cx));
        let articles = NEWS.iter().map(|news| article(news, cx));
        dialog.w(px(660. * zoom(cx))).titled(t("What's new")).child(
            column()
                .id("news")
                .max_h(room)
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .children(articles),
        )
    });
}

fn article(news: &News, cx: &App) -> Div {
    let look = look(cx);
    let details = news.details.iter().map(|detail| {
        row()
            .items_start()
            .gap(u(10.))
            .child(
                div()
                    .flex_none()
                    .mt(u(8.))
                    .size(u(4.))
                    .rounded_full()
                    .bg(c(news.tone.color(look))),
            )
            .child(paragraph(*detail, 13., look.soft).flex_1().min_w_0())
    });
    column()
        .flex_none()
        .pb(u(30.))
        .gap(u(10.))
        .child(
            news.banner(120., cx)
                .rounded(u(10.))
                .border_1()
                .border_color(c(look.edge)),
        )
        .child(
            row()
                .pt(u(4.))
                .gap(u(10.))
                .child(text(news.title, 16., look.fg).font_weight(medium()))
                .child(text(news.version, 12., look.hint)),
        )
        .child(paragraph(news.text, 13.5, look.fg))
        .children(details)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn is_short_and_has_an_own_picture() {
        for (at, news) in NEWS.iter().enumerate() {
            assert!(news.title.len() <= 36, "{}", news.title);
            assert!(news.text.len() <= 150, "{}", news.title);
            assert!((1..=3).contains(&news.details.len()), "{}", news.title);
            let others = &NEWS[at + 1..];
            assert!(others.iter().all(|it| it.drawing != news.drawing));
        }
    }

    #[test]
    fn goes_back_in_time() {
        let parts = |news: &News| {
            let parts = news.version.split('.').map(|part| part.parse::<u32>());
            parts.collect::<Result<Vec<_>, _>>().unwrap()
        };
        assert!(NEWS.is_sorted_by(|newer, older| parts(newer) >= parts(older)));
    }
}
