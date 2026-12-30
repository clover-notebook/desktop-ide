//! The window that prints code with a design. Its preview is the PDF that Save writes,
//! so nothing looks different on paper.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use clover_cells::media::encode_png;
use clover_pdf::File;
use clover_print::{Fonts, Pages, Section, Titles};
use clover_settings::settings::{Design, Inks, Paper, Print};
use clover_words::{plural, t};
use clover_workspace::zip::Writer;
use gpui_kit::component::WindowExt;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{prelude::*, *};
use jiff::ZonedDateTime;

use crate::code_form::option;
use crate::dates;
use crate::fonts;
use crate::look::{c, look, u, zoom};
use crate::pdf_page::PdfPage;
use crate::preferences::{change, settings};
use crate::repository_form::part;
use crate::save_file::{file_name, save_file};
use crate::sides::Sides;
use crate::widgets::Titled;
use crate::widgets::{
    Reachable, column, icon_button, main_button, paragraph, quiet_button, row, text,
};
use crate::workbench::export::leave_for_browser;

mod content;
mod sample;

use content::Files;

/// After the last letter that someone typed.
const PAUSE: Duration = Duration::from_millis(250);
/// More than these are easier to read as a PDF.
const MOST_PICTURES: usize = 50;
/// Files and pages after which people see how far it is.
const SLOW: usize = 200;
/// Pixels of a picture for each point on paper.
const SHARPNESS: f32 = 3.;
const SMALLEST_TEXT: f32 = 6.;
const LARGEST_TEXT: f32 = 14.;

/// What someone can choose to print.
pub struct Choice {
    pub label: &'static str,
    /// The first title.
    pub title: String,
    pub files: Vec<PathBuf>,
}

pub struct Around {
    pub choices: Vec<Choice>,
    /// Texts that are open, which can be newer than the files.
    pub open: HashMap<PathBuf, String>,
    pub root: Option<PathBuf>,
    /// Where a new file is saved first.
    pub folder: PathBuf,
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Pdf,
    Web,
    Pictures,
}

/// The texts of the chosen files in the colors of the paper, to make them only once.
struct Known {
    choice: usize,
    inks: Inks,
    sections: Vec<Section>,
    without: usize,
}

/// What the work in the background shares. One at a time has it.
#[derive(Default)]
struct Kept {
    known: Option<Known>,
    fonts: Option<Fonts>,
}

/// Everything that one PDF needs.
struct Job {
    files: Files,
    choice: usize,
    options: Print,
    titles: Titles,
    font: String,
    has_ligatures: bool,
    tab_width: usize,
    kept: Arc<Mutex<Kept>>,
    /// Which one is wanted now, and which one this is.
    wanted: Option<(Arc<AtomicU64>, u64)>,
    /// Files that were read and pages that were made.
    done: Arc<AtomicUsize>,
}

struct Made {
    pdf: Vec<u8>,
    count: usize,
    without: usize,
}

struct PrintForm {
    around: Around,
    choice: usize,
    format: Format,
    options: Print,
    title: Entity<InputState>,
    subtitle: Entity<InputState>,
    author: Entity<InputState>,
    preview: Entity<PdfPage>,
    kept: Arc<Mutex<Kept>>,
    wanted: Arc<AtomicU64>,
    /// Pages, and files without a text.
    made: Option<(usize, usize)>,
    is_working: bool,
    /// Of the preview that is being made.
    done: Arc<AtomicUsize>,
    /// Something to read, and whether it is a problem.
    message: Option<(String, bool)>,
    samples: Vec<Arc<RenderImage>>,
    samples_of: Option<Inks>,
}

impl Job {
    fn goes_on(&self) -> bool {
        let wanted = self.wanted.as_ref();
        wanted.is_none_or(|(now, this)| now.load(Ordering::Relaxed) == *this)
    }

    /// Before each file and each page.
    fn next(&self) -> bool {
        self.done.fetch_add(1, Ordering::Relaxed);
        self.goes_on()
    }

