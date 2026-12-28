//! The text of a snippet: `$1` or `${1:text}` is a place to fill in, `$0` the last one,
//! `${1|one,two|}` a choice, and `$TM_FILENAME` something that the editor knows.

use std::collections::HashMap;
use std::iter::Peekable;
use std::ops::Range;
use std::str::Chars;

use regex::{Captures, Regex, RegexBuilder};

/// Snippets inside of snippets. Nobody writes more, and a file can be anyone's.
const DEEPEST: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Text(String),
    Stop {
        number: u32,
        inside: Vec<Part>,
    },
    Variable {
        name: String,
        otherwise: Vec<Part>,
        change: Option<Change>,
    },
}

/// `/regex/format/options` after the name of a variable.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    pattern: String,
    format: String,
    options: String,
}

/// What the editor knows at the place of a snippet.
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// One step to the right, such as four spaces.
    pub step: String,
    /// The spaces before the line where the snippet goes.
    pub indent: String,
    pub selection: String,
    pub variables: HashMap<&'static str, String>,
}

/// A snippet as it goes into the text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Expansion {
    pub text: String,
    /// The places to fill in, in their order. The same place can be in the text
    /// several times. The last one is where the cursor stays.
    pub stops: Vec<Vec<Range<usize>>>,
}

pub fn expand(body: &str, context: &Context) -> Expansion {
    let mut letters = body.chars().peekable();
    let parts = read(&mut letters, None, 0);
    let mut writer = Writer {
        context,
        text: String::new(),
        stops: HashMap::new(),
        texts: HashMap::new(),
        open: Vec::new(),
    };
    writer.learn(&parts);
    writer.write(&parts, true);
    let Writer {
        text, mut stops, ..
    } = writer;
    let last = stops
        .remove(&0)
        .unwrap_or_else(|| std::iter::once(text.len()..text.len()).collect());
    let mut stops: Vec<_> = stops.into_iter().collect();
    stops.sort_by_key(|(number, _)| *number);
    let stops = stops.into_iter().map(|(_, ranges)| ranges);
    Expansion {
        stops: stops.chain([last]).collect(),
        text,
    }
}

/// A snippet that writes this code again. `step` is how the code is indented, which can
/// differ where the snippet is used.
pub fn from_code(code: &str, step: &str) -> String {
    let code = code.trim_end().trim_start_matches(['\n', '\r']);
    let lines = code.lines().filter(|line| !line.trim().is_empty());
    let space = |line: &str| line.len() - line.trim_start().len();
    // A selection often starts in the middle of its first line.
    let shared = match code.starts_with([' ', '\t']) {
        true => lines.map(space).min(),
        false => lines.skip(1).map(space).min(),
    };
    let shared = shared.unwrap_or(0);
    let mut written = Vec::new();
    for (index, line) in code.lines().enumerate() {
        let is_moved = index > 0 || code.starts_with([' ', '\t']);
        let mut rest = match is_moved {
            true => &line[shared.min(space(line))..],
            false => line,
        };
        let mut steps = 0;
        while let Some(after) = rest.strip_prefix(step).filter(|_| !step.is_empty()) {
            (rest, steps) = (after, steps + 1);
        }
        // A brace only means something inside of a place.
        let rest = rest.replace('\\', "\\\\").replace('$', "\\$");
        written.push("\t".repeat(steps) + &rest);
    }
    written.join("\n")
}

/// Text that means itself in a snippet.
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        if "\\$}".contains(letter) {
            escaped.push('\\');
        }
        escaped.push(letter);
    }
    escaped
}

type Letters<'a> = Peekable<Chars<'a>>;

/// Reads up to the end or up to `end`, which it takes too.
fn read(letters: &mut Letters, end: Option<char>, depth: usize) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => match letters.peek() {
                Some('\\' | '$' | '}') => text.extend(letters.next()),
                _ => text.push('\\'),
            },
            _ if Some(letter) == end => break,
            '$' => {
                let before = letters.clone();
                match read_dollar(letters, depth) {
                    Some(part) => {
                        if !text.is_empty() {
                            parts.push(Part::Text(std::mem::take(&mut text)));
                        }
                        parts.push(part);
                    }
                    None => {
                        *letters = before;
                        text.push('$');
                    }
                }
            }
            letter => text.push(letter),
        }
    }
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    parts
}

