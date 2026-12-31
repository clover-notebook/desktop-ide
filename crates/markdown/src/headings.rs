//! The names that links such as `#first-steps` use for headings, as on GitHub.

use std::collections::HashMap;

use markdown::ParseOptions;
use markdown::mdast::Node;

use crate::nesting::read;

/// Names the headings of one text, from its first to its last.
#[derive(Default)]
pub struct HeadingNames {
    known: HashMap<String, usize>,
}

impl HeadingNames {
    /// The name of the next heading, which is different from all before it.
    pub fn name(&mut self, heading: &str) -> String {
        let letters = heading.trim().to_lowercase();
        let letters = letters.chars().filter_map(|letter| match letter {
            ' ' => Some('-'),
            '-' | '_' => Some(letter),
            letter => letter.is_alphanumeric().then_some(letter),
        });
        let name: String = letters.collect();
        let count = self.known.entry(name.clone()).or_default();
        *count += 1;
        match *count {
            1 => name,
            count => format!("{name}-{}", count - 1),
        }
    }
}

/// The text without what it looks like, for the name of a heading.
pub fn text_of(nodes: &[Node]) -> String {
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

/// Where the text of the heading with this name starts, in bytes.
pub fn find_heading(source: &str, name: &str) -> Option<usize> {
    let root = read(source, &ParseOptions::gfm())?;
    find(&root, &name.to_lowercase(), &mut HeadingNames::default())
}

fn find(node: &Node, name: &str, names: &mut HeadingNames) -> Option<usize> {
    if let Node::Heading(heading) = node {
        let is_it = names.name(&text_of(&heading.children)) == name;
        let start = heading.children.first()?.position()?.start.offset;
        return is_it.then_some(start);
    }
    let mut children = node.children().into_iter().flatten();
    children.find_map(|child| find(child, name, names))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// From 1, the largest.
    pub level: u8,
    pub text: String,
    /// The line of its text, from 1.
    pub line: usize,
}

/// All headings of a text, from its first to its last.
pub fn headings(source: &str) -> Vec<Heading> {
    let mut found = Vec::new();
    if let Some(root) = read(source, &ParseOptions::gfm()) {
        collect(&root, &mut found);
    }
    found
}

fn collect(node: &Node, found: &mut Vec<Heading>) {
    if let Node::Heading(heading) = node {
        let text = text_of(&heading.children);
        if let Some(place) = heading.position.as_ref().filter(|_| !text.is_empty()) {
            found.push(Heading {
                level: heading.depth,
                text,
                line: place.start.line,
            });
        }
        return;
    }
    for child in node.children().into_iter().flatten() {
        collect(child, found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_headings_by_the_names_of_github() {
        let source = "# My `list.c`, v2!\n\ntext\n\n## Été_1\n\n> ## Notes\n\n#\n\n## Notes\n";
        let at = |name| find_heading(source, name).map(|at| &source[at..at + 3]);
        assert_eq!(at("my-listc-v2"), Some("My "));
        assert_eq!(find_heading(source, "été_1"), source.find("Été"));
        assert_eq!(find_heading(source, "notes"), source.find("Notes"));
        assert_eq!(find_heading(source, "notes-1"), source.rfind("Notes"));
        assert_eq!(find_heading(source, "text"), None);
    }

    #[test]
    fn lists_headings_with_their_lines() {
        let source = "# My `list.c`\n\ntext\n\nNotes\n---\n\n#\n\n```\n# no\n```\n### Last\n";
        let found = headings(source).into_iter();
        let found: Vec<_> = found.map(|it| (it.level, it.text, it.line)).collect();
        let expected = [(1, "My list.c", 1), (2, "Notes", 5), (3, "Last", 13)];
        assert_eq!(
            found,
            expected.map(|(level, text, line)| (level, text.into(), line))
        );
    }

    #[test]
    fn leaves_out_code_that_looks_like_a_heading() {
        let source = "```sh\n# install\n```\n\n# install\n";
        assert_eq!(find_heading(source, "install"), source.rfind("install"));
    }
}