    /// Divides the files into pages and does something with them. `None` once nobody
    /// wants it anymore.
    fn with_pages<T>(
        &self,
        ends_early: bool,
        act: impl FnOnce(&Pages, &mut Fonts, usize) -> Option<Result<T, String>>,
    ) -> Option<Result<T, String>> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.goes_on() {
            return None;
        }
        let kept = &mut *kept;
        let inks = self.options.colors;
        let is_known = |known: &Known| known.choice == self.choice && known.inks == inks;
        if !kept.known.as_ref().is_some_and(is_known) {
            let goes_on = || self.next();
            let (sections, without) = self.files.read(inks, self.tab_width, &goes_on)?;
            kept.known = Some(Known {
                choice: self.choice,
                inks,
                sections,
                without,
            });
        }
        self.done.store(self.files.paths.len(), Ordering::Relaxed);
        let known = kept.known.as_ref()?;
        if known.sections.is_empty() {
            return Some(Err(t("None of these files has a text to print.").into()));
        }
        if kept.fonts.is_none() {
            match Fonts::new(fonts::source(&self.font), self.has_ligatures) {
                Ok(fonts) => kept.fonts = Some(fonts),
                Err(problem) => return Some(Err(problem)),
            }
        }
        let fonts = kept.fonts.as_mut()?;
        let (options, titles) = (self.options.clone(), self.titles.clone());
        let pages = Pages::new(known.sections.clone(), options, titles, fonts, ends_early);
        act(&pages, fonts, known.without)
    }

    fn pdf(&self, ends_early: bool) -> Option<Result<Made, String>> {
        self.with_pages(ends_early, |pages, fonts, without| {
            let pdf = pages.pdf(fonts, &|| self.next())?;
            Some(pdf.map(|pdf| Made {
                pdf,
                count: pages.count(),
                without,
            }))
        })
    }

    fn web(&self, prints: bool) -> Result<String, String> {
        let made = self.with_pages(false, |pages, fonts, _| {
            Some(Ok(pages.web(fonts, &self.font, prints)))
        });
        made.unwrap_or_else(|| Err(t("It was stopped.").into()))
    }

    /// One picture, or a ZIP file with one for each page.
    fn pictures(&self) -> Result<Vec<u8>, String> {
        let stopped = || Err(t("It was stopped.").into());
        let made = self.pdf(true).unwrap_or_else(stopped)?;
        pictures(made.pdf, &file_name(&self.titles.title, "page"))
    }
}

/// Draws the pages of a PDF.
fn pictures(pdf: Vec<u8>, name: &str) -> Result<Vec<u8>, String> {
    let unreadable = t("The pages can't be drawn.");
    let file = File::open(pdf, "").map_err(|_| unreadable)?;
    if file.sizes.len() > MOST_PICTURES {
        return Err(too_many(file.sizes.len()));
    }
    let draw = |page: usize| {
        let (width, height) = file.sizes[page];
        let pixels = |points: f32| (points * SHARPNESS).round() as u32;
        let (width, height) = (pixels(width), pixels(height));
        let picture = file.draw(page, SHARPNESS, 0, width, height);
        let picture = picture.ok_or(unreadable)?;
        encode_png(&picture.pixels, picture.width, picture.height, 4)
    };
    if file.sizes.len() == 1 {
        return draw(0);
    }
    let mut archive = Writer::new(Vec::new());
    let problem = |error: io::Error| t!("The ZIP file can't be made: {error}.", error);
    for page in 0..file.sizes.len() {
        let name = format!("{name}-{:02}.png", page + 1);
        archive
            .add(&name, &draw(page)?, SystemTime::now(), false)
            .map_err(problem)?;
    }
    archive.finish().map_err(problem)
}

fn too_many(count: usize) -> String {
    t!(
        "These would be {count} pictures, and {most} is the most. Choose fewer files or a PDF.",
        count,
        most = MOST_PICTURES
    )
}

