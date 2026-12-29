//! Other parameters for a function, where it is declared and wherever it is called.
//!
//! What a place is comes from clangd. The lists themselves are read from the text, so
//! that everything that doesn't change stays as people wrote it.

use clover_words::{msg, t};
use std::ops::Range;

use super::{Node, tree::Tree};

/// One parameter of the function as it should be.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parameter {
    /// Its type and name, such as `const char *name`.
    pub text: String,
    /// Which one it was before.
    pub from: Option<usize>,
    /// What the calls that exist give for a new one.
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Declaration,
    Definition,
    Call,
}

/// A place in a file where the function is named.
#[derive(Clone, Debug)]
pub struct Site {
    /// The name itself, in bytes.
    pub name: Range<usize>,
    pub kind: Kind,
    /// Where the body of the definition names its parameters, with their numbers.
    pub uses: Vec<(usize, Range<usize>)>,
}

/// The parameters as someone wrote them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signature {
    /// Without the values that calls can leave out.
    pub parameters: Vec<String>,
    /// Those values.
    pub defaults: Vec<Option<String>>,
    /// Whether it ends with `...`.
    pub takes_more: bool,
}

/// What `node`, which clangd read at `name`, says about that place. The answer is why
/// it can't be changed if it can't.
pub fn site(text: &str, name: Range<usize>, node: &Node) -> Result<Site, String> {
    let word = &text[name.clone()];
    if !text[name.end..].trim_start().starts_with('(') {
        return Err(t!("“{word}” is used without calling it here", word));
    }
    if node.role == "expression" {
        let kind = Kind::Call;
        let uses = Vec::new();
        return Ok(Site { name, kind, uses });
    }
    if !matches!(node.kind.as_str(), "Function" | "CXXMethod") {
        return Err(match node.kind.as_str() {
            "CXXConstructor" | "CXXDestructor" => {
                t("Constructors can't be changed this way yet").to_owned()
            }
            _ => t!("It isn't clear what “{word}” is here", word),
        });
    }
    let tree = Tree::new(text, node);
    let head = tree.range(0).map_or("", |range| {
        let end = tree.body().and_then(|body| tree.range(body));
        &text[range.start..end.map_or(range.end, |body| body.start)]
    });
    let is_word = |own: &str| super::has_word(head, own);
    if is_word("virtual") || is_word("override") || is_word("final") {
        return Err(t("Virtual functions can't be changed this way yet").to_owned());
    }
    if tree.body().is_none() {
        let kind = Kind::Declaration;
        let uses = Vec::new();
        return Ok(Site { name, kind, uses });
    }
    let own: Vec<usize> = (0..tree.len())
        .filter(|&part| {
            let above = tree[part].parent;
            // Those of a lambda or of a parameter that is a function are further inside.
            tree.kind(part) == "ParmVar"
                && above.is_some_and(|above| tree[above].parent == Some(0) || above == 0)
        })
        .collect();
    let mut uses = Vec::new();
    for mention in tree.mentions(0..tree.len()) {
        let number = own.iter().position(|&own| own == mention.declaration);
        if let Some((number, range)) = number.zip(tree.range(mention.part)) {
            uses.push((number, range));
        }
    }
    let kind = Kind::Definition;
    Ok(Site { name, kind, uses })
}

/// The parameters behind the name that ends here.
pub fn read(text: &str, name_end: usize) -> Option<Signature> {
    let list = list(text, name_end, true)?;
    let mut signature = Signature::default();
    for item in &list.items {
        let item = &text[item.clone()];
        if item == "..." {
            signature.takes_more = true;
            continue;
        }
        let (own, default) = without_default(item);
        signature.parameters.push(own.to_owned());
        signature.defaults.push(default.map(str::to_owned));
    }
    if signature.parameters == ["void"] {
        return Some(Signature::default());
    }
    Some(signature)
}