/// What comes after a `$`. Nothing if it is only a dollar.
fn read_dollar(letters: &mut Letters, depth: usize) -> Option<Part> {
    if letters.next_if_eq(&'{').is_none() {
        let word = read_word(letters)?;
        return Some(match word.parse() {
            Ok(number) => Part::Stop {
                number,
                inside: Vec::new(),
            },
            Err(_) => Part::Variable {
                name: word,
                otherwise: Vec::new(),
                change: None,
            },
        });
    }
    if depth == DEEPEST {
        return None;
    }
    let word = read_word(letters)?;
    let number = word.parse::<u32>().ok();
    let mut inside = Vec::new();
    let mut change = None;
    match letters.next()? {
        '}' => {}
        ':' => inside = read(letters, Some('}'), depth + 1),
        '|' if number.is_some() => inside = vec![Part::Text(read_choice(letters)?)],
        '/' => change = Some(read_change(letters)?),
        _ => return None,
    }
    Some(match number {
        // What it changes is only known once the place is filled in.
        Some(number) => Part::Stop { number, inside },
        None => Part::Variable {
            name: word,
            otherwise: inside,
            change,
        },
    })
}

/// A number or a name. A number ends before letters.
fn read_word(letters: &mut Letters) -> Option<String> {
    let is_number = letters.peek()?.is_ascii_digit();
    let mut word = String::new();
    while let Some(letter) = letters.next_if(|letter| {
        letter.is_ascii_digit() || (!is_number && (letter.is_ascii_alphabetic() || *letter == '_'))
    }) {
        word.push(letter);
    }
    (!word.is_empty()).then_some(word)
}

/// The first of several values.
fn read_choice(letters: &mut Letters) -> Option<String> {
    let mut first = String::new();
    let mut is_first = true;
    loop {
        match letters.next()? {
            '\\' => {
                let letter = letters.next()?;
                if is_first {
                    first.push(letter);
                }
            }
            ',' => is_first = false,
            '|' => {
                letters.next_if_eq(&'}')?;
                return Some(first);
            }
            letter if is_first => first.push(letter),
            _ => {}
        }
    }
}

fn read_change(letters: &mut Letters) -> Option<Change> {
    let mut part = |end: char| {
        let mut text = String::new();
        let mut depth = 0;
        loop {
            match letters.next()? {
                '\\' if letters.peek() == Some(&'/') => text.extend(letters.next()),
                '\\' => {
                    text.push('\\');
                    text.extend(letters.next());
                }
                letter if letter == end && depth == 0 => return Some(text),
                letter => {
                    // `${1:/upcase}` has a slash of its own.
                    match letter {
                        '{' if text.ends_with('$') => depth += 1,
                        '}' if depth > 0 => depth -= 1,
                        _ => {}
                    }
                    text.push(letter);
                }
            }
        }
    };
    Some(Change {
        pattern: part('/')?,
        format: part('/')?,
        options: part('}')?,
    })
}

impl Change {
    fn apply(&self, text: &str) -> String {
        let pattern = RegexBuilder::new(&self.pattern)
            .case_insensitive(self.options.contains('i'))
            .multi_line(self.options.contains('m'))
            .dot_matches_new_line(self.options.contains('s'))
            .size_limit(1 << 20)
            .build();
        // Some patterns of JavaScript don't exist here.
        let Ok(pattern) = pattern else {
            return text.to_owned();
        };
        let most = usize::from(!self.options.contains('g'));
        let new = |found: &Captures| format(&self.format, found);
        pattern.replacen(text, most, new).into_owned()
    }
}

/// `$1`, `${1:/upcase}`, `${1:+yes}`, `${1:-no}` and `${1:?yes:no}` in what replaces a
/// match.
fn format(format: &str, found: &Captures) -> String {
    let place = Regex::new(
        r"\$(?:(\d+)|\{(\d+)(?::(?:/(\w+)|\+((?:\\.|[^\\}])*)|\?((?:\\.|[^\\:])*):((?:\\.|[^\\}])*)|-?((?:\\.|[^\\}])*)))?\})|\\(.)",
    );
    let place = place.expect("this pattern is right");
    let plain = |text: &str| text.replace("\\}", "}").replace("\\:", ":");
    let new = place.replace_all(format, |part: &Captures| {
        if let Some(escaped) = part.get(8) {
            return match escaped.as_str() {
                "n" => "\n".to_owned(),
                "t" => "\t".to_owned(),
                other => other.to_owned(),
            };
        }
        let number = part.get(1).or(part.get(2));
        let number = number.and_then(|number| number.as_str().parse().ok());
        let text = number.and_then(|number| found.get(number));
        let text = text.map(|text| text.as_str()).unwrap_or_default();
        let given = |at: usize| part.get(at).map(|given| plain(given.as_str()));
        if let Some(way) = part.get(3) {
            return with_case(text, way.as_str());
        }
        if let Some(yes) = given(4) {
            return if text.is_empty() { String::new() } else { yes };
        }
        if let (Some(yes), Some(no)) = (given(5), given(6)) {
            return if text.is_empty() { no } else { yes };
        }
        match given(7) {
            Some(no) if text.is_empty() => no,
            _ => text.to_owned(),
        }
    });
    new.into_owned()
}

