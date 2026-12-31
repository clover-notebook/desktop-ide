//! Quotes that GitHub shows as a note or a warning, such as `> [!NOTE]`.

use clover_words::t;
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
            Self::Note => t("Note"),
            Self::Tip => t("Tip"),
            Self::Important => t("Important"),
            Self::Warning => t("Warning"),
            Self::Caution => t("Caution"),
        }
    }

    /// The word in its marker, in small letters. It is the same in every language.
    pub fn id(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Tip => "tip",
            Self::Important => "important",
            Self::Warning => "warning",
            Self::Caution => "caution",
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
            .find(|alert| alert.id().eq_ignore_ascii_case(name))?;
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

    /// Where a place in the text of `read_text` is in the whole quote. Only the
    /// starts of the lines differ, so the ends lead there.
    #[must_use]
    pub fn place_in_quote(written: &str, inside: &str, place: usize) -> Option<usize> {
        let before = inside.get(..place)?;
        let number = before.matches('\n').count();
        let start = before.rfind('\n').map_or(0, |end| end + 1);
        let to_the_end = inside[start..].lines().next().unwrap_or("").len() - (place - start);
        let line = written.lines().nth(number + 1)?;
        let line_start = line.as_ptr() as usize - written.as_ptr() as usize;
        Some(line_start + line.len().checked_sub(to_the_end)?)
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
    fn finds_places_again() {
        let source = "> [!NOTE]\r\n> é\r\n>- [ ] one\r\n  > - [x] two\r\n- [ ] lazy";
        let (_, inside) = read(source).unwrap();
        for word in ["é", "[ ] one", "[x]", "two", "[ ] lazy"] {
            let place = inside.find(word).unwrap();
            let found = Alert::place_in_quote(source, &inside, place);
            assert_eq!(found, source.find(word), "{word}");
        }
        assert_eq!(Alert::place_in_quote(source, &inside, 900), None);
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