/// The text of a file after the change.
///
/// `old` is the function before, with the values that any declaration has for it.
pub fn change(
    text: &str,
    sites: &[Site],
    old: &Signature,
    new: &[Parameter],
    is_cpp: bool,
) -> Result<String, String> {
    let mut steps: Vec<(Range<usize>, Step)> = Vec::new();
    for site in sites {
        steps.push((site.name.clone(), Step::List(site.kind)));
        for (number, range) in &site.uses {
            let before = name_of(old.parameters.get(*number).map_or("", String::as_str));
            let after = new.iter().find(|new| new.from == Some(*number));
            let Some(after) = after else {
                return Err(t!(
                    "“{range}” is still used in the function, so it can't go.",
                    range = &text[range.clone()]
                ));
            };
            let after = name_of(&after.text);
            // A macro can name it too, whose text stays.
            if after != before && before == Some(&text[range.clone()]) {
                let after = after.ok_or(t("A parameter that is used needs a name."))?;
                steps.push((range.clone(), Step::Name(after.to_owned())));
            }
        }
    }
    // From the end, so that places before stay right. What is inside of a call starts
    // later than the call.
    steps.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    steps.dedup_by_key(|(range, _)| range.start);
    let mut text = text.to_owned();
    for (range, step) in steps {
        match step {
            Step::Name(name) => text.replace_range(range, &name),
            Step::List(Kind::Call) => {
                let (inside, words) = arguments(&text, range.end, old, new)?;
                text.replace_range(inside, &words);
            }
            Step::List(_) => {
                let (inside, words) = parameters(&text, range.end, old, new, is_cpp)?;
                text.replace_range(inside, &words);
            }
        }
    }
    Ok(text)
}

/// How many calls gave a parameter that goes away a value that also did something.
pub fn losses(text: &str, sites: &[Site], old: &Signature, new: &[Parameter]) -> usize {
    let gone = |number: usize| {
        number < old.parameters.len() && !new.iter().any(|it| it.from == Some(number))
    };
    let does = |value: &str| {
        ["(", "++", "--", "="]
            .iter()
            .any(|sign| value.contains(sign))
    };
    let calls = sites.iter().filter(|site| site.kind == Kind::Call);
    let loses = |site: &&Site| {
        let list = list(text, site.name.end, false);
        let items = list.map_or(Vec::new(), |list| list.items);
        let mut items = items.into_iter().enumerate();
        items.any(|(number, item)| gone(number) && does(&text[item]))
    };
    calls.filter(loses).count()
}

enum Step {
    Name(String),
    List(Kind),
}

struct List {
    /// Everything between the parentheses.
    inside: Range<usize>,
    items: Vec<Range<usize>>,
}

const UNCLEAR: &str = msg("One of the places can't be read for certain, so nothing was changed");

fn unclear(text: &str, at: usize) -> String {
    let start = super::line_start(text, at);
    let line = text[start..].lines().next().unwrap_or_default().trim();
    format!("{}: {line}", t(UNCLEAR))
}

fn parameters(
    text: &str,
    name_end: usize,
    old: &Signature,
    new: &[Parameter],
    is_cpp: bool,
) -> Result<(Range<usize>, String), String> {
    let list = list(text, name_end, true).ok_or_else(|| unclear(text, name_end))?;
    let own = read(text, name_end).unwrap_or_default();
    // `()` in C before C23 says nothing about the parameters.
    if own.parameters.len() != old.parameters.len() {
        return Err(unclear(text, name_end));
    }
    let mut words = Vec::new();
    let mut last_default: Option<String> = None;
    for parameter in new {
        let from = parameter.from;
        let written = match from {
            Some(from) => updated(
                &own.parameters[from],
                &old.parameters[from],
                &parameter.text,
            ),
            None => parameter.text.trim().to_owned(),
        };
        let default = from.and_then(|from| own.defaults[from].clone());
        if default.is_none()
            && let Some(before) = &last_default
        {
            return Err(t!(
                "“{written}” would come after “{before}”, which calls can leave out. Put it before that one.",
                written,
                before
            ));
        }
        words.push(match &default {
            Some(value) => format!("{written} = {value}"),
            None => written.clone(),
        });
        last_default = default.map(|_| written);
    }
    if own.takes_more {
        words.push("...".to_owned());
    }
    if words.is_empty() && !is_cpp {
        words.push("void".to_owned());
    }
    Ok(joined(text, &list, words))
}

