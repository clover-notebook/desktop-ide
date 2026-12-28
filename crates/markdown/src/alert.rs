//! Quotes that GitHub shows as a note or a warning, such as `> [!NOTE]`.

use markdown::mdast::{Blockquote, Node};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl Alert {
    pub fn title(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Warning => "Warning",
            Self::Caution => "Caution",
        }
    }

    /// The marker has the first line for itself, and something follows it. Also
    /// returns what follows.
    pub fn read(quote: &Blockquote) -> Option<(Self, Vec<Node>)> {
        let mut nodes = quote.children.clone();
        let Node::Paragraph(first) = nodes.first_mut()? else {
            return None;
        };
        let Node::Text(text) = first.children.first_mut()? else {
            return None;
        };
        let (line, rest) = match text.value.split_once('\n') {
            Some((line, rest)) => (line, Some(rest.to_owned())),
            None => (text.value.as_str(), None),
        };
        let name = line.trim_end().strip_prefix("[!")?.strip_suffix(']')?;
        let all = [
            Self::Note,
            Self::Tip,
            Self::Important,
            Self::Warning,
            Self::Caution,
        ];
        let alert = all
            .into_iter()
            .find(|alert| alert.title().eq_ignore_ascii_case(name))?;
        match rest {
            Some(rest) if !rest.is_empty() => text.value = rest,
            Some(_) => drop(first.children.remove(0)),
            None => {
                let ends = matches!(first.children.get(1), None | Some(Node::Break(_)));
                if !ends {
                    return None;
                }
                first.children.drain(..first.children.len().min(2));
            }
        }
        if first.children.is_empty() {
            nodes.remove(0);
        }
        (!nodes.is_empty()).then_some((alert, nodes))
    }

    /// The same as Markdown. `written` is the whole quote in its text.
    pub fn read_text(quote: &Blockquote, written: &str) -> Option<(Self, String)> {
        let (alert, _) = Self::read(quote)?;
        let lines = written.lines().skip(1).map(|line| {
            let inside = line.trim_start().strip_prefix('>');
            inside.map_or(line, |line| line.strip_prefix(' ').unwrap_or(line))
        });
        Some((alert, lines.collect::<Vec<_>>().join("\n")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdown::{ParseOptions, to_mdast};

    fn read(source: &str) -> Option<(Alert, String)> {
        let root = to_mdast(source, &ParseOptions::gfm()).unwrap();
        let Some(Node::Blockquote(quote)) = root.children()?.first() else {
            return None;
        };
        Alert::read_text(quote, source)
    }

    #[test]
    fn reads_the_five_kinds() {
        assert_eq!(
            read("> [!NOTE]\n> one\n>\n>     code\n> > two"),
            Some((Alert::Note, "one\n\n    code\n> two".to_owned()))
        );
        assert_eq!(
            read(">[!tip]  \n>**b**"),
            Some((Alert::Tip, "**b**".to_owned()))
        );
        assert_eq!(
            read("> [!Warning]\n>\n> - a"),
            Some((Alert::Warning, "\n- a".to_owned()))
        );
        for name in ["IMPORTANT", "CAUTION"] {
            assert!(read(&format!("> [!{name}]\n> a")).is_some(), "{name}");
        }
    }

    #[test]
    fn leaves_other_quotes_alone() {
        for source in [
            "> a",
            "> [!NOTE]",
            "> [!NOTE] a",
            "> [!NOTE] *a*",
            "> [!OTHER]\n> a",
            "> a\n> [!NOTE]",
            "> - [!NOTE]\n>   a",
        ] {
            assert_eq!(read(source), None, "{source}");
        }
    }
}
