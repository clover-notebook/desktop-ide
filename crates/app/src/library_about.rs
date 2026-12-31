//! The tab about one library: what it is, what it can look like and how its code reads.

use std::sync::Arc;

use clover_libraries::recipe::{Recipe, Site, find};
use clover_libraries::showcase::Picture;
use clover_words::t;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{prelude::*, *};

use crate::library_page::{LibraryPage, emblem};
use crate::look::{c, colored, look, u, zoom};
use crate::spoken::spoken;
use crate::widgets::{
    Reachable, column, heading, icon, in_language, paragraph, quiet_button, row, text,
};

/// Below this width, in units, the facts are under the pictures.
const ROOM_FOR_FACTS: f32 = 780.;

pub struct LibraryAbout {
    recipe: &'static Recipe,
    /// Knows what is installed and does what the buttons say.
    page: Entity<LibraryPage>,
    /// Which picture is the large one.
    chosen: usize,
    /// With their width and height.
    pictures: Vec<(Arc<Image>, f32, f32)>,
    width: Pixels,
    _changes: Subscription,
}

impl LibraryAbout {
    pub fn new(recipe: &'static Recipe, page: Entity<LibraryPage>, cx: &mut Context<Self>) -> Self {
        let pictures = recipe.pictures().iter().map(|picture| {
            let is_png = picture.image.starts_with(b"\x89PNG");
            let format = if is_png {
                ImageFormat::Png
            } else {
                ImageFormat::Webp
            };
            let reader = image::ImageReader::new(std::io::Cursor::new(picture.image));
            let size = reader.with_guessed_format().ok();
            let size = size.and_then(|reader| reader.into_dimensions().ok());
            let (width, height) = size.unwrap_or((960, 600));
            let image = Image::from_bytes(format, picture.image.to_vec());
            (Arc::new(image), width as f32, height as f32)
        });
        Self {
            recipe,
            chosen: 0,
            pictures: pictures.collect(),
            width: px(0.),
            _changes: cx.observe(&page, |_, _, cx| cx.notify()),
            page,
        }
    }

