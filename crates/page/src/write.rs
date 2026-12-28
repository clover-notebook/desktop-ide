//! Markdown as HTML.

use std::collections::HashMap;
use std::fmt::Write;
use std::fs;
use std::path::Path;

use clover_markdown::{Drawing, Drawn, Formula, draw_diagram, draw_formula};
use markdown::mdast::{AlignKind, List, Node, Table};
use markdown::{Constructs, ParseOptions, to_mdast};

use crate::html::{Image, Tags};
use crate::{Page, data_address};

/// Formulas have small letters. This makes them look as large as the text.
const FORMULA: f64 = 1.16;
/// A larger file would make a page that nobody can send.
const MOST_PICTURE: u64 = 16 * 1024 * 1024;

pub fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            letter => safe.push(letter),
        }
    }
    safe
}

/// Writes the notes of a page one after the other.
pub struct Note<'a> {
    page: &'a Page<'a>,
    source: String,
    tags: Tags,
    /// Addresses that stand apart from their links.
    places: HashMap<String, String>,
    /// Footnotes in the order in which the text names them.
    footnotes: Vec<String>,
    /// So that every heading has another name for links.
    headings: HashMap<String, usize>,
    number: usize,
}

impl<'a> Note<'a> {
    pub fn new(page: &'a Page) -> Self {
        Self {
            page,
            source: String::new(),
            tags: Tags::default(),
            places: HashMap::new(),
            footnotes: Vec::new(),
            headings: HashMap::new(),
            number: 0,
        }
    }

    pub fn html(&mut self, source: &str) -> String {
        source.clone_into(&mut self.source);
        self.number += 1;
        self.places.clear();
        self.footnotes.clear();
        let options = ParseOptions {
            constructs: Constructs {
                math_flow: true,
                math_text: true,
                ..Constructs::gfm()
            },
            ..ParseOptions::gfm()
        };
        // Only its other languages can fail.
        let Ok(Node::Root(root)) = to_mdast(source, &options) else {
            return format!("<pre>{}</pre>\n", escape(source));
        };
        self.find_places(&root.children);
        let mut html = self.all(&root.children);
        html.push_str(&self.tags.close());
        html.push_str(&self.write_footnotes(&root.children));
        html
    }

    fn find_places(&mut self, nodes: &[Node]) {
        for node in nodes {
            if let Node::Definition(place) = node {
                let known = self.places.entry(place.identifier.clone());
                known.or_insert_with(|| place.url.clone());
            }
            if let Some(children) = node.children() {
                self.find_places(children);
            }
        }
    }

    fn all(&mut self, nodes: &[Node]) -> String {
        nodes.iter().map(|node| self.one(node)).collect()
    }

    fn around(&mut self, name: &str, nodes: &[Node]) -> String {
        format!("<{name}>{}</{name}>", self.all(nodes))
    }

    fn one(&mut self, node: &Node) -> String {
        if let Node::Html(html) = node {
            let page = self.page;
            return self.tags.read(&html.value, |image| picture(page, image));
        }
        if self.tags.is_silent() {
            return String::new();
        }
        if let Some(drawn) = Drawn::read(node, &self.source) {
            return self.drawn(&drawn);
        }
        match node {
            Node::Text(text) => escape(&text.value),
            Node::Paragraph(paragraph) => self.around("p", &paragraph.children) + "\n",
            Node::Heading(heading) => {
                let name = self.name_heading(&text_of(&heading.children));
                let depth = heading.depth;
                let inside = self.all(&heading.children);
                format!("<h{depth} id=\"{}\">{inside}</h{depth}>\n", escape(&name))
            }
            Node::Strong(strong) => self.around("strong", &strong.children),
            Node::Emphasis(emphasis) => self.around("em", &emphasis.children),
            Node::Delete(delete) => self.around("del", &delete.children),
            Node::Blockquote(quote) => self.around("blockquote", &quote.children) + "\n",
            Node::InlineCode(code) => format!("<code>{}</code>", escape(&code.value)),
            Node::Break(_) => "<br>\n".to_owned(),
            Node::ThematicBreak(_) => "<hr>\n".to_owned(),
            Node::Code(code) => {
                let language = code.lang.as_deref().unwrap_or("text");
                self.page.code(&code.value, language, false)
            }
            Node::InlineMath(math) => match Formula::in_text(math, &self.source) {
                Some(formula) => self.formula(&formula),
                // A price, or a mistake. It stays as it was written.
                None => {
                    let place = math.position.as_ref();
                    let place = place.map_or(0..0, |place| place.start.offset..place.end.offset);
                    escape(self.source.get(place).unwrap_or_default())
                }
            },
            Node::Link(link) => self.link(&link.url, &link.children),
            Node::LinkReference(link) => {
                let address = self.places.get(&link.identifier).cloned();
                self.link(&address.unwrap_or_default(), &link.children)
            }
            Node::Image(image) => self.picture(&image.url, &image.alt),
            Node::ImageReference(image) => {
                let address = self.places.get(&image.identifier).cloned();
                self.picture(&address.unwrap_or_default(), &image.alt)
            }
            Node::List(list) => self.list(list),
            Node::Table(table) => self.table(table),
            Node::FootnoteReference(note) => {
                let known = self
                    .footnotes
                    .iter()
                    .position(|name| *name == note.identifier);
                let index = known.unwrap_or_else(|| {
                    self.footnotes.push(note.identifier.clone());
                    self.footnotes.len() - 1
                });
                let (page, number) = (self.number, index + 1);
                format!("<sup><a href=\"#note-{page}-{number}\">{number}</a></sup>")
            }
            // Written elsewhere.
            Node::FootnoteDefinition(_) | Node::Definition(_) => String::new(),
            other => match other.children() {
                Some(children) => {
                    let children = children.clone();
                    self.all(&children)
                }
                None => escape(&other.to_string()),
            },
        }
    }