impl PrintForm {
    fn new(around: Around, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let options = settings(cx).print.clone();
        let title = around.choices[0].title.clone();
        let mut field = |example: &'static str, value: String| {
            let field = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(example)
                    .default_value(value)
            });
            cx.subscribe(&field, |form: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    form.make(PAUSE, cx);
                }
            })
            .detach();
            field
        };
        let title = field(t("Title"), title);
        let subtitle = field(t("Subtitle"), String::new());
        let author = field(t("Your name"), options.author.clone());
        // Work for a window that is gone would only cost time.
        cx.on_release(|form, _| {
            form.wanted.fetch_add(1, Ordering::Relaxed);
        })
        .detach();
        let mut form = Self {
            around,
            choice: 0,
            format: Format::Pdf,
            options,
            title,
            subtitle,
            author,
            preview: cx.new(|cx| PdfPage::preview(window, cx)),
            kept: Arc::default(),
            wanted: Arc::default(),
            made: None,
            is_working: false,
            done: Arc::default(),
            message: None,
            samples: Vec::new(),
            samples_of: None,
        };
        form.make(Duration::ZERO, cx);
        form
    }

    fn job(&self, wanted: Option<(Arc<AtomicU64>, u64)>, cx: &App) -> Job {
        let editor = &settings(cx).editor;
        let words = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        Job {
            files: Files {
                paths: self.around.choices[self.choice].files.clone(),
                open: self.around.open.clone(),
                root: self.around.root.clone(),
            },
            choice: self.choice,
            options: Print {
                author: words(&self.author),
                ..self.options.clone()
            },
            titles: Titles {
                title: words(&self.title),
                subtitle: words(&self.subtitle),
                date: dates::full(ZonedDateTime::now().date()),
                source: t!(
                    "Printed from Clover Notebook, desktop version {version}",
                    version = env!("CARGO_PKG_VERSION")
                ),
            },
            font: look(cx).code_font.family.to_string(),
            has_ligatures: editor.ligatures,
            tab_width: editor.tab_width.into(),
            kept: self.kept.clone(),
            wanted,
            done: Arc::default(),
        }
    }

    /// Makes the pages again after a change. What was asked before isn't needed anymore.
    fn make(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let this = self.wanted.fetch_add(1, Ordering::Relaxed) + 1;
        let wanted = Some((self.wanted.clone(), this));
        self.is_working = true;
        self.message = None;
        self.draw_samples(cx);
        cx.notify();
        // Large projects take a while, and people want to see that it goes on.
        cx.spawn(async move |form, cx| {
            let mut goes_on = true;
            while goes_on {
                cx.background_executor().timer(PAUSE).await;
                let seen = form.update(cx, |form, cx| {
                    cx.notify();
                    form.is_working && form.wanted.load(Ordering::Relaxed) == this
                });
                goes_on = seen.unwrap_or(false);
            }
        })
        .detach();
        cx.spawn(async move |form, cx| {
            cx.background_executor().timer(pause).await;
            let job = form.update(cx, |form, cx| {
                let is_wanted = form.wanted.load(Ordering::Relaxed) == this;
                is_wanted.then(|| {
                    let job = form.job(wanted, cx);
                    form.done = job.done.clone();
                    job
                })
            });
            let Ok(Some(job)) = job else { return };
            let options = job.options.clone();
            let _ = form.update(cx, |_, cx| change(cx, |all| all.print = options));
            let Some(made) = cx.background_spawn(async move { job.pdf(false) }).await else {
                return;
            };
            let _ = form.update(cx, |form, cx| {
                if form.wanted.load(Ordering::Relaxed) != this {
                    return;
                }
                form.is_working = false;
                match made {
                    Ok(made) => {
                        form.made = Some((made.count, made.without));
                        form.preview.update(cx, |page, cx| page.show(made.pdf, cx));
                    }
                    Err(problem) => {
                        form.made = None;
                        form.message = Some((problem, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The small pages on the buttons of the designs.
    fn draw_samples(&mut self, cx: &mut Context<Self>) {
        let inks = self.options.colors;
        if self.samples_of == Some(inks) {
            return;
        }
        self.samples_of = Some(inks);
        let work = cx.background_spawn(async move { sample::pictures(inks) });
        cx.spawn(async move |form, cx| {
            let pictures = work.await;
            let _ = form.update(cx, |form, cx| {
                if form.samples_of == Some(inks) {
                    for old in std::mem::replace(&mut form.samples, pictures) {
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn set(&mut self, edit: impl FnOnce(&mut Print), cx: &mut Context<Self>) {
        edit(&mut self.options);
        self.make(Duration::ZERO, cx);
    }

    fn choose(&mut self, choice: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (before, after) = (
            &self.around.choices[self.choice].title,
            &self.around.choices[choice].title,
        );
        // A title that someone wrote stays.
        if self.title.read(cx).value() == before.as_str() {
            let after = after.clone();
            self.title
                .update(cx, |field, cx| field.set_value(after, window, cx));
        }
        self.choice = choice;
        self.make(Duration::ZERO, cx);
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.made.map_or(0, |made| made.0);
        if self.format == Format::Pictures && count > MOST_PICTURES {
            self.message = Some((too_many(count), true));
            return cx.notify();
        }
        self.message = None;
        let extension = match self.format {
            Format::Pdf => "pdf",
            Format::Web => "html",
            Format::Pictures if count > 1 => "zip",
            Format::Pictures => "png",
        };
        let (job, format) = (self.job(None, cx), self.format);
        let make = move |_: &Path| match format {
            Format::Pdf => match job.pdf(false) {
                Some(made) => made.map(|made| made.pdf),
                None => Err(t("It was stopped.").into()),
            },
            Format::Web => job.web(false).map(String::into_bytes),
            Format::Pictures => job.pictures(),
        };
        let title = self.title.read(cx).value().to_string();
        let folder = self.around.folder.clone();
        save_file(&title, "code", extension, &folder, make, window, cx);
        cx.notify();
    }

    fn print(&mut self, cx: &mut Context<Self>) {
        let job = self.job(None, cx);
        self.message = Some((t("Making the pages…").into(), false));
        cx.notify();
        let work = cx.background_spawn(async move {
            let page = job.web(true)?;
            leave_for_browser(&job.titles.title, &page)
        });
        cx.spawn(async move |form, cx| {
            let written = work.await;
            let _ = form.update(cx, |form, cx| {
                form.message = Some(match written {
                    Ok(page) => {
                        cx.open_with_system(&page);
                        (t("Your browser asks for the printer.").into(), false)
                    }
                    Err(problem) => (problem, true),
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Buttons of which one is chosen.
    fn options<T: Copy + PartialEq + 'static>(
        &self,
        all: &[(T, &'static str)],
        now: T,
        put: fn(&mut Print, T),
        cx: &Context<Self>,
    ) -> Div {
        let options = all.iter().map(|&(value, words)| {
            option(words, value == now, cx).on_click(
                cx.listener(move |form, _, _, cx| form.set(|options| put(options, value), cx)),
            )
        });
        row().flex_wrap().gap(u(6.)).children(options)
    }

    fn check(
        &self,
        words: &'static str,
        is_on: bool,
        put: fn(&mut Print, bool),
        cx: &Context<Self>,
    ) -> Div {
        let check = Checkbox::new(words)
            .label(words)
            .checked(is_on)
            .on_click(cx.listener(move |form, on: &bool, _, cx| {
                let on = *on;
                form.set(|options| put(options, on), cx);
            }));
        div().w(relative(0.5)).child(check)
    }

    fn render_designs(&self, cx: &Context<Self>) -> Div {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let designs = sample::DESIGNS.iter().enumerate().map(|(index, &design)| {
            let is_on = self.options.design == design;
            let words = match design {
                Design::Clover => "Clover",
                Design::Simple => t("Simple"),
                Design::Window => t("Window"),
                Design::Listing => t("Listing"),
            };
            let picture = self.samples.get(index).cloned();
            column()
                .id(words)
                .role(Role::RadioButton)
                .reachable(cx)
                .aria_label(words)
                .aria_selected(is_on)
                .flex_1()
                .items_center()
                .gap(u(5.))
                .p(u(6.))
                .rounded(u(8.))
                .border_1()
                .border_color(c(if is_on { look.accent } else { look.line }))
                .when(is_on, |button| button.bg(c(look.accent).opacity(0.1)))
                .when(!is_on, |button| button.hover(move |it| it.bg(hover)))
                .child(
                    div()
                        .w(u(sample::WIDTH))
                        .h(u(sample::HEIGHT))
                        .rounded(u(3.))
                        .overflow_hidden()
                        .children(picture.map(|picture| img(picture).size_full())),
                )
                .child(text(words, 12., if is_on { look.fg } else { look.soft }))
                .on_click(cx.listener(move |form, _, _, cx| {
                    form.set(|options| options.design = design, cx);
                }))
        });
        row().gap(u(6.)).children(designs)
    }

    fn render_size(&self, cx: &Context<Self>) -> Div {
        let size = self.options.text_size;
        let step = |by: f32| {
            cx.listener(move |form: &mut Self, _: &ClickEvent, _, cx| {
                let new = |size: f32| (size + by).clamp(SMALLEST_TEXT, LARGEST_TEXT);
                form.set(|options| options.text_size = new(options.text_size), cx);
            })
        };
        row()
            .gap(u(6.))
            .child(icon_button("smaller-text", "minus", t("Smaller text"), cx).on_click(step(-0.5)))
            .child(
                text(format!("{size} pt"), 13., look(cx).soft)
                    .w(u(48.))
                    .text_center(),
            )
            .child(icon_button("larger-text", "plus", t("Larger text"), cx).on_click(step(0.5)))
    }

    fn render_options(&self, cx: &Context<Self>) -> Div {
        let options = &self.options;
        let is_several = self.around.choices[self.choice].files.len() > 1;
        let choices = self.around.choices.iter().enumerate().map(|(index, it)| {
            option(it.label, index == self.choice, cx)
                .on_click(cx.listener(move |form, _, window, cx| form.choose(index, window, cx)))
        });
        let choices = row().flex_wrap().gap(u(6.)).children(choices);
        let inks = [
            (Inks::Light, t("Light")),
            (Inks::Dark, t("Dark")),
            (Inks::Mono, t("Black and white")),
        ];
        let papers = [(Paper::A4, "A4"), (Paper::Letter, "US Letter")];
        let directions = [(false, t("Upright")), (true, t("Sideways"))];
        let checks = row()
            .flex_wrap()
            .gap_y(u(9.))
            .child(self.check(
                t("Line numbers"),
                options.line_numbers,
                |it, on| it.line_numbers = on,
                cx,
            ))
            .child(self.check(t("Border"), options.border, |it, on| it.border = on, cx))
            .child(self.check(
                t("File names"),
                options.file_names,
                |it, on| it.file_names = on,
                cx,
            ))
            .child(self.check(
                t("Title and date"),
                options.header,
                |it, on| it.header = on,
                cx,
            ))
            .child(self.check(
                t("Page numbers"),
                options.page_numbers,
                |it, on| it.page_numbers = on,
                cx,
            ))
            .child(self.check(
                t("Title page"),
                options.title_page,
                |it, on| it.title_page = on,
                cx,
            ))
            .when(is_several, |checks| {
                checks
                    .child(self.check(
                        t("List of files"),
                        options.contents,
                        |it, on| it.contents = on,
                        cx,
                    ))
                    .child(self.check(
                        t("New page per file"),
                        options.new_pages,
                        |it, on| it.new_pages = on,
                        cx,
                    ))
            });
        column()
            .gap(u(15.))
            .child(part(t("Files"), choices, cx))
            .child(part(t("Design"), self.render_designs(cx), cx))
            .child(part(
                t("Colors"),
                self.options(&inks, options.colors, |it, value| it.colors = value, cx),
                cx,
            ))
            .child(part(t("Show"), checks, cx))
            .child(part(
                t("Title"),
                Input::new(&self.title).aria_label(t("Title")),
                cx,
            ))
            .when(options.title_page, |form| {
                form.child(
                    row()
                        .gap(u(10.))
                        .child(
                            part(
                                t("Subtitle"),
                                Input::new(&self.subtitle).aria_label(t("Subtitle")),
                                cx,
                            )
                            .flex_1(),
                        )
                        .child(
                            part(
                                t("Author"),
                                Input::new(&self.author).aria_label(t("Author")),
                                cx,
                            )
                            .flex_1(),
                        ),
                )
            })
            .child(
                row()
                    .gap(u(22.))
                    .child(part(
                        t("Paper"),
                        self.options(&papers, options.paper, |it, value| it.paper = value, cx),
                        cx,
                    ))
                    .child(part(
                        t("Direction"),
                        self.options(
                            &directions,
                            options.landscape,
                            |it, on| it.landscape = on,
                            cx,
                        ),
                        cx,
                    )),
            )
            .child(part(t("Text size"), self.render_size(cx), cx))
    }

    fn render_formats(&self, cx: &Context<Self>) -> Div {
        let formats = [
            (Format::Pdf, "PDF"),
            (Format::Web, t("Web page")),
            (Format::Pictures, t("Pictures")),
        ];
        let formats = formats.into_iter().map(|(format, words)| {
            option(words, format == self.format, cx).on_click(cx.listener(move |form, _, _, cx| {
                form.format = format;
                form.message = None;
                cx.notify();
            }))
        });
        row().gap(u(6.)).children(formats)
    }

    /// What is known about the pages, beside the buttons.
    fn status(&self) -> (String, bool) {
        if let Some(message) = &self.message {
            return message.clone();
        }
        let working = || {
            let done = self.done.load(Ordering::Relaxed);
            match done.saturating_sub(self.around.choices[self.choice].files.len()) {
                _ if done < SLOW => t("Making the pages…").to_owned(),
                0 => t!("Reading the files… {done}", done),
                pages => t!("Making the pages… {pages}", pages),
            }
        };
        let Some((count, without)) = self.made.filter(|_| !self.is_slow()) else {
            return (working(), false);
        };
        let pages = plural(count, "{count} page", "{count} pages", &[]);
        let without = match without {
            0 => String::new(),
            count => format!(
                ". {}",
                plural(
                    count,
                    "{count} file has no text and is left out",
                    "{count} files have no text and are left out",
                    &[]
                )
            ),
        };
        (format!("{pages}{without}"), false)
    }

    /// Whether the pages that are made now take longer than a moment.
    fn is_slow(&self) -> bool {
        self.is_working && self.done.load(Ordering::Relaxed) >= SLOW
    }
}

impl Render for PrintForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let height = f32::from(window.viewport_size().height) / zoom(cx);
        let height = (height - 240.).clamp(260., 720.);
        let (words, is_problem) = self.status();
        let color = if is_problem { look.bad } else { look.muted };
        let is_ready = self.made.is_some();
        let options = div()
            .id("print-options")
            .w(u(372.))
            .flex_none()
            .h_full()
            .pe(u(14.))
            .child(self.render_options(cx))
            .overflow_y_scrollbar();
        let preview = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(u(8.))
            .overflow_hidden()
            .border_1()
            .border_color(c(look.edge))
            .bg(c(look.rail).blend(c(look.edge).opacity(0.5)))
            .when(is_ready, |place| place.child(self.preview.clone()));
        column()
            .gap(u(14.))
            .child(
                row()
                    .items_stretch()
                    .gap(u(12.))
                    .h(u(height))
                    .child(options)
                    .child(preview),
            )
            .child(
                row()
                    .flex_wrap()
                    .at_end()
                    .gap(u(8.))
                    .child(paragraph(words, 12.5, color).flex_1().min_w(u(120.)))
                    .child(self.render_formats(cx).me(u(10.)))
                    .child(
                        quiet_button("close-print", "", t("Close"), cx)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(is_ready, |line| {
                        line.child(
                            quiet_button("print", "", t("Print…"), cx)
                                .on_click(cx.listener(|form, _, _, cx| form.print(cx))),
                        )
                        .child(
                            main_button("save-print", "", t("Save…"), cx)
                                .on_click(cx.listener(|form, _, window, cx| form.save(window, cx))),
                        )
                    }),
            )
    }
}

pub fn open(around: Around, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| PrintForm::new(around, window, cx));
    window.open_dialog(cx, move |dialog, window, cx| {
        let room = f32::from(window.viewport_size().width) / zoom(cx);
        dialog
            .w(px((room - 60.).clamp(400., 1160.) * zoom(cx)))
            .titled(t("Print or save with a design"))
            .child(form.clone())
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use clover_workspace::zip;

    use super::*;

    fn job(root: &Path, files: &[(&str, &str)], options: Print) -> Job {
        for (name, text) in files {
            std::fs::write(root.join(name), text).unwrap();
        }
        Job {
            files: Files {
                paths: files.iter().map(|(name, _)| root.join(name)).collect(),
                open: HashMap::new(),
                root: Some(root.to_owned()),
            },
            choice: 0,
            options,
            titles: Titles {
                title: "Été: 1/2".into(),
                ..Titles::default()
            },
            font: fonts::CODE_FONT.into(),
            has_ligatures: true,
            tab_width: 4,
            kept: Arc::default(),
            wanted: None,
            done: Arc::default(),
        }
    }

    const FILES: [(&str, &str); 2] = [
        ("a.c", "int a(void) { return 1; }\n"),
        ("b.c", "int b(void) { return 2; }\n"),
    ];

    #[test]
    fn saves_every_format() {
        let folder = tempfile::tempdir().unwrap();
        let options = Print {
            title_page: false,
            contents: false,
            new_pages: true,
            ..Print::default()
        };
        let several = job(folder.path(), &FILES, options.clone());
        let made = several.pdf(false).unwrap().unwrap();
        assert_eq!((made.count, made.without), (2, 0));
        let read = File::open(made.pdf, "").ok().unwrap();
        assert_eq!(read.title().as_deref(), Some("Été: 1/2"));
        assert!(read.words(1).text.contains("int b(void)"));
        assert!(several.web(false).unwrap().contains("return"));

        let archive = several.pictures().unwrap();
        let entries = zip::entries(&archive).unwrap();
        let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["Été 1 2-01.png", "Été 1 2-02.png"]);
        let single = job(folder.path(), &FILES[..1], options);
        assert!(single.pictures().unwrap().starts_with(b"\x89PNG"));
    }

    #[test]
    fn stops_once_something_else_is_wanted() {
        let folder = tempfile::tempdir().unwrap();
        let mut job = job(folder.path(), &FILES, Print::default());
        let now = Arc::new(AtomicU64::new(2));
        job.wanted = Some((now.clone(), 1));
        assert!(job.pdf(false).is_none());
        now.store(1, Ordering::Relaxed);
        assert!(job.pdf(false).unwrap().is_ok());
    }

    #[test]
    fn says_when_there_is_nothing_to_print() {
        let folder = tempfile::tempdir().unwrap();
        let mut job = job(folder.path(), &[], Print::default());
        job.files.paths = vec![folder.path().join("gone.c")];
        assert!(job.pdf(false).unwrap().is_err());
        assert!(job.pictures().is_err());
    }

    #[test]
    fn the_designs_have_a_small_page_each() {
        for inks in [Inks::Light, Inks::Dark, Inks::Mono] {
            assert_eq!(sample::pictures(inks).len(), 4);
        }
    }
}
