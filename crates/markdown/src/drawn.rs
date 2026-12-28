//! Which parts of a parsed text are drawings: formulas and diagrams.

use markdown::mdast::{InlineMath, Node};

use crate::{Formula, only_formulas};

/// A block that is drawn instead of written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drawn {
    Formulas(Vec<Formula>),
    Diagram(String),
}

impl Drawn {
    pub fn read(node: &Node, source: &str) -> Option<Self> {
        let one = |text: &str| Some(Self::Formulas(vec![Formula::large(text.trim())]));
        match node {
            Node::Paragraph(paragraph) => {
                formulas_in(&paragraph.children, source).map(Self::Formulas)
            }
            Node::Math(math) if !math.value.trim().is_empty() => one(&math.value),
            Node::Code(code) => match code.lang.as_deref() {
                Some("math") => one(&code.value),
                Some("mermaid") => Some(Self::Diagram(code.value.clone())),
                _ => None,
            },
            _ => None,
        }
    }
}

impl Formula {
    /// Reads one in the middle of a text, where dollar signs can also be prices.
    pub fn in_text(math: &InlineMath, source: &str) -> Option<Self> {
        let place = math.position.as_ref()?;
        let (start, end) = (place.start.offset, place.end.offset);
        let before = source.get(..start)?.chars().next_back();
        let after = source.get(end..)?.chars().next();
        Self::read(before, source.get(start..end)?, after)
    }
}

/// The text of a paragraph that has nothing but text between double dollar signs.
fn formulas_in(paragraph: &[Node], source: &str) -> Option<Vec<Formula>> {
    let mut text = String::new();
    for node in paragraph {
        match node {
            // Its value lacks the marks that a quote has before each line.
            Node::InlineMath(math) => {
                let start = math.position.as_ref()?.start.offset;
                if !source.get(start..)?.starts_with("$$") {
                    return None;
                }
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
