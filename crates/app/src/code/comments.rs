//! What the editor knows about comments for Doxygen.

use std::ops::Range;

use clover_comments::doxygen;
use clover_language::lsp_types::{
    self, CompletionItem, CompletionItemKind, CompletionTextEdit, Hover, HoverContents,
    MarkupContent, MarkupKind, TextEdit,
};
use clover_project::todos::Comments;
use clover_words::t;
use gpui_kit::component::input::{Rope, RopeExt};

/// The comment at a place, together with lines of `///` around it.
fn comment_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let mut found: Option<Range<usize>> = None;
    for comment in Comments::C.ranges(text) {
        let goes_on = found.as_ref().is_some_and(|last| {
            text[last.start..].starts_with("//")
                && text[comment.start..].starts_with("//")
                && text[last.end..comment.start].trim().is_empty()
                && text[last.end..comment.start].matches('\n').count() == 1
        });
        match &mut found {
            Some(last) if goes_on => last.end = comment.end,
            Some(last) if last.contains(&offset) || last.end == offset => break,
            _ if comment.start > offset => return None,
            _ => found = Some(comment),
        }
    }
    found.filter(|range| range.start <= offset && offset <= range.end)
}

fn line_at(text: &Rope, offset: usize) -> (usize, String) {
    let row = text.offset_to_position(offset).line as usize;
    (
        text.line_start_offset(row),
        text.slice_line(row).to_string(),
    )
}

/// The commands of Doxygen, after an `@` or a backslash in such a comment.
pub fn commands(text: &Rope, offset: usize) -> Option<Vec<CompletionItem>> {
    let (start, line) = line_at(text, offset);
    let before = &line[..offset - start];
    let typed = before.trim_end_matches(|letter: char| letter.is_ascii_alphabetic());
    let sign = typed.strip_suffix(['@', '\\'])?;
    if !(sign.is_empty() || sign.ends_with([' ', '*', '/', '!'])) {
        return None;
    }
    let whole = text.to_string();
    let comment = comment_at(&whole, offset)?;
    doxygen::inside(&whole[comment])?;
    let range = lsp_types::Range::new(
        text.offset_to_position(start + typed.len()),
        text.offset_to_position(offset),
    );
    let word = &before[typed.len()..];
    let fitting = doxygen::COMMANDS
        .iter()
        .filter(|(name, _)| name.starts_with(word));
    let items = fitting
        .enumerate()
        .map(|(index, (name, about))| CompletionItem {
            label: (*name).to_owned(),
            detail: Some(t(about).to_owned()),
            kind: Some(CompletionItemKind::KEYWORD),
            sort_text: Some(format!("{index:02}")),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                range,
                format!("{name} "),
            ))),
            ..CompletionItem::default()
        });
    Some(items.collect())
}

/// The comment under the pointer as people will read it, if it has commands.
pub fn shown(text: &Rope, offset: usize) -> Option<Hover> {
    let (_, line) = line_at(text, offset);
    if !line.trim_start().starts_with(['*', '/']) && !line.contains("//") && !line.contains("/*") {
        return None;
    }
    let whole = text.to_string();
    let comment = comment_at(&whole, offset)?;
    let inside = doxygen::inside(&whole[comment])?;
    let value = doxygen::to_markdown(&inside);
    // Without a command, it would only say again what is there.
    if !inside.contains(['@', '\\']) || value == inside {
        return None;
    }
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        // The editor would color all of it.
        range: None,
    })
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn at(marked: &str) -> (Rope, usize) {
        let offset = marked.find('¦').unwrap();
        (Rope::from(marked.replace('¦', "").as_str()), offset)
    }

    #[test]
    fn offers_commands_in_comments_for_doxygen() {
        let names = |marked: &str| {
            let (text, offset) = at(marked);
            let found = commands(&text, offset);
            found.map(|all| all.into_iter().map(|it| it.label).collect::<Vec<_>>())
        };
        assert_eq!(names("/// @ret¦").unwrap(), ["return", "retval"]);
        assert!(names("/**\n * \\¦\n */").unwrap().len() > 20);
        for marked in [
            "// @ret¦",
            "/// me@ret¦",
            "char *a = \"\\¦\";",
            "/** a */ @¦",
        ] {
            assert_eq!(names(marked), None, "{marked}");
        }
    }

    #[test]
    fn shows_only_comments_with_commands() {
        let shows = |marked: &str| {
            let (text, offset) = at(marked);
            match shown(&text, offset)?.contents {
                HoverContents::Markup(words) => Some(words.value),
                _ => None,
            }
        };
        let two = "int a;\n/// One @p b\n/// @return¦ two\nint f(int b);";
        assert_eq!(shows(two).unwrap(), "One `b`\n\n**Returns:** two");
        for marked in ["/// Only¦ words", "// @return¦ a", "/// @return a\nint¦ b;"] {
            assert_eq!(shows(marked), None, "{marked}");
        }
    }
}
