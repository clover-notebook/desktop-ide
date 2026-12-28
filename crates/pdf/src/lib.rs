//! PDF files: their pages as pictures, their text, links and contents.
//!
//! A file can be anyone's. So nothing in it is ever run, a broken page is an error
//! instead of a crash, and lists that lead back to themselves end.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::object::ObjectIdentifier;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings, render_into};

mod links;
mod words;

pub use links::{Entry, Goal, Link};
pub use words::{Letter, Words};

/// Numbers in points, a 72nd of an inch, from the upper left corner of a page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    pub fn contains(&self, across: f32, down: f32) -> bool {
        (self.left..=self.right).contains(&across) && (self.top..=self.bottom).contains(&down)
    }

    fn with(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// It has a password, and the one that was given isn't right.
    Password,
    /// Protected in a way that we can't read.
    Protected,
    Broken,
}

/// Part of a page, from its left to its right edge.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and an opaque alpha for each pixel.
    pub pixels: Vec<u8>,
}

pub struct File {
    pdf: Pdf,
    /// The width and the height of each page as it is shown.
    pub sizes: Vec<(f32, f32)>,
    numbers: HashMap<ObjectIdentifier, usize>,
}

/// Runs what reads a file that may be broken in a way that nobody thought of.
fn careful<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}

/// From the numbers of the file to those of `Area`.
fn to_page(page: &Page<'_>) -> Affine {
    page.initial_transform(true).to_kurbo()
}

impl File {
    pub fn open(bytes: Vec<u8>, password: &str) -> Result<Self, Problem> {
        let pdf = careful(|| Pdf::new_with_password(bytes, password)).ok_or(Problem::Broken)?;
        let pdf = pdf.map_err(|error| match error {
            LoadPdfError::Decryption(DecryptionError::PasswordProtected) => Problem::Password,
            LoadPdfError::Decryption(_) => Problem::Protected,
            LoadPdfError::Invalid => Problem::Broken,
        })?;
        let read = careful(|| {
            let pages = pdf.pages().iter().enumerate();
            let known = pages.map(|(number, page)| {
                let id = page.raw().obj_id();
                (page.render_dimensions(), id.map(|id| (id, number)))
            });
            let (sizes, numbers): (Vec<_>, Vec<_>) = known.unzip();
            (sizes, numbers.into_iter().flatten().collect())
        });
        let (sizes, numbers) = read.ok_or(Problem::Broken)?;
        if sizes.is_empty() {
            return Err(Problem::Broken);
        }
        Ok(Self {
            pdf,
            sizes,
            numbers,
        })
    }

    pub fn title(&self) -> Option<String> {
        let title = self.pdf.metadata().title.as_ref()?;
        let title = links::written(title);
        Some(title.trim().to_owned()).filter(|title| !title.is_empty())
    }

    /// Draws `height` rows of pixels of a page from `top` on, with `scale` pixels for
    /// a point. `None` if the page can't be drawn.
    pub fn draw(
        &self,
        page: usize,
        scale: f32,
        top: u32,
        width: u32,
        height: u32,
    ) -> Option<Picture> {
        let (Ok(across), Ok(down)) = (u16::try_from(width), u16::try_from(height)) else {
            return None;
        };
        if across == 0 || down == 0 {
            return None;
        }
        careful(|| {
            let page = self.pdf.pages().get(page)?;
            let mut context = RenderContext::new(across, down);
            let place = Affine::translate((0., -f64::from(top))) * Affine::scale(scale.into());
            render_into(
                page,
                &RenderCache::new(),
                &InterpreterSettings::default(),
                &RenderSettings::default(),
                &mut context,
                place * to_page(page),
            );
            context.flush();
            let mut picture = Pixmap::new(across, down);
            let paper = RasterizerSettings {
                target_init: TargetInit::Clear(WHITE),
                ..Default::default()
            };
            context.render_with(&mut picture, &mut Resources::default(), paper);
            Some(Picture {
                width,
                height,
                pixels: picture.data_as_u8_slice().to_vec(),
            })
        })
        .flatten()
    }

    pub fn words(&self, page: usize) -> Words {
        let read = || Some(words::read(self.pdf.pages().get(page)?));
        careful(read).flatten().unwrap_or_default()
    }

    pub fn links(&self, page: usize) -> Vec<Link> {
        let read = || Some(self.links_of(self.pdf.pages().get(page)?));
        careful(read).flatten().unwrap_or_default()
    }

    /// The chapters that the file lists, each before those inside of it.
    pub fn contents(&self) -> Vec<Entry> {
        careful(|| self.read_contents()).unwrap_or_default()
    }
}