fn with_case(text: &str, way: &str) -> String {
    let capital = |word: &str| {
        let mut letters = word.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        first.chain(letters).collect::<String>()
    };
    let words = || {
        text.split(|letter: char| !letter.is_alphanumeric())
            .filter(|word| !word.is_empty())
    };
    match way {
        "upcase" => text.to_uppercase(),
        "downcase" => text.to_lowercase(),
        "capitalize" => capital(text),
        "pascalcase" => words().map(capital).collect(),
        "camelcase" => {
            let mut words = words();
            let first = words.next().unwrap_or_default().to_lowercase();
            first + &words.map(capital).collect::<String>()
        }
        _ => text.to_owned(),
    }
}

struct Writer<'a> {
    context: &'a Context,
    text: String,
    stops: HashMap<u32, Vec<Range<usize>>>,
    /// What is written at a place, also where only its number is.
    texts: HashMap<u32, Vec<Part>>,
    /// The places around the one that is being written.
    open: Vec<u32>,
}

impl Writer<'_> {
    fn learn(&mut self, parts: &[Part]) {
        for part in parts {
            match part {
                Part::Stop { number, inside } if !inside.is_empty() => {
                    self.texts.entry(*number).or_insert_with(|| inside.clone());
                    self.learn(inside);
                }
                Part::Variable { otherwise, .. } => self.learn(otherwise),
                _ => {}
            }
        }
    }

    /// `counts` is off for copies, whose inner places are not for filling in.
    fn write(&mut self, parts: &[Part], counts: bool) {
        for part in parts {
            match part {
                Part::Text(text) => self.push(text),
                Part::Stop { number, inside } => {
                    let start = self.text.len();
                    if !self.open.contains(number) {
                        self.open.push(*number);
                        if inside.is_empty() {
                            let copy = self.texts.get(number).cloned().unwrap_or_default();
                            self.write(&copy, false);
                        } else {
                            self.write(inside, counts);
                        }
                        self.open.pop();
                    }
                    if counts {
                        let place = start..self.text.len();
                        self.stops.entry(*number).or_default().push(place);
                    }
                }
                Part::Variable {
                    name,
                    otherwise,
                    change,
                } => match self.value(name) {
                    Some(value) => {
                        let value = change.as_ref().map_or(value.clone(), |it| it.apply(&value));
                        self.push_value(&value);
                    }
                    None if otherwise.is_empty() => {}
                    None => self.write(otherwise, counts),
                },
            }
        }
    }

    /// Text of the snippet, with the indentation of the place where it goes.
    fn push(&mut self, text: &str) {
        for letter in text.chars() {
            match letter {
                '\n' => {
                    self.text.push('\n');
                    self.text.push_str(&self.context.indent);
                }
                '\t' => self.text.push_str(&self.context.step),
                '\r' => {}
                letter => self.text.push(letter),
            }
        }
    }

    /// Code of the person. All its lines start where its first one does.
    fn push_value(&mut self, value: &str) {
        let line = self.text.rsplit('\n').next().unwrap_or_default();
        let own = line.len() - line.trim_start().len();
        // Before the first line break, the indentation is already in the editor.
        let around = if self.text.contains('\n') {
            line[..own].to_owned()
        } else {
            self.context.indent.clone() + &line[..own]
        };
        for (index, line) in value.split('\n').enumerate() {
            if index > 0 {
                self.text.push('\n');
                if !line.trim().is_empty() {
                    self.text.push_str(&around);
                }
            }
            self.text.push_str(line);
        }
    }

    fn value(&self, name: &str) -> Option<String> {
        let value = match name {
            "TM_SELECTED_TEXT" | "SELECTION" => {
                without_indent(&self.context.selection, &self.context.indent)
            }
            name => self.context.variables.get(name)?.clone(),
        };
        Some(value).filter(|value| !value.is_empty())
    }
}