    pub fn name(&self) -> &'static str {
        &self.recipe.name
    }

    pub fn emblem(&self, size: f32, cx: &App) -> Div {
        emblem(self.recipe, size, cx)
    }

    pub fn is_about(&self, recipe: &Recipe) -> bool {
        self.recipe.id == recipe.id
    }

    fn picture(&self) -> Option<&'static Picture> {
        self.recipe.pictures().get(self.chosen)
    }

    /// The code that belongs to what is seen.
    fn source(&self) -> (&'static str, bool) {
        match self.picture() {
            Some(picture) => (picture.source, picture.is_cpp),
            None => (self.recipe.example, self.recipe.is_cpp()),
        }
    }

    fn render_head(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let recipe = self.recipe;
        let language = if recipe.is_cpp() {
            t("For C++")
        } else {
            t("For C and C++")
        };
        // Apart from each other, or Arabic would mix up their order.
        let facts = row()
            .gap(u(8.))
            .child(text(recipe.version.clone(), 13., look.muted))
            .child(text("·", 13., look.muted))
            .child(text(recipe.license.clone(), 13., look.muted))
            .child(text("·", 13., look.muted))
            .child(text(language, 13., look.muted));
        let state = self
            .page
            .update(cx, |page, cx| page.render_state(recipe, cx));
        row()
            .flex_wrap()
            .gap(u(18.))
            .child(emblem(recipe, 60., cx))
            .child(
                column()
                    .flex_1()
                    .min_w(u(220.))
                    .gap(u(4.))
                    .child(text(recipe.name.clone(), 25., look.fg).font_weight(FontWeight::BOLD))
                    .child(facts),
            )
            .child(div().w(u(220.)).child(state))
    }

    fn render_pictures(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = look(cx).clone();
        let picture = self.picture()?;
        let frame = || {
            div()
                .rounded(u(12.))
                .overflow_hidden()
                .border_1()
                .border_color(c(look.edge))
                .bg(c(look.panel))
        };
        let (image, width, height) = self.pictures[self.chosen].clone();
        // Small ones would only get coarse.
        let highest = (height * 1.3).min(430.);
        let mut large = frame()
            .w_full()
            .max_w(u(highest * width / height))
            .child(img(image).size_full().rounded(u(11.)));
        large.style().aspect_ratio = Some(width / height);
        let small = self.pictures.iter().enumerate().map(|(at, (picture, ..))| {
            let is_chosen = at == self.chosen;
            let color = if is_chosen { look.accent } else { look.edge };
            frame()
                .id(("picture", at))
                .role(Role::Button)
                .reachable(cx)
                .aria_label(t(self.recipe.pictures()[at].text))
                .w(u(112.))
                .h(u(70.))
                .rounded(u(8.))
                .border_color(c(color))
                .when(!is_chosen, |small| small.opacity(0.75))
                .hover(|style| style.opacity(1.))
                .child(
                    img(picture.clone())
                        .size_full()
                        .rounded(u(7.))
                        .object_fit(ObjectFit::Cover),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chosen = at;
                    cx.notify();
                }))
        });
        let small: Vec<_> = small.collect();
        Some(
            column()
                .gap(u(10.))
                .child(large)
                .child(paragraph(t(picture.text), 13., look.muted))
                .when(small.len() > 1, |part| {
                    part.child(row().gap(u(10.)).children(small))
                }),
        )
    }

    /// What the example prints, like in a terminal.
    fn render_output(&self, cx: &App) -> Option<Div> {
        let look = look(cx);
        let output = self.recipe.output()?;
        let lines = output.lines().map(|line| {
            div()
                .min_h(u(19.))
                .child(SharedString::from(line.to_owned()))
        });
        Some(
            column()
                .gap(u(10.))
                .child(heading(t("What its example prints"), cx))
                .child(
                    column()
                        .id("output")
                        .overflow_x_scroll()
                        .restrict_scroll_to_axis()
                        .p(u(16.))
                        .rounded(u(12.))
                        .border_1()
                        .border_color(c(look.edge))
                        .bg(c(look.panel))
                        .font(look.code_font.clone())
                        .text_size(u(12.5))
                        .line_height(relative(1.5))
                        .whitespace_nowrap()
                        .text_color(c(look.soft))
                        .children(lines),
                ),
        )
    }

    fn render_code(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let (source, is_cpp) = self.source();
        let language = if is_cpp { "cpp" } else { "c" };
        let colors = colored(language, source, &cx.theme().highlight_theme);
        let colors = colors.into_iter().map(|(range, style)| {
            let color = Some(rgb(style.color).into());
            let style = HighlightStyle {
                color,
                ..Default::default()
            };
            (range, style)
        });
        let colors: Vec<_> = colors.collect();
        let recipe = self.recipe;
        let open = quiet_button("open-example", "file-text", t("Open this example"), cx).on_click(
            cx.listener(move |this, _, _, cx| {
                this.page.update(cx, |page, cx| {
                    let example = page.example(recipe, source, is_cpp, cx);
                    cx.emit(example);
                });
            }),
        );
        column()
            .gap(u(10.))
            .child(
                row()
                    .child(heading(t("How it looks in code"), cx).flex_1())
                    .child(open),
            )
            .child(
                div()
                    .id("code")
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .p(u(16.))
                    .rounded(u(12.))
                    .border_1()
                    .border_color(c(look.edge))
                    .bg(c(look.panel))
                    .font(look.code_font.clone())
                    .text_size(u(13.))
                    .line_height(relative(1.5))
                    .whitespace_nowrap()
                    .text_left()
                    .text_color(c(look.fg))
                    .child(spoken(
                        &source.into(),
                        StyledText::new(source).with_highlights(colors),
                    )),
            )
    }

    fn render_facts(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let recipe = self.recipe;
        let fact = |name: &str, content: AnyElement| {
            column().gap(u(6.)).child(heading(name, cx)).child(content)
        };
        let headers = recipe.headers.iter().take(8).map(|header| {
            div()
                .font(look.code_font.clone())
                .text_size(u(12.5))
                .text_color(c(look.soft))
                .child(SharedString::from(header.clone()))
        });
        let more = recipe.headers.len().saturating_sub(8);
        let headers = column()
            .gap(u(3.))
            .children(headers)
            .when(more > 0, |list| {
                list.child(text(t!("and {more} more", more), 12.5, look.muted))
            });
        let needs = recipe.needs.iter().filter_map(|id| find(id));
        let needs: Vec<_> = needs.map(|recipe| recipe.name.as_str()).collect();
        let needs = (!needs.is_empty()).then(|| {
            fact(
                t("Comes with"),
                paragraph(needs.join(", "), 13., look.soft).into_any_element(),
            )
        });
        let license = recipe.terms.as_deref().map_or_else(
            || t("Free, also in programs that you sell. Keep its license with your program."),
            t,
        );
        let link = |id: &'static str, sign: &str, words: &'static str, page: String| {
            let hover = c(look.hover);
            row()
                .id(id)
                .role(Role::Link)
                .reachable(cx)
                .aria_label(words)
                .mx(u(-8.))
                .h(u(30.))
                .px(u(8.))
                .gap(u(9.))
                .rounded(u(7.))
                .hover(move |style| style.bg(hover))
                .child(icon(sign, 14., look.muted))
                .child(text(words, 13., look.fg))
                .on_click(move |_, _, cx| cx.open_url(&page))
        };
        let (site, address) = match recipe.source.site {
            Site::GitHub => (t("Its page on GitHub"), "https://github.com"),
            Site::GitLab => (t("Its page on GitLab"), "https://gitlab.com"),
        };
        // Some come from a collection of ours.
        let is_official = !recipe.source.repository.starts_with("clover-notebook/");
        let project = is_official.then(|| {
            let page = format!("{address}/{}", recipe.source.repository);
            link("project", "folder-git-2", site, page)
        });
        column()
            .gap(u(24.))
            .child(
                column()
                    .child(link(
                        "docs",
                        "book-open",
                        t("Documentation"),
                        recipe.documentation.clone(),
                    ))
                    .children(project),
            )
            .child(fact(t("Headers"), headers.into_any_element()))
            .children(needs)
            .child(fact(
                &format!("{} · {}", t("License"), recipe.license),
                paragraph(license, 12.5, look.soft).into_any_element(),
            ))
    }
}