    fn name_heading(&mut self, text: &str) -> String {
        let letters = text.trim().to_lowercase();
        let letters = letters.chars().filter_map(|letter| match letter {
            ' ' => Some('-'),
            '-' | '_' => Some(letter),
            letter => letter.is_alphanumeric().then_some(letter),
        });
        let name: String = letters.collect();
        let count = self.headings.entry(name.clone()).or_default();
        *count += 1;
        match *count {
            1 => name,
            count => format!("{name}-{}", count - 1),
        }
    }

    fn list(&mut self, list: &List) -> String {
        let name = if list.ordered { "ol" } else { "ul" };
        let start = list.start.filter(|start| list.ordered && *start != 1);
        let start = start.map_or(String::new(), |start| format!(" start=\"{start}\""));
        let mut html = format!("<{name}{start}>\n");
        for item in &list.children {
            let Node::ListItem(item) = item else { continue };
            let is_open = list.spread || item.spread;
            html.push_str(match item.checked {
                Some(true) => "<li class=\"task\"><input type=\"checkbox\" disabled checked> ",
                Some(false) => "<li class=\"task\"><input type=\"checkbox\" disabled> ",
                None => "<li>",
            });
            for child in &item.children {
                match child {
                    Node::Paragraph(paragraph)
                        if !is_open && Drawn::read(child, &self.source).is_none() =>
                    {
                        html.push_str(&self.all(&paragraph.children));
                    }
                    child => html.push_str(&self.one(child)),
                }
            }
            html.push_str("</li>\n");
        }
        let _ = writeln!(html, "</{name}>");
        html
    }

    fn table(&mut self, table: &Table) -> String {
        let mut html = String::from("<table>\n");
        for (index, row) in table.children.iter().enumerate() {
            let Node::TableRow(row) = row else { continue };
            let name = if index == 0 { "th" } else { "td" };
            html.push_str("<tr>");
            for (cell, align) in row.children.iter().zip(&table.align) {
                let align = match align {
                    AlignKind::Left | AlignKind::None => "",
                    AlignKind::Right => " class=\"right\"",
                    AlignKind::Center => " class=\"middle\"",
                };
                let inside = cell.children().cloned().unwrap_or_default();
                let _ = write!(html, "<{name}{align}>{}</{name}>", self.all(&inside));
            }
            html.push_str("</tr>\n");
        }
        html.push_str("</table>\n");
        html
    }

    fn write_footnotes(&mut self, nodes: &[Node]) -> String {
        let mut html = String::new();
        let mut index = 0;
        // A footnote can name another one.
        while let Some(name) = self.footnotes.get(index).cloned() {
            index += 1;
            let found = nodes.iter().find_map(|node| match node {
                Node::FootnoteDefinition(note) if note.identifier == name => Some(note),
                _ => None,
            });
            let inside = found.map(|note| self.all(&note.children));
            let _ = writeln!(
                html,
                "<li id=\"note-{}-{index}\">{}</li>",
                self.number,
                inside.unwrap_or_default()
            );
        }
        if html.is_empty() {
            return html;
        }
        format!(
            "<ol class=\"footnotes\">\n{html}</ol>\n{}",
            self.tags.close()
        )
    }