/// Lines of a selection, moved to the left as far as its first one.
fn without_indent(text: &str, indent: &str) -> String {
    let lines = text.split('\n').map(|line| {
        let same = line
            .bytes()
            .zip(indent.bytes())
            .take_while(|(own, other)| own == other)
            .count();
        &line[same..]
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context {
            step: "    ".into(),
            ..Context::default()
        }
    }

    fn text(body: &str) -> String {
        expand(body, &context()).text
    }

    #[test]
    fn finds_the_places() {
        let found = expand(
            "for (int ${1:i} = 0; $1 < ${2:n}; $1++) {\n\t$0\n}",
            &context(),
        );
        assert_eq!(found.text, "for (int i = 0; i < n; i++) {\n    \n}");
        assert_eq!(
            found.stops,
            [vec![9..10, 16..17, 23..24], vec![20..21], vec![34..34]]
        );
        // Without a last place, the cursor goes to the end.
        assert_eq!(expand("a$1b", &context()).stops, [vec![1..1], vec![2..2]]);
        // The text of a place can come after its number.
        let found = expand("$1 ${1:x}", &context());
        assert_eq!(found.text, "x x");
        assert_eq!(found.stops[0], [0..1, 2..3]);
    }

    #[test]
    fn places_can_be_inside_of_others() {
        let found = expand("f(${1:a, ${2:b}})$1", &context());
        assert_eq!(found.text, "f(a, b)a, b");
        assert_eq!(found.stops, [vec![2..6, 7..11], vec![5..6], vec![11..11]]);
        // One that has itself inside must not go on forever.
        assert_eq!(text("${1:a$1}"), "a");
        assert_eq!(text("${1:a$2}${2:b$1}"), "abba");
        let deep = "${1:".repeat(100_000);
        assert!(expand(&deep, &context()).text.len() <= deep.len());
    }

    #[test]
    fn keeps_what_is_no_place() {
        assert_eq!(text("\\$1 costs $ and \\\\ \\n"), "$1 costs $ and \\ \\n");
        assert_eq!(text("${1:{\\}}"), "{}");
        assert_eq!(text("${"), "${");
        assert_eq!(text("${1"), "${1");
        assert_eq!(text("${1|a"), "${1|a");
        assert_eq!(text("$1st"), "st");
        for code in ["a $b } \\ ${1:c}", "\\\\"] {
            assert_eq!(text(&escape(code)), code);
        }
    }

    #[test]
    fn takes_the_first_choice() {
        let found = expand("${1|int,long|} x;", &context());
        assert_eq!(found.text, "int x;");
        assert_eq!(found.stops[0], [0..3]);
        assert_eq!(text("${1|a\\,b,c|}"), "a,b");
    }

    #[test]
    fn knows_variables() {
        let mut context = context();
        context.variables.insert("TM_FILENAME", "my-boat.h".into());
        let text = |body: &str| expand(body, &context).text;
        assert_eq!(text("// $TM_FILENAME"), "// my-boat.h");
        assert_eq!(text("${TM_AUTHOR:nobody}"), "nobody");
        assert_eq!(text("${TM_AUTHOR}"), "");
        assert_eq!(text("${TM_FILENAME/[^a-z]/_/g}"), "my_boat_h",);
        assert_eq!(text("${TM_FILENAME/(.*)\\.h/${1:/upcase}_H/}"), "MY-BOAT_H");
        assert_eq!(text("${TM_FILENAME/(.*)\\..*/${1:/pascalcase}/}"), "MyBoat");
        assert_eq!(text("${TM_FILENAME/(x)?.*/${1:?yes:no}/}"), "no");
        assert_eq!(text("${TM_FILENAME/(x)?.*/${1:-none}/}"), "none");
        assert_eq!(text("${TM_FILENAME/(m).*/${1:+some}/}"), "some");
        assert_eq!(text("${TM_FILENAME/(?=wrong)/a/}"), "my-boat.h");
    }

    #[test]
    fn keeps_the_indentation() {
        let mut context = context();
        context.indent = "  ".into();
        assert_eq!(
            expand("if ($1) {\n\t$0\n}", &context).text,
            "if () {\n      \n  }"
        );
        context.selection = "a();\n  if (b)\n    c();\n\n  d();".into();
        assert_eq!(
            expand("while (x) {\n\t$TM_SELECTED_TEXT\n}", &context).text,
            "while (x) {\n      a();\n      if (b)\n        c();\n\n      d();\n  }"
        );
        assert_eq!(
            expand("$SELECTION", &context).text,
            "a();\n  if (b)\n    c();\n\n  d();"
        );
    }

    #[test]
    fn makes_a_snippet_of_code() {
        assert_eq!(
            from_code("if (a) {\n        puts(\"$1\");\n    }\n", "    "),
            "if (a) {\n\tputs(\"\\$1\");\n}"
        );
        assert_eq!(
            from_code("    a();\n\n      b();", "    "),
            "a();\n\n  b();"
        );
        assert_eq!(from_code("", "    "), "");
    }
}
