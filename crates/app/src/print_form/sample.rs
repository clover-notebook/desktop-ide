//! A small page in each design, for the buttons that choose one.

use std::sync::Arc;

use clover_pdf::File;
use clover_print::{Block, Fonts, Kind, Pages, Section, Titles};
use clover_settings::settings::{Design, Inks, Print};
use clover_settings::themes;
use gpui_kit::RenderImage;

use crate::fonts::{self, CODE_FONT};
use crate::look;

pub const DESIGNS: [Design; 4] = [
    Design::Clover,
    Design::Simple,
    Design::Window,
    Design::Listing,
];
/// Of the picture on a button, before the zoom of the window.
pub const WIDTH: f32 = 70.;
pub const HEIGHT: f32 = 84.;
/// Sharp enough for a large zoom on a fine screen.
const PIXELS: f32 = 4.;
/// Only the upper left part of the page is seen, or nobody could tell what is on it.
const PART: f32 = 0.62;

const CODE: &str = "\
// Greets everyone.
#include <stdio.h>

int main(void) {
    int sum = 0;
    for (int i = 1; i < 9; i++) {
        sum += i * i;
        printf(\"%d\\n\", sum);
    }
    return 0;
}
";

/// None if something in them can't be drawn, which leaves the buttons with their words.
pub fn pictures(inks: Inks) -> Vec<Arc<RenderImage>> {
    let Ok(mut fonts) = Fonts::new(fonts::source(CODE_FONT), false) else {
        return Vec::new();
    };
    let pictures = DESIGNS.map(|design| picture(design, inks, &mut fonts));
    let all: Option<Vec<_>> = pictures.into_iter().collect();
    all.unwrap_or_default()
}

fn picture(design: Design, inks: Inks, fonts: &mut Fonts) -> Option<Arc<RenderImage>> {
    let id = if inks == Inks::Dark { "dark" } else { "light" };
    let theme = look::highlight(&themes::find(id)?.palette, inks == Inks::Dark)?;
    let styles = match inks {
        Inks::Mono => Vec::new(),
        Inks::Light | Inks::Dark => look::colored("c", CODE, &theme),
    };
    let sections = vec![Section {
        name: "main.c".into(),
        blocks: vec![Block::new(Kind::Code, None, CODE, &styles, 4)],
    }];
    let options = Print {
        design,
        colors: inks,
        text_size: 14.,
        title_page: false,
        contents: false,
        ..Print::default()
    };
    let pages = Pages::new(sections, options, Titles::default(), fonts, false);
    let pdf = pages.pdf(fonts, &|| true)?.ok()?;
    let file = File::open(pdf, "").ok()?;
    let scale = WIDTH * PIXELS / (file.sizes.first()?.0 * PART);
    let (width, height) = ((WIDTH * PIXELS) as u32, (HEIGHT * PIXELS) as u32);
    crate::pdf_page::draw(&file, 0, scale.into(), 0, width, height)
}
