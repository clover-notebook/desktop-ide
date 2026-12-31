//! Shows Markdown, with formulas and diagrams. `clover_markdown` draws those as SVG
//! pictures while the text is read, and here they become pixels in the background.

use std::borrow::Cow;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_markdown::{Alert, Drawing, Drawn, Formula, Ink, draw_diagram, draw_formula, shallow};
use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, TextView, TextViewStyle, markdown_ast::Node, prepare_markdown,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{prelude::*, *};
use url::Url;

use crate::fonts::CODE_FONT;
use crate::look::{Look, c, look, u};
use crate::pictures;
use crate::sides::{self, Sides};
use crate::widgets::medium;
use crate::widgets::{column, icon, row, text};

/// The size of the letters of a page.
const LETTERS: f32 = 14.5;
/// Formulas have small letters. This makes them look as large as the text.
const FORMULA: f32 = 1.16;

/// Where the files are that a text names.
#[derive(Clone, Default, Hash)]
pub struct Folders {
    /// The folder of the text.
    pub here: Option<PathBuf>,
    /// The folder of the project, where addresses that begin with `/` start.
    pub project: Option<PathBuf>,
}

/// What a click on a link does.
pub type OnLink = Arc<dyn Fn(&str, &mut Window, &mut App) + Send + Sync>;

/// What a click on a checkbox does, with the place of its `[ ]` in the text.
pub type OnTask = Arc<dyn Fn(Range<usize>, bool, &mut Window, &mut App) + Send + Sync>;

/// Where a link leads.
#[derive(Debug, PartialEq)]
pub enum Link {
    /// A heading of the same text.
    Here(String),
    /// A file on this computer, and the place in it.
    File(PathBuf, Option<String>),
    Web,
    /// Nothing that the app opens, such as a link that would run a program.
    Unknown,
}

impl Folders {
    pub fn of(here: Option<&Path>) -> Self {
        Self {
            here: here.map(Path::to_owned),
            project: None,
        }
    }

    pub fn link(&self, address: &str) -> Link {
        if let Some(name) = address.strip_prefix('#') {
            return Link::Here(decoded(name));
        }
        match Url::parse(address) {
            Ok(url) if matches!(url.scheme(), "http" | "https" | "mailto") => Link::Web,
            Ok(_) => Link::Unknown,
            Err(_) => match self.file(address) {
                Some((path, place)) => Link::File(path, place),
                None => Link::Unknown,
            },
        }
    }

    /// A file beside the text. Never one of another computer: on Windows, only
    /// looking at such a file tells its owner who reads.
    fn file(&self, address: &str) -> Option<(PathBuf, Option<String>)> {
        if Url::parse(address).is_ok() {
            return None;
        }
        let inside = address.strip_prefix('/');
        let (folder, address) = match (inside, &self.project) {
            (Some(inside), Some(project)) => (project, inside),
            (Some(_), None) => return None,
            (None, _) => (self.here.as_ref()?, address),
        };
        // Two of them name another computer.
        if address.starts_with(['/', '\\']) {
            return None;
        }
        let folder = Url::from_directory_path(folder).ok()?;
        let url = folder.join(address).ok()?;
        let is_ours = url.scheme() == "file" && url.host() == folder.host();
        let place = url.fragment().map(decoded);
        is_ours
            .then(|| url.to_file_path().ok())
            .flatten()
            .map(|path| (path, place))
    }

    fn picture(&self, address: &str) -> ImageSource {
        if address.starts_with("data:image/") {
            return pictures::inside(address);
        }
        match self.file(address) {
            Some((path, _)) => pictures::file(path),
            // Fails, so that the words for the picture show.
            None => ImageSource::Resource(Resource::Embedded(SharedString::default())),
        }
    }
}

