//! HTML inside of Markdown, such as `<kbd>` and `<br>`. Known tags stay, without what
//! they carry. All others are left out, and their text stays.

use crate::write::escape;

/// Tags that only change how their text looks.
const KNOWN: [&str; 24] = [
    "b",
    "blockquote",
    "center",
    "code",
    "dd",
    "del",
    "details",
    "div",
    "dl",
    "dt",
    "em",
    "i",
    "ins",
    "kbd",
    "mark",
    "p",
    "pre",
    "s",
    "small",
    "strong",
    "sub",
    "summary",
    "sup",
    "u",
];
/// Their text is not for people.
const SILENT: [&str; 6] = ["script", "style", "title", "template", "iframe", "noscript"];

/// Keeps the tags of one note in balance, so that it can't close what is around it.
#[derive(Default)]
pub struct Tags {
    open: Vec<&'static str>,
    silent: Option<&'static str>,
}

/// What the note wants to know about a tag that isn't handled here.
pub struct Image {
    pub address: String,
    pub alt: String,
    pub width: Option<u32>,
}

impl Tags {
    /// `image` writes a picture.
    pub fn read(&mut self, text: &str, mut image: impl FnMut(&Image) -> String) -> String {
        let mut html = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('<') {
            self.text(&rest[..start], &mut html);
            rest = &rest[start..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
                continue;
            }
            let Some((tag, length)) = read_tag(rest) else {
                self.text("<", &mut html);
                rest = &rest[1..];
                continue;
            };
            rest = &rest[length..];
            self.tag(&tag, &mut html, &mut image);
        }
        self.text(rest, &mut html);
        html
    }

    fn text(&self, text: &str, html: &mut String) {
        if self.silent.is_none() {
            // Names such as &eacute; are already what HTML wants.
            html.push_str(&escape(text).replace("&amp;", "&"));
        }
    }

    fn tag(&mut self, tag: &Tag, html: &mut String, image: &mut impl FnMut(&Image) -> String) {
        let find = |list: &'static [&str]| list.iter().copied().find(|name| *name == tag.name);
        if let Some(silent) = self.silent {
            if tag.is_end && tag.name == silent {
                self.silent = None;
            }
        } else if let Some(name) = find(&SILENT) {
            self.silent = (!tag.is_end).then_some(name);
        } else if tag.name == "br" || tag.name == "hr" {
            html.push_str(if tag.name == "br" { "<br>" } else { "<hr>" });
        } else if tag.name == "img" && !tag.is_end {
            html.push_str(&image(&Image {
                address: tag.value("src"),
                alt: tag.value("alt"),
                width: tag.value("width").trim_end_matches("px").parse().ok(),
            }));
        } else if let Some(name) = find(&KNOWN) {
            if !tag.is_end {
                self.open.push(name);
                html.push_str(&format!("<{name}>"));
            } else if self.open.contains(&name) {
                while let Some(last) = self.open.pop() {
                    html.push_str(&format!("</{last}>"));
                    if last == name {
                        break;
                    }
                }
            }
        }
    }

    pub fn is_silent(&self) -> bool {
        self.silent.is_some()
    }

    /// Closes what is still open at the end of the note.
    pub fn close(&mut self) -> String {
        self.silent = None;
        let open = self.open.drain(..).rev();
        open.map(|name| format!("</{name}>")).collect()
    }
}

struct Tag {
    name: String,
    is_end: bool,
    values: Vec<(String, String)>,
}

impl Tag {
    fn value(&self, name: &str) -> String {
        let found = self.values.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.clone()).unwrap_or_default()
    }
}

/// A tag at the start of a text, and how long it is.
fn read_tag(text: &str) -> Option<(Tag, usize)> {
    let inside = text.strip_prefix('<')?;
    let (inside, is_end) = match inside.strip_prefix('/') {
        Some(inside) => (inside, true),
        None => (inside, false),
    };
    let is_name = |letter: char| letter.is_ascii_alphanumeric() || letter == '-' || letter == ':';
    let end = inside.find(|letter| !is_name(letter))?;
    if !inside.starts_with(|letter: char| letter.is_ascii_alphabetic()) {
        return None;
    }
    let name = inside[..end].to_ascii_lowercase();
    let mut rest = &inside[end..];
    let mut values = Vec::new();
    loop {
        rest = rest.trim_start_matches(|letter: char| letter.is_whitespace() || letter == '/');
        if let Some(after) = rest.strip_prefix('>') {
            let tag = Tag {
                name,
                is_end,
                values,
            };
            return Some((tag, text.len() - after.len()));
        }
        let end = rest.find(|letter: char| letter.is_whitespace() || "=>/".contains(letter))?;
        if end == 0 {
            // Such as an equals sign without a name.
            rest = &rest[rest.chars().next()?.len_utf8()..];
            continue;
        }
        let key = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let quote = after
                .chars()
                .next()
                .filter(|letter| "\"'".contains(*letter));
            if let Some(quote) = quote {
                let end = after[1..].find(quote)?;
                value = after[1..=end].to_owned();
                rest = &after[end + 2..];
            } else {
                let end = after.find(|letter: char| letter.is_whitespace() || letter == '>')?;
                value = after[..end].to_owned();
                rest = &after[end..];
            }
        }
        values.push((key, value));
    }
}
