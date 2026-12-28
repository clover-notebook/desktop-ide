//! Shows Markdown, with formulas and diagrams. `clover_markdown` draws those as SVG
//! pictures while the text is read, and here they become pixels in the background.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use clover_markdown::{Drawing, Formula, Ink, draw_diagram, draw_formula, only_formulas};
use clover_settings::themes::Color;
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, TextView, markdown_ast::Node,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{prelude::*, *};

use crate::fonts::CODE_FONT;
use crate::look::{Look, c, look, u};
use crate::widgets::{column, text};

/// The size of the letters of a page.
const LETTERS: f32 = 14.5;
/// Formulas have small letters. This makes them look as large as the text.
const FORMULA: f32 = 1.16;

/// A page of Markdown. `folder` is where its pictures are.
pub fn page(
    id: impl Into<ElementId>,
    source: String,
    folder: Option<PathBuf>,
    cx: &App,
) -> TextView {
    let ink = ink(look(cx));
    let mut revision = DefaultHasher::new();
    ink.hash(&mut revision);
    let extensions = MarkdownExtensions::default()
        .plugin(InText { ink })
        .plugin(Apart { ink })
        // Reads the text again after a change of the colors.
        .parser_revision(revision.finish());
    TextView::markdown(id, source)
        .markdown_extensions(extensions)
        .selectable(true)
        .text_size(u(LETTERS))
        .image_source(move |address| match &folder {
            Some(folder) if !address.contains(':') => folder.join(address.as_ref()).into(),
            _ => address.clone().into(),
        })
}

fn ink(look: &Look) -> Ink {
    let mixed = |color: Color, part| look.bg.mix(color, part).0 >> 8;
    Ink {
        text: look.fg.0 >> 8,
        muted: look.muted.0 >> 8,
        fill: mixed(look.accent, 0.1),
        soft_fill: mixed(look.fg, 0.05),
        back: look.bg.0 >> 8,
        accent: mixed(look.accent, 0.8),
        is_dark: look.dark,
    }
}

/// A drawing, or what is wrong with its text.
struct Part {
    written: String,
    result: Result<Picture, String>,
}

impl Part {
    fn new(written: &str, result: Result<Drawing, String>) -> Self {
        Self {
            written: written.to_owned(),
            result: result.map(Picture::new),
        }
    }
}

#[derive(Clone)]
struct Picture {
    drawing: Arc<Drawing>,
    /// Stands for the drawing, which would take long to compare.
    key: u64,
}

impl Picture {
    fn new(drawing: Drawing) -> Self {
        let mut key = DefaultHasher::new();
        drawing.svg.hash(&mut key);
        Self {
            key: key.finish(),
            drawing: Arc::new(drawing),
        }
    }

    /// `scale` is how many pixels one unit of the drawing has.
    fn show(&self, scale: f32) -> impl IntoElement + use<> {
        let (width, height) = (
            self.drawing.width as f32 * scale,
            self.drawing.height as f32 * scale,
        );
        let picture = self.clone();
        canvas(
            move |bounds, window, cx| {
                let pixels =
                    |length: Pixels| (length * window.scale_factor() / px(1.)).round() as i32;
                let wanted = Wanted {
                    size: (pixels(bounds.size.width), pixels(bounds.size.height)),
                    picture,
                };
                window.use_asset::<Pixelated>(&wanted, cx).flatten()
            },
            |bounds, picture, window, _| {
                if let Some(picture) = picture {
                    // Fails for pictures without pixels, which have nothing to show.
                    let _ =
                        window.paint_image(bounds, bounds, Corners::default(), picture, 0, false);
                }
            },
        )
        .w(px(width))
        .max_w_full()
        .aspect_ratio(width / height)
    }
}

/// A picture for one place on the screen.
#[derive(Clone)]
struct Wanted {
    picture: Picture,
    size: (i32, i32),
}

impl Hash for Wanted {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.picture.key.hash(state);
        self.size.hash(state);
    }
}

enum Pixelated {}

impl Asset for Pixelated {
    type Source = Wanted;
    type Output = Option<Arc<RenderImage>>;

    fn load(
        wanted: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let (width, height) = wanted.size;
            let size = size(DevicePixels(width.max(1)), DevicePixels(height.max(1)));
            let svg = renderer
                .parse_svg(wanted.picture.drawing.svg.as_bytes())
                .ok()?;
            renderer.render_parsed(&svg, SvgSize::ExactSize(size)).ok()
        }
    }
}

/// Formulas in the middle of a text.
struct InText {
    ink: Ink,
}