/// Letters that an address writes as numbers, such as `%C3%A9` for `é`.
fn decoded(address: &str) -> String {
    let mut bytes = Vec::with_capacity(address.len());
    let mut rest = address.as_bytes();
    while let [first, after @ ..] = rest {
        let number = after.get(..2).filter(|_| *first == b'%');
        let number = number.and_then(|digits| str::from_utf8(digits).ok());
        match number.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                rest = &after[2..];
            }
            None => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Texts can be anyone's, so all of them get a limit for how deep they go.
pub fn start() {
    prepare_markdown(|source| match shallow(&source) {
        Cow::Borrowed(_) => source,
        Cow::Owned(shown) => shown.into(),
    });
}

/// A page of Markdown. `folder` is where its pictures are.
pub fn page(
    id: impl Into<ElementId>,
    source: String,
    folder: Option<PathBuf>,
    cx: &App,
) -> TextView {
    let folders = Folders::of(folder.as_deref());
    let begins_right = sides::has_arabic(&source);
    let source = sides::in_marked_lines(source, 64);
    let view = dressed(TextView::markdown(id, source), folders, None, None, cx);
    // By the language of the text, not by the one of the app.
    match begins_right {
        true => view.text_right(),
        false => view.text_left(),
    }
}

/// Gives a page our formulas, diagrams and pictures. Pictures of websites don't load:
/// that would tell their owner who reads.
///
/// Without `on_link`, links open in the browser.
pub fn dressed(
    view: TextView,
    folders: Folders,
    on_link: Option<OnLink>,
    on_task: Option<OnTask>,
    cx: &App,
) -> TextView {
    let ink = ink(look(cx));
    let mut revision = DefaultHasher::new();
    (ink, &folders).hash(&mut revision);
    let alerts = Alerts {
        folders: folders.clone(),
        on_link: on_link.clone(),
        on_task: on_task.clone(),
    };
    let extensions = MarkdownExtensions::default()
        .plugin(InText { ink })
        .plugin(Apart { ink })
        .plugin(alerts)
        // Reads the text again after a change of the colors.
        .parser_revision(revision.finish());
    view.markdown_extensions(extensions)
        .selectable(true)
        .style(TextViewStyle::default().code_block(StyleRefinement::default().text_left()))
        .text_size(u(LETTERS))
        .image_source(move |address| folders.picture(address))
        .when_some(on_link, |view, on_link| {
            view.on_link_click(move |address, _, window, cx| on_link(address, window, cx))
        })
        .when_some(on_task, |view, on_task| {
            view.on_task_toggle(move |event, window, cx| {
                on_task(event.marker_range(), event.checked(), window, cx);
            })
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
            // A diagram can name pictures, too.
            let svg = pictures::safe_svg(wanted.picture.drawing.svg.as_bytes())?;
            let svg = renderer.parse_svg(svg.as_bytes()).ok()?;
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
        let formula = Formula::in_text(math, cx.source())?;
        let written = cx.node_source(node)?;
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

impl MarkdownPlugin for Apart {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "drawings"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let (all, is_diagram) = match Drawn::read(node, cx.source())? {
            Drawn::Formulas(formulas) => (self.formulas(&formulas), false),
            Drawn::Diagram(text) => {
                let drawing = draw_diagram(&text, &self.ink);
                (vec![Part::new(&text, drawing)], true)
            }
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
            let words = match is_diagram {
                true => t("This diagram has a mistake:"),
                false => t("This formula has a mistake:"),
            };
            column()
                .w_full()
                .gap(u(6.))
                .p(u(10.))
                .rounded(u(6.))
                .border_1()
                .border_color(c(look.line))
                .child(text(words, 12.5, look.bad))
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

/// Notes and warnings.
struct Alerts {
    folders: Folders,
    on_link: Option<OnLink>,
    on_task: Option<OnTask>,
}

impl MarkdownPlugin for Alerts {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "alert"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Blockquote(quote) = node else {
            return None;
        };
        let written = cx.node_source(node)?.to_owned();
        let (alert, inside) = Alert::read_text(quote, &written)?;
        let node = MarkdownNode::new(self.name(), (alert, inside, written.clone()));
        Some(node.text(written.clone()).markdown(written))
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = look(cx).clone();
        let alert = node.data::<(Alert, String, String)>();
        let place = node.source_range().map_or(0, |range| range.start);
        let shown = alert.map(|(alert, inside, written)| {
            let (picture, color) = match alert {
                Alert::Note => ("info", look.type_),
                Alert::Tip => ("lightbulb", look.accent),
                Alert::Important => ("message-square", look.keyword),
                Alert::Warning => ("triangle-alert", look.warn),
                Alert::Caution => ("shield-alert", look.bad),
            };
            let view = TextView::markdown(("alert", place), inside.clone());
            let (folders, on_link) = (self.folders.clone(), self.on_link.clone());
            let on_task = self.on_task.clone().map(|on_task| -> OnTask {
                let (inside, written) = (inside.clone(), written.clone());
                Arc::new(move |mark, checked, window, cx| {
                    let found = Alert::place_in_quote(&written, &inside, mark.start);
                    if let Some(start) = found.map(|found| place + found) {
                        on_task(start..start + mark.len(), checked, window, cx);
                    }
                })
            });
            column()
                .w_full()
                .gap(u(6.))
                .ps(u(14.))
                .py(u(4.))
                .border_l(u(3.))
                .border_color(c(color))
                .child(
                    row()
                        .gap(u(7.))
                        .child(icon(picture, 15., color))
                        .child(text(alert.title(), LETTERS, color).font_weight(medium())),
                )
                .child(dressed(view, folders, on_link, on_task, cx))
        });
        div().w_full().children(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn folders() -> (Folders, PathBuf) {
        let root = PathBuf::from(if cfg!(windows) { r"C:\a b" } else { "/a b" });
        let folders = Folders {
            here: Some(root.join("docs")),
            project: Some(root.clone()),
        };
        (folders, root)
    }

    #[test]
    fn finds_files_beside_the_text() {
        let (folders, root) = folders();
        let file = |address| match folders.link(address) {
            Link::File(path, place) => Some((path, place)),
            _ => None,
        };
        let docs = root.join("docs");
        assert_eq!(file("one.md"), Some((docs.join("one.md"), None)));
        assert_eq!(file("../src/list.c"), Some((root.join("src/list.c"), None)));
        assert_eq!(file("/src/list.c"), Some((root.join("src/list.c"), None)));
        assert_eq!(
            file("my%20%C3%A9t%C3%A9.md#%C3%A9t%C3%A9-1"),
            Some((docs.join("my été.md"), Some("été-1".to_owned())))
        );
    }

    #[test]
    fn opens_nothing_strange() {
        let (folders, _) = folders();
        assert_eq!(folders.link("#A%20b"), Link::Here("A b".to_owned()));
        assert_eq!(folders.link("https://example.com/a#b"), Link::Web);
        assert_eq!(folders.link("mailto:ada@example.com"), Link::Web);
        for address in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ms-settings:display",
            "//example.com/share/a.md",
            r"\\example.com\share\a.md",
            r"/\example.com/share/a.md",
        ] {
            assert_eq!(folders.link(address), Link::Unknown, "{address}");
        }
        assert_eq!(Folders::default().link("one.md"), Link::Unknown);
    }
}