/// A parameter at one place. Its declaration there can have another name or none.
fn updated(own: &str, old: &str, new: &str) -> String {
    let new = new.trim();
    let same = |a: &str, b: &str| a.split_whitespace().eq(b.split_whitespace());
    if same(old, new) {
        return own.to_owned();
    }
    let (Some(name), Some(old_name), Some(new_name)) =
        (name_range(own), name_of(old), name_of(new))
    else {
        let kind = |text: &str| {
            let name = name_range(text).unwrap_or(text.len()..text.len());
            let (before, after) = (&text[..name.start], &text[name.end..]);
            format!("{before}{after}")
                .split_whitespace()
                .collect::<String>()
        };
        // Only the name is another one, which this place doesn't have.
        return match name_range(own).is_none() && kind(old) == kind(new) {
            true => own.to_owned(),
            false => new.to_owned(),
        };
    };
    let is_other = own[name.clone()] != *old_name;
    let with = |text: &str, name: &str| {
        let range = name_range(text).unwrap_or_default();
        format!("{}{name}{}", &text[..range.start], &text[range.end..])
    };
    if same(&with(old, new_name), new) {
        return match is_other {
            true => own.to_owned(),
            false => with(own, new_name),
        };
    }
    match is_other {
        true => with(new, &own[name]),
        false => new.to_owned(),
    }
}

fn arguments(
    text: &str,
    name_end: usize,
    old: &Signature,
    new: &[Parameter],
) -> Result<(Range<usize>, String), String> {
    let needed = old.defaults.iter().take_while(|it| it.is_none()).count();
    let fits = |list: &List| {
        let count = list.items.len();
        count >= needed && (count <= old.parameters.len() || old.takes_more)
    };
    // `a < b, c > d` can be two values or one with a template.
    let plain = list(text, name_end, false).filter(fits);
    let nested = list(text, name_end, true).filter(fits);
    let list = match (plain, nested) {
        (Some(plain), Some(nested)) if plain.items.len() != nested.items.len() => None,
        (plain, nested) => plain.or(nested),
    };
    let list = list.ok_or_else(|| unclear(text, name_end))?;
    let given: Vec<&str> = list.items.iter().map(|item| &text[item.clone()]).collect();
    let mut words: Vec<Result<String, String>> = Vec::new();
    for parameter in new {
        words.push(match parameter.from {
            None => Ok(parameter.value.trim().to_owned()),
            Some(from) => match given.get(from) {
                Some(given) => Ok((*given).to_owned()),
                None => Err(old.defaults[from].clone().unwrap_or_default()),
            },
        });
    }
    let more = given.iter().skip(old.parameters.len());
    words.extend(more.map(|given| Ok((*given).to_owned())));
    // Calls go on leaving out what they left out, as long as nothing comes after it.
    while words.last().is_some_and(Result::is_err) {
        words.pop();
    }
    let words = words
        .into_iter()
        .map(|word| word.unwrap_or_else(|default| default));
    Ok(joined(text, &list, words.collect()))
}