impl MarkdownPlugin for InText {
    fn name(&self) -> &'static str {
        "formula"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::InlineMath(math) = node else {
            return None;
        };
        let place = math.position.as_ref()?;
        let before = cx.source().get(..place.start.offset)?.chars().next_back();
        let after = cx.source().get(place.end.offset..)?.chars().next();
        let written = cx.node_source(node)?;
        let formula = Formula::read(before, written, after)?;
        let part = Part::new(written, draw_formula(&formula, &self.ink));
        Some(MarkdownNode::new(self.name(), part).text(written.to_owned()))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let part = node.data::<Part>()?;
        match &part.result {
            Ok(picture) => {
                let scale = context.font_size() / px(1.) * FORMULA;
                let baseline = px(picture.drawing.baseline as f32 * scale);
                let shown = div().flex().max_w_full().child(picture.show(scale));
                Some(InlineElement::new(shown).with_baseline(baseline))
            }
            Err(problem) => {
                let problem = SharedString::from(problem);
                let place = node.source_range().map_or(0, |range| range.start);
                let shown = div()
                    .id(("wrong-formula", place))
                    .font_family(CODE_FONT)
                    .text_color(c(look(cx).bad))
                    .child(part.written.clone())
                    .tooltip(move |window, cx| Tooltip::new(problem.clone()).build(window, cx));
                Some(InlineElement::new(shown))
            }
        }
    }
}

/// Formulas on a line of their own, and diagrams.
struct Apart {
    ink: Ink,
}

impl Apart {
    fn formulas(&self, formulas: &[Formula]) -> Vec<Part> {
        let drawn = formulas.iter();
        drawn
            .map(|formula| Part::new(&formula.text, draw_formula(formula, &self.ink)))
            .collect()
    }
}

struct Parts {
    all: Vec<Part>,
    is_diagram: bool,
}

/// The text of a paragraph that has nothing but text between double dollar signs.
fn formulas_in(paragraph: &[Node], cx: &MarkdownParseContext<'_>) -> Option<Vec<Formula>> {
    let mut text = String::new();
    for node in paragraph {
        match node {
            // Its value lacks the marks that a quote has before each line.
            Node::InlineMath(math) if cx.node_source(node)?.starts_with("$$") => {
                text.push_str("$$");
                text.push_str(&math.value);
                text.push_str("$$");
            }
            Node::Text(between) if between.value.trim().is_empty() => text.push(' '),
            _ => return None,
        }
    }
    only_formulas(&text)
}

impl MarkdownPlugin for Apart {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "drawings"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let mut is_diagram = false;
        let all = match node {
            Node::Paragraph(paragraph) => self.formulas(&formulas_in(&paragraph.children, cx)?),
            Node::Math(math) if !math.value.trim().is_empty() => {
                self.formulas(&[Formula::large(math.value.trim())])
            }
            Node::Code(code) if code.lang.as_deref() == Some("math") => {
                self.formulas(&[Formula::large(code.value.trim())])
            }
            Node::Code(code) if code.lang.as_deref() == Some("mermaid") => {
                is_diagram = true;
                vec![Part::new(&code.value, draw_diagram(&code.value, &self.ink))]
            }
            _ => return None,
        };
        let written = cx.node_source(node)?.to_owned();
        let parts = Parts { all, is_diagram };
        let node = MarkdownNode::new(self.name(), parts);
        Some(node.text(written.clone()).markdown(written))
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = look(cx).clone();
        let letter = window.rem_size() / px(16.);
        let parts = node.data::<Parts>();
        let is_diagram = parts.is_some_and(|parts| parts.is_diagram);
        let scale = letter * if is_diagram { 1. } else { LETTERS * FORMULA };
        let all = parts.into_iter().flat_map(|parts| &parts.all).map(|part| {
            let problem = match &part.result {
                Ok(picture) => return picture.show(scale).into_any_element(),
                Err(problem) => problem.clone(),
            };
            let kind = if is_diagram { "diagram" } else { "formula" };
            column()
                .w_full()
                .gap(u(6.))
                .p(u(10.))
                .rounded(u(6.))
                .border_1()
                .border_color(c(look.line))
                .child(text(format!("This {kind} has a mistake:"), 12.5, look.bad))
                .child(text(problem, 12.5, look.soft))
                .child(
                    div()
                        .font_family(CODE_FONT)
                        .text_size(u(12.5))
                        .text_color(c(look.muted))
                        .child(part.written.clone()),
                )
                .into_any_element()
        });
        column()
            .w_full()
            .items_center()
            .gap(u(10.))
            .py(u(4.))
            .children(all)
    }
}
