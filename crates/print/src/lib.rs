//! Code on pages with a design: file names, line numbers, colors, a title page and a
//! list of the files. It becomes a PDF or a web page, and pictures are drawn from the
//! PDF, so that all of them look the same.
//!
//! The designs, sizes and colors are those of `src/print` in the web IDE.

mod brand;
mod clover;
mod drawing;
mod fonts;
mod pages;
mod pdf;
mod text;
mod web;

pub use clover_page::{Style, Styles};
use clover_settings::settings::Print;

use drawing::Drawer;
use pages::Plan;

pub use drawing::Titles;
pub use fonts::{Fonts, Source};
pub use text::{Block, Kind, Section};

/// Files that are divided into pages.
pub struct Pages {
    sections: Vec<Section>,
    options: Print,
    titles: Titles,
    plan: Plan,
}

impl Pages {
    /// The last page of a picture can end where its code does (`ends_early`).
    pub fn new(
        sections: Vec<Section>,
        options: Print,
        titles: Titles,
        fonts: &Fonts,
        ends_early: bool,
    ) -> Self {
        let plan = Plan::new(&sections, &options, fonts.letter, ends_early);
        Self {
            sections,
            options,
            titles,
            plan,
        }
    }

    pub fn count(&self) -> usize {
        self.plan.pages.len()
    }

    fn drawer(&self, fonts: &Fonts) -> Drawer<'_> {
        Drawer {
            sections: &self.sections,
            options: &self.options,
            titles: &self.titles,
            plan: &self.plan,
            letter: fonts.letter,
        }
    }

    /// Asks before each page whether the PDF is still wanted, and is `None` if not.
    pub fn pdf(
        &self,
        fonts: &mut Fonts,
        goes_on: &dyn Fn() -> bool,
    ) -> Option<Result<Vec<u8>, String>> {
        pdf::make(&self.drawer(fonts), fonts, goes_on)
    }

    /// `font` is the name of the code font, for one that isn't ours. With `prints`, the
    /// browser asks for a printer at once.
    pub fn web(&self, fonts: &mut Fonts, font: &str, prints: bool) -> String {
        web::make(&self.drawer(fonts), fonts, font, prints)
    }
}
