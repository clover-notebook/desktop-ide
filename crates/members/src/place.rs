//! Where new functions and includes go.

use tree_sitter::Node;

use crate::{IncludeAt, Place};

/// The spaces and tabs in front of the line at this place.
fn indent_at(text: &str, at: usize) -> &str {
    let line = &text[text[..at].rfind('\n').map_or(0, |at| at + 1)..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn starts_line(text: &str, at: usize) -> bool {
    let before = &text[text[..at].rfind('\n').map_or(0, |at| at + 1)..at];
    before.trim().is_empty()
}

fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |end| at + end)
}

/// Behind a comment in the same line.
fn after_comment(text: &str, at: usize) -> usize {
    let end = line_end(text, at);
    let rest = text[at..end].trim();
    let is_comment =
        rest.starts_with("//") || rest.starts_with("/*") && rest.find("*/") == Some(rest.len() - 2);
    if is_comment { end } else { at }
}

/// The parts of a class between `public:`, `private:` and the like.
struct Section {
    is_public: bool,
    /// Behind the colon.
    start: usize,
    last: Option<(usize, usize)>,
}

/// In the last public part of the class, or in a new one at its end.
pub fn in_class(text: &str, node: Node, body: Node) -> Place {
    let outer = indent_at(text, node.start_byte()).to_owned();
    let brace = body.end_byte().saturating_sub(1);
    let mut sections = vec![Section {
        is_public: node.kind() != "class_specifier",
        start: body.start_byte() + 1,
        last: None,
    }];
    let mut walk = body.walk();
    for child in body.children(&mut walk) {
        match child.kind() {
            "{" | "}" => {}
            "access_specifier" => sections.push(Section {
                is_public: text[child.byte_range()].starts_with("public"),
                start: child.end_byte(),
                last: None,
            }),
            ":" => {
                if let Some(section) = sections.last_mut().filter(|it| it.last.is_none()) {
                    section.start = child.end_byte();
                }
            }
            ";" => {
                if let Some((_, end)) = sections.last_mut().and_then(|it| it.last.as_mut()) {
                    *end = child.end_byte();
                }
            }
            _ => {
                if let Some(section) = sections.last_mut() {
                    section.last = Some((child.start_byte(), child.end_byte()));
                }
            }
        }
    }
    let count = sections.len();
    let is_empty = |section: &&(usize, Section)| section.1.last.is_none();
    let sections: Vec<_> = sections.into_iter().enumerate().collect();
    let mut public = sections.iter().rev().filter(|(_, it)| it.is_public);
    let chosen = public
        .clone()
        .find(|section| !is_empty(section))
        // The one before the first `private:` of a structure is only there in our list.
        .or_else(|| public.find(|(index, _)| *index > 0 || count == 1));
    let member_indent = |section: &Section| {
        let (start, _) = section.last?;
        starts_line(text, start).then(|| indent_at(text, start).to_owned())
    };
    let mut place = match chosen {
        Some((_, section)) => Place {
            at: section.last.map_or(section.start, |(_, end)| end),
            outer,
            indent: member_indent(section),
            needs_public: false,
            is_before_brace: false,
            gap: 0,
            is_followed: false,
            is_after: section.last.is_some(),
        },
        None => {
            let last = sections.iter().rev().find_map(|(_, it)| it.last);
            let mut indents = sections.iter().filter_map(|(_, it)| member_indent(it));
            Place {
                at: last.map_or(body.start_byte() + 1, |(_, end)| end),
                outer,
                indent: indents.next(),
                needs_public: true,
                is_before_brace: false,
                gap: 0,
                is_followed: false,
                is_after: last.is_some(),
            }
        }
    };
    place.at = after_comment(text, place.at);
    let mut below = text[place.at..brace.max(place.at)].lines().skip(1);
    place.is_followed = below.next().is_some_and(|line| !line.trim().is_empty());
    place.is_before_brace = brace < line_end(text, place.at);
    if place.is_before_brace {
        // The space in front of the brace stays with it otherwise.
        let gap = &text[place.at..brace];
        if gap.trim().is_empty() {
            place.gap = gap.len();
        }
    }
    place
}

/// After a structure in C, with its semicolon.
pub fn after(text: &str, node: Node) -> Place {
    let mut whole = node;
    while let Some(parent) = whole.parent() {
        let is_part = matches!(
            parent.kind(),
            "type_definition" | "declaration" | "struct_specifier"
        );
        if !is_part {
            break;
        }
        whole = parent;
    }
    let mut end = whole.end_byte();
    if !text[whole.byte_range()].ends_with(';')
        && let Some(rest) = text[end..].find(';')
        && text[end..end + rest].trim().is_empty()
    {
        end += rest + 1;
    }
    Place {
        at: after_comment(text, end),
        outer: String::new(),
        indent: None,
        needs_public: false,
        is_before_brace: false,
        gap: 0,
        is_followed: false,
        is_after: true,
    }
}

/// After an enumeration, or in C after everything that it is a part of. It also says whether
/// that is inside of a class.
pub fn after_enum(text: &str, node: Node, is_cpp: bool) -> (Place, bool) {
    let mut whole = node;
    let mut is_member = false;
    while let Some(parent) = whole.parent() {
        let kind = parent.kind();
        is_member = is_cpp && kind == "field_declaration_list";
        let is_list = kind == "translation_unit"
            || kind == "declaration_list"
            || kind.starts_with("preproc_")
            || is_member;
        if is_list {
            break;
        }
        whole = parent;
    }
    let mut place = after(text, whole);
    place.indent = Some(indent_at(text, whole.start_byte()).to_owned());
    let below = text[place.at..].lines().nth(1).unwrap_or_default().trim();
    place.is_followed = !below.is_empty() && !below.starts_with('}');
    (place, is_member)
}

/// After the last include above `before`, or before the first code.
pub fn include_at(text: &str, root: Node, before: usize) -> IncludeAt {
    let mut last = None;
    let mut first = None;
    look(text, root, before, 0, &mut last, &mut first);
    match (last, first) {
        (Some(last), _) => IncludeAt::After(last),
        (None, first) => IncludeAt::Before(first.unwrap_or(before)),
    }
}

fn look(
    text: &str,
    list: Node,
    before: usize,
    depth: usize,
    last: &mut Option<usize>,
    first: &mut Option<usize>,
) {
    let mut walk = list.walk();
    for (index, child) in list.named_children(&mut walk).enumerate() {
        if child.start_byte() >= before {
            break;
        }
        let words = text[child.byte_range()].trim();
        match child.kind() {
            "preproc_include" => {
                let start = child.start_byte();
                *last = Some(line_end(text, start));
            }
            // The lines that keep a header from being read twice.
            "preproc_ifdef" if depth == 0 && words.starts_with("#ifndef") => {
                look(text, child, before, 1, last, first);
            }
            "preproc_def" if depth == 1 && index <= 1 && !words.contains(' ') => {}
            "preproc_def" if depth == 1 && index <= 1 && words.split_whitespace().count() <= 2 => {}
            "identifier" if depth == 1 && index == 0 => {}
            "comment" | "preproc_call" => {}
            _ if first.is_none() => {
                *first = Some(
                    text[..child.start_byte()]
                        .rfind('\n')
                        .map_or(0, |at| at + 1),
                );
            }
            _ => {}
        }
    }
}
