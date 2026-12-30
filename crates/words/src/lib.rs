//! Puts the interface in the chosen language. The English text in the code is also
//! the key of its translations, as in the web IDE, so code stays readable and a text
//! without a translation still shows in English. `tests/catalogs.rs` finds the texts
//! by the names of these functions, so call them with the text itself.

mod languages;

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

pub use languages::{Form, Language};
use serde_json::Value;

/// Names that a text has in brackets, with what comes in their place.
pub type Values<'a> = &'a [(&'a str, &'a dyn Display)];

static CURRENT: AtomicUsize = AtomicUsize::new(0);
/// Each is read once someone chooses its language, and then stays.
static CATALOGS: [OnceLock<Catalog>; Language::ALL.len()] =
    [const { OnceLock::new() }; Language::ALL.len()];

#[derive(Default)]
struct Catalog {
    texts: HashMap<String, String>,
    plurals: HashMap<String, HashMap<String, String>>,
}

fn source(language: Language) -> &'static str {
    use Language::*;
    match language {
        English => "{}",
        French => include_str!("../catalogs/fr.json"),
        Spanish => include_str!("../catalogs/es.json"),
        Italian => include_str!("../catalogs/it.json"),
        German => include_str!("../catalogs/de.json"),
        Portuguese => include_str!("../catalogs/pt.json"),
        Russian => include_str!("../catalogs/ru.json"),
        Chinese => include_str!("../catalogs/zh.json"),
        Japanese => include_str!("../catalogs/ja.json"),
        Korean => include_str!("../catalogs/ko.json"),
        Arabic => include_str!("../catalogs/ar.json"),
    }
}

impl Catalog {
    fn read(source: &str) -> Self {
        let mut catalog = Self::default();
        // Our own files, which a test reads. In English, everything still works.
        let Ok(Value::Object(entries)) = serde_json::from_str(source) else {
            return catalog;
        };
        for (english, translation) in entries {
            match translation {
                // One that nobody has translated yet.
                Value::String(text) if text.is_empty() => {}
                Value::String(text) => {
                    catalog.texts.insert(english, text);
                }
                Value::Object(forms) => {
                    let forms = forms.into_iter().filter_map(|(form, text)| {
                        let text = text.as_str().filter(|text| !text.is_empty())?;
                        Some((form, text.to_owned()))
                    });
                    catalog.plurals.insert(english, forms.collect());
                }
                _ => {}
            }
        }
        catalog
    }
}

fn catalog() -> &'static Catalog {
    let at = CURRENT.load(Ordering::Relaxed);
    CATALOGS[at].get_or_init(|| Catalog::read(source(Language::ALL[at])))
}

pub fn set_language(language: Language) {
    let at = Language::ALL.iter().position(|&it| it == language);
    CURRENT.store(at.unwrap_or(0), Ordering::Relaxed);
}

pub fn language() -> Language {
    Language::ALL[CURRENT.load(Ordering::Relaxed)]
}

/// What follows `||` tells translators apart two uses of one English word.
fn shown(english: &str) -> &str {
    english.split_once("||").map_or(english, |(text, _)| text)
}

/// The translation of a text.
pub fn t(english: &'static str) -> &'static str {
    let translation = catalog().texts.get(english);
    translation.map_or_else(|| shown(english), String::as_str)
}

/// The English text behind a translation, by which people find it in every language.
pub fn english(translation: &str) -> Option<&'static str> {
    let mut texts = catalog().texts.iter();
    let found = texts.find(|(_, text)| *text == translation);
    found.map(|(english, _)| shown(english))
}