/// The new list with the space and the line breaks of the old one.
fn joined(text: &str, list: &List, words: Vec<String>) -> (Range<usize>, String) {
    let inside = &text[list.inside.clone()];
    if words.is_empty() {
        return (list.inside.clone(), String::new());
    }
    let (Some(first), Some(last)) = (list.items.first(), list.items.last()) else {
        return (list.inside.clone(), words.join(", "));
    };
    let before = &inside[..first.start - list.inside.start];
    let after = &inside[last.end - list.inside.start..];
    let mut gap = list
        .items
        .windows(2)
        .map(|two| &text[two[0].end..two[1].start]);
    let gap = gap.find(|gap| gap.contains('\n') && gap.trim() == ",");
    let gap = gap.unwrap_or(", ");
    let count = words.len();
    let mut new = before.to_owned();
    for (number, word) in words.into_iter().enumerate() {
        // A comment up to the end of the line would swallow the comma.
        let ends = word.lines().last().is_some_and(|line| line.contains("//"));
        new += &word;
        if ends && !(number + 1 == count && after.starts_with(['\n', '\r'])) {
            new.push('\n');
        }
        if number + 1 < count {
            new += gap;
        }
    }
    (list.inside.clone(), new + after)
}

/// The list in parentheses behind a name. With `angles`, `<` and `>` hold together what
/// is between them.
fn list(text: &str, name_end: usize, angles: bool) -> Option<List> {
    let rest = &text[name_end..];
    let open = name_end + rest.len() - rest.trim_start().len();
    if !text[open..].starts_with('(') {
        return None;
    }
    let bytes = text.as_bytes();
    let mut closing = vec![b')'];
    let (mut at, mut start) = (open + 1, open + 1);
    let mut items = Vec::new();
    let mut add = |range: Range<usize>| {
        let item = &text[range.clone()];
        let start = range.start + item.len() - item.trim_start().len();
        items.push(start..(start + item.trim().len()));
    };
    while at < bytes.len() {
        if let Some(end) = after_quiet(text, at) {
            at = end;
            continue;
        }
        let byte = bytes[at];
        match byte {
            b'(' => closing.push(b')'),
            b'[' => closing.push(b']'),
            b'{' => closing.push(b'}'),
            b'<' if angles => closing.push(b'>'),
            b'>' if angles && bytes[at - 1] != b'-' => {
                if closing.last() == Some(&b'>') {
                    closing.pop();
                }
            }
            b')' | b']' | b'}' => {
                // `a < b` had no other end.
                while closing.last() == Some(&b'>') {
                    closing.pop();
                }
                if closing.pop() != Some(byte) {
                    return None;
                }
                if closing.is_empty() {
                    if !text[start..at].trim().is_empty() || at > start && start > open + 1 {
                        add(start..at);
                    }
                    let inside = open + 1..at;
                    return Some(List { inside, items });
                }
            }
            b',' if closing.len() == 1 => {
                add(start..at);
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// Where a comment, a text or a letter ends that starts here.
fn after_quiet(text: &str, at: usize) -> Option<usize> {
    let rest = &text.as_bytes()[at..];
    let find = |words: &str, from: usize| {
        let place = text.get(at + from..)?.find(words)?;
        Some(at + from + place + words.len())
    };
    let is_in_word = |at: usize| {
        let before = text.as_bytes()[..at].last();
        before.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    };
    match rest {
        [b'/', b'/', ..] => Some(find("\n", 2).unwrap_or(text.len())),
        [b'/', b'*', ..] => Some(find("*/", 2).unwrap_or(text.len())),
        [b'R', b'"', ..] if !is_in_word(at) => {
            let mark = text.get(at + 2..)?.split('(').next()?;
            find(&format!("){mark}\""), 2)
        }
        // `1'000` is one number, while `u'a'` is a letter.
        [b'\'', ..] if text.as_bytes()[..at].last().is_some_and(u8::is_ascii_digit) => Some(at + 1),
        [quote @ (b'"' | b'\''), rest @ ..] => {
            let mut inside = rest.iter().enumerate();
            while let Some((place, byte)) = inside.next() {
                match byte {
                    b'\\' => {
                        inside.next();
                    }
                    byte if byte == quote => return Some(at + place + 2),
                    _ => {}
                }
            }
            Some(text.len())
        }
        _ => None,
    }
}

/// A parameter and the value that calls can leave out.
fn without_default(item: &str) -> (&str, Option<&str>) {
    let mut depth = 0;
    let mut at = 0;
    while at < item.len() {
        if let Some(end) = after_quiet(item, at) {
            at = end;
            continue;
        }
        match item.as_bytes()[at] {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' | b'>' => depth -= 1,
            b'=' if depth == 0 => return (item[..at].trim_end(), Some(item[at + 1..].trim())),
            _ => {}
        }
        at += 1;
    }
    (item, None)
}

/// The name in a parameter, if it has one.
pub fn name_of(parameter: &str) -> Option<&str> {
    name_range(parameter).map(|range| &parameter[range])
}

fn name_range(parameter: &str) -> Option<Range<usize>> {
    let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
    let words = |text: &str, from: usize| -> Vec<Range<usize>> {
        let mut found: Vec<Range<usize>> = Vec::new();
        for (at, letter) in text.char_indices().filter(|(_, letter)| is_part(*letter)) {
            let end = from + at + letter.len_utf8();
            match found.last_mut() {
                Some(last) if last.end == from + at => last.end = end,
                _ => found.push(from + at..end),
            }
        }
        found
    };
    // `void (*name)(int)` and `int (&name)[3]`
    for start in ["(*", "(&"] {
        if let Some(at) = parameter.find(start) {
            let end = at + parameter[at..].find([')', '['])?;
            let last = words(&parameter[at..end], at).pop()?;
            return (&parameter[last.clone()] != "const").then_some(last);
        }
    }
    let end = parameter.find('[').unwrap_or(parameter.len());
    let mut all = words(&parameter[..end], 0);
    let last = all.pop()?;
    let is_last = parameter[last.end..end].trim().is_empty();
    let before = parameter[..last.start].trim_end();
    let types = [
        "int", "char", "short", "long", "float", "double", "signed", "unsigned", "void", "bool",
        "_Bool", "auto", "const", "volatile", "restrict", "wchar_t", "char8_t", "char16_t",
        "char32_t",
    ];
    let marks = [
        "const", "volatile", "struct", "union", "enum", "class", "typename", "register",
    ];
    let has_type = all
        .iter()
        .any(|word| !marks.contains(&&parameter[word.clone()]));
    // `struct point` and `ns::point` are only a type.
    let is_type = types.contains(&&parameter[last.clone()])
        || before.ends_with("::")
        || !has_type
        || all.last().is_some_and(|word| {
            marks[2..].contains(&&parameter[word.clone()]) && before.len() == word.end
        });
    (is_last && !is_type && !parameter[last.clone()].starts_with(|it: char| it.is_ascii_digit()))
        .then_some(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(text: &str, word: &str, kind: Kind) -> Site {
        let start = text.find(word).unwrap();
        let name = start..start + word.find('(').unwrap();
        let uses = Vec::new();
        Site { name, kind, uses }
    }

    fn kept(text: &str, from: usize) -> Parameter {
        Parameter {
            text: text.into(),
            from: Some(from),
            value: String::new(),
        }
    }

    fn added(text: &str, value: &str) -> Parameter {
        Parameter {
            text: text.into(),
            from: None,
            value: value.into(),
        }
    }

    #[test]
    fn finds_the_name_of_a_parameter() {
        for (text, name) in [
            ("int a", Some("a")),
            ("const char *name", Some("name")),
            ("const char*", None),
            ("unsigned int", None),
            ("struct point", None),
            ("struct point p", Some("p")),
            ("std::string", None),
            ("const std::vector<int> &all", Some("all")),
            ("const Lamp &", None),
            ("Lamp", None),
            ("Lamp lamp", Some("lamp")),
            ("void (*done)(int, int)", Some("done")),
            ("int cells[3][4]", Some("cells")),
            ("char *const *names", Some("names")),
        ] {
            assert_eq!(name_of(text), name, "{text}");
        }
    }

    #[test]
    fn reads_every_kind_of_list() {
        let read = |text: &str| read(text, 1).unwrap();
        let signature =
            read("f(std::map<int, int> a, char c = ',', /* , */ int (*b)(int, int), ...)");
        assert_eq!(
            signature.parameters,
            [
                "std::map<int, int> a",
                "char c",
                "/* , */ int (*b)(int, int)"
            ]
        );
        assert_eq!(signature.defaults[1].as_deref(), Some("','"));
        assert!(signature.takes_more);
        assert_eq!(read("f(void)"), Signature::default());
        assert_eq!(read("f( )"), Signature::default());
    }

    #[test]
    fn changes_calls_and_keeps_their_form() {
        let old = read("f(int a, int b, int c = 3)", 1).unwrap();
        let change = |text: &str, new: &[Parameter]| {
            super::change(text, &[site(text, "f(", Kind::Call)], &old, new, true)
        };
        let swapped = [kept("int b", 1), kept("int a", 0), kept("int c", 2)];
        assert_eq!(
            change("f(1, g(2, 3));", &swapped).unwrap(),
            "f(g(2, 3), 1);"
        );
        assert_eq!(
            change("f(\n    \"(,\", // One\n    '\\'', 1'000);", &swapped).unwrap(),
            "f(\n    // One\n    '\\'', \"(,\", 1'000);"
        );
        // A value that was left out has to be written once something comes after it.
        let last = [
            kept("int a", 0),
            kept("int b", 1),
            kept("int c", 2),
            added("int d", "9"),
        ];
        assert_eq!(change("f(1, 2);", &last).unwrap(), "f(1, 2, 3, 9);");
        assert_eq!(change("f(1, 2, 4);", &last).unwrap(), "f(1, 2, 4, 9);");
        assert_eq!(change("f(1, 2);", &[kept("int a", 0)]).unwrap(), "f(1);");
        assert_eq!(change("f(1, 2);", &[]).unwrap(), "f();");
        let count = |text: &str| {
            losses(
                text,
                &[site(text, "f(", Kind::Call)],
                &old,
                &[kept("int a", 0)],
            )
        };
        assert_eq!((count("f(g(1), 2);"), count("f(1, i++);")), (0, 1));
        // One value with a template, or two that are compared.
        assert!(change("f(1, p<int, int>(2));", &swapped).is_err());
        assert!(change("f(1);", &swapped).is_err());
    }

    #[test]
    fn changes_declarations_and_keeps_their_words() {
        let old = read("f(int a, const char *b)", 1).unwrap();
        let change = |text: &str, new: &[Parameter], is_cpp| {
            super::change(
                text,
                &[site(text, "f(", Kind::Declaration)],
                &old,
                new,
                is_cpp,
            )
        };
        let named = [kept("int count", 0), kept("const char *b", 1)];
        assert_eq!(
            change("int f(int a, const char *text);", &named, false).unwrap(),
            "int f(int count, const char *text);"
        );
        assert_eq!(
            change("int f(int, const char *);", &named, false).unwrap(),
            "int f(int, const char *);"
        );
        let wider = [kept("long a", 0), kept("const char *b", 1)];
        assert_eq!(
            change("int f(int n, const char *b = 0);", &wider, true).unwrap(),
            "int f(long n, const char *b = 0);"
        );
        assert_eq!(
            change("int f(int a, const char *b);", &[], false).unwrap(),
            "int f(void);"
        );
        assert_eq!(
            change("int f(int a, const char *b);", &[], true).unwrap(),
            "int f();"
        );
        assert!(change("int f();", &named, false).is_err());
        let after = [
            kept("int a", 0),
            kept("const char *b", 1),
            added("int c", "1"),
        ];
        assert!(change("int f(int a, const char *b = 0);", &after, true).is_err());
    }
}