impl Render for LibraryAbout {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let is_wide = f32::from(self.width) / zoom(cx) >= ROOM_FOR_FACTS;
        let facts = self.render_facts(cx);
        let main = column()
            .flex_1()
            .min_w_0()
            .gap(u(28.))
            .children(self.render_pictures(cx))
            .children(self.render_output(cx))
            .child(self.render_code(cx));
        let body = if is_wide {
            row()
                .items_start()
                .gap(u(36.))
                .child(main)
                .child(facts.w(u(220.)).flex_none())
        } else {
            column().gap(u(28.)).child(main).child(facts)
        };
        let about = paragraph(t(&self.recipe.about), 14.5, look.fg);
        let this = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                // It can't be drawn again while it is being drawn.
                let width = bounds.size.width;
                let this = this.clone();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        if this.width != width {
                            this.width = width;
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        );
        in_language(div())
            .relative()
            .size_full()
            .bg(c(look.bg))
            .child(measure.absolute().size_full())
            .child(
                div()
                    .id("library-about")
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        column()
                            .mx_auto()
                            .w_full()
                            .max_w(u(980.))
                            .p(u(32.))
                            .gap(u(26.))
                            .child(self.render_head(cx))
                            .child(row().child(about.flex_1().min_w_0().max_w(u(720.))))
                            .child(body),
                    ),
            )
    }
}