/// Marks a text in a constant or a table. It is translated by [`t`] where it is
/// shown, because the language can change later.
pub const fn msg(english: &'static str) -> &'static str {
    english
}

/// Translates a text with values in it: `t!("Delete {name}?", name)`, or
/// `t!("Delete {name}?", name = file.name())`.
#[macro_export]
macro_rules! t {
    ($english:literal $(, $name:ident $(= $value:expr)?)+ $(,)?) => {
        $crate::fill($crate::t($english), &[$((stringify!($name), $crate::t!(@ $name $($value)?))),+])
    };
    (@ $name:ident $value:expr) => { &$value as &dyn ::std::fmt::Display };
    (@ $name:ident) => { &$name as &dyn ::std::fmt::Display };
}

/// Translates a number of things: `plural(files, "{count} file", "{count} files", &[])`.
pub fn plural(count: usize, one: &'static str, other: &'static str, values: Values) -> String {
    let form = language().plural(count as u64).id();
    let forms = catalog().plurals.get(other);
    let translation = forms.and_then(|forms| forms.get(form).or_else(|| forms.get("other")));
    let text = match translation {
        Some(text) => text,
        None if count == 1 => shown(one),
        None => shown(other),
    };
    // The caller may write the number in another way, such as with groups of digits.
    let mut all = values.to_vec();
    all.push(("count", &count));
    fill(text, &all)
}

/// Such as "one, two and three".
pub fn all_of(names: &[impl AsRef<str>]) -> String {
    let names: Vec<_> = names.iter().map(AsRef::as_ref).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [others @ .., last] => t!("{names} and {last}", names = others.join(", "), last),
    }
}

struct Piece<'a> {
    before: &'a str,
    /// The name in brackets after it, if there is one.
    name: Option<&'a str>,
}

/// The parts of a text such as `Delete {name}?`.
fn pieces(text: &str) -> impl Iterator<Item = Piece<'_>> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest.take()?;
        let mut from = 0;
        while let Some(open) = text[from..].find('{').map(|at| from + at) {
            let name = text[open + 1..].split('}').next().unwrap_or_default();
            let is_name = !name.is_empty()
                && name.len() < text.len() - open - 1
                && name
                    .chars()
                    .all(|it| it.is_ascii_alphanumeric() || it == '_');
            if is_name {
                rest = Some(&text[open + name.len() + 2..]);
                return Some(Piece {
                    before: &text[..open],
                    name: Some(name),
                });
            }
            from = open + 1;
        }
        Some(Piece {
            before: text,
            name: None,
        })
    })
}

/// Puts values in the place of the names in brackets.
pub fn fill(text: &str, values: Values) -> String {
    let isolates = language().is_right_to_left();
    let mut filled = String::with_capacity(text.len() + 16);
    for piece in pieces(text) {
        filled += piece.before;
        let Some(name) = piece.name else { continue };
        match values.iter().find(|(known, _)| *known == name) {
            // Keeps the name of a file whole inside a sentence that runs the other way.
            Some((_, value)) if isolates => filled += &format!("\u{2068}{value}\u{2069}"),
            Some((_, value)) => filled += &value.to_string(),
            None => filled += &format!("{{{name}}}"),
        }
    }
    filled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_values() {
        let (name, count) = ("a.c", 3);
        assert_eq!(t!("Delete {name}?", name), "Delete a.c?");
        assert_eq!(t!("{n} in {name}", n = count + 1, name), "4 in a.c");
        assert_eq!(
            fill("int main() { {a} } {b", &[("a", &1)]),
            "int main() { 1 } {b"
        );
        assert_eq!(
            fill("{other}{a}", &[("a", &"{b}"), ("b", &2)]),
            "{other}{b}"
        );
    }

    #[test]
    fn lists_names() {
        assert_eq!(all_of(&["a"; 0]), "");
        assert_eq!(all_of(&["a"]), "a");
        assert_eq!(all_of(&["a", "b", "c"]), "a, b and c");
    }

    #[test]
    fn hides_what_is_for_translators() {
        assert_eq!(t("Open||adjective"), "Open");
        let files = |count| plural(count, "{count} file||x", "{count} files||x", &[]);
        assert_eq!(
            [files(0), files(1), files(2)],
            ["0 files", "1 file", "2 files"]
        );
    }
}