    fn link(&mut self, address: &str, inside: &[Node]) -> String {
        let inside = self.all(inside);
        if !is_safe_link(address) {
            return inside;
        }
        format!("<a href=\"{}\">{inside}</a>", escape(address))
    }

    fn picture(&self, address: &str, alt: &str) -> String {
        let image = Image {
            address: address.to_owned(),
            alt: alt.to_owned(),
            width: None,
        };
        picture(self.page, &image)
    }

    fn drawn(&self, drawn: &Drawn) -> String {
        let inside = match drawn {
            Drawn::Formulas(formulas) => {
                let all = formulas.iter().map(|formula| self.formula(formula));
                all.collect::<Vec<_>>().join("\n")
            }
            Drawn::Diagram(text) => match draw_diagram(text, &self.page.ink()) {
                Ok(Drawing { svg, width, .. }) => format!(
                    "<img src=\"{}\" width=\"{width:.0}\" alt=\"{}\">",
                    data_address("image/svg+xml", svg.as_bytes()),
                    escape(text)
                ),
                Err(problem) => mistake(text, &problem),
            },
        };
        format!("<div class=\"drawn\">{inside}</div>\n")
    }

    fn formula(&self, formula: &Formula) -> String {
        match draw_formula(formula, &self.page.ink()) {
            Ok(drawing) => {
                let below = (drawing.height - drawing.baseline) * FORMULA;
                format!(
                    "<img class=\"formula\" style=\"width:{:.3}em;vertical-align:{:.3}em\" \
                     src=\"{}\" alt=\"{}\">",
                    drawing.width * FORMULA,
                    -below,
                    data_address("image/svg+xml", drawing.svg.as_bytes()),
                    escape(&formula.text)
                )
            }
            Err(problem) => mistake(&formula.text, &problem),
        }
    }
}

fn mistake(text: &str, problem: &str) -> String {
    format!(
        "<code class=\"bad\" title=\"{}\">{}</code>",
        escape(problem),
        escape(text)
    )
}

/// The text without what it looks like, for the name of a heading.
fn text_of(nodes: &[Node]) -> String {
    let text = nodes.iter().map(|node| match node {
        Node::Text(text) => text.value.clone(),
        Node::InlineCode(code) => code.value.clone(),
        other => other
            .children()
            .map(|nodes| text_of(nodes))
            .unwrap_or_default(),
    });
    text.collect()
}

/// What comes before the colon, in small letters. Browsers skip spaces and signs that
/// nobody sees.
fn scheme(address: &str) -> Option<String> {
    let end = address.find([':', '/', '?', '#'])?;
    let letters = address[..end].chars();
    let name = letters.filter(|letter| !letter.is_whitespace() && !letter.is_control());
    address[end..]
        .starts_with(':')
        .then(|| name.collect::<String>().to_lowercase())
}

fn is_safe_link(address: &str) -> bool {
    let is_known = |name: String| matches!(name.as_str(), "http" | "https" | "mailto");
    !address.is_empty() && scheme(address).is_none_or(is_known)
}

/// Files beside the note go into the page. Others stay where they are.
fn picture(page: &Page, image: &Image) -> String {
    let address = match scheme(&image.address).as_deref() {
        Some("http" | "https") => Some(image.address.clone()),
        Some("data") if image.address.starts_with("data:image/") => Some(image.address.clone()),
        Some(_) => None,
        None => page
            .folder
            .and_then(|folder| read_picture(folder, &image.address)),
    };
    let alt = escape(&image.alt);
    let Some(address) = address else {
        return format!("<span class=\"missing\">{alt}</span>");
    };
    let width = image
        .width
        .map_or(String::new(), |width| format!(" width=\"{width}\""));
    format!("<img src=\"{}\"{width} alt=\"{alt}\">", escape(&address))
}

fn read_picture(folder: &Path, address: &str) -> Option<String> {
    let name = address.split(['?', '#']).next()?;
    let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    let kind = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        _ => return None,
    };
    let path = [name.to_owned(), without_percent(name)]
        .into_iter()
        .map(|name| folder.join(name))
        .find(|path| path.is_file())?;
    if fs::metadata(&path).ok()?.len() > MOST_PICTURE {
        return None;
    }
    Some(data_address(kind, &fs::read(path).ok()?))
}

/// `my%20picture.png` as the file is called.
fn without_percent(name: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = name.as_bytes();
    while let [first, after @ ..] = rest {
        let code = after.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        if let Some(byte) = code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            bytes.push(byte);
            rest = &after[2..];
        } else {
            bytes.push(*first);
            rest = after;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
