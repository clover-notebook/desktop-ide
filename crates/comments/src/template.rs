//! Starts a comment for Doxygen from the function below it.

use std::ops::Range;

/// What a comment above a function has to say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Function {
    /// Those of a template.
    pub types: Vec<String>,
    pub parameters: Vec<String>,
    pub returns: bool,
}

/// Reads the function that starts at the beginning of `code`, finished or not. Anything
/// else is `None`.
pub fn read(code: &str) -> Option<Function> {
    let mut rest = after_attributes(code);
    let mut found = Function::default();
    while let Some(after) = rest.strip_prefix("template") {
        let inside = after.trim_start().strip_prefix('<')?;
        let end = end_of(inside, '>')?;
        let types = parts(&inside[..end]);
        found.types.extend(types.into_iter().filter_map(name_of));
        rest = after_attributes(&inside[end + 1..]);
    }
    let open = rest.find(['(', ';', '{', '=', '}', '#'])?;
    let mut open = open;
    if let Some(at) = rest[..open.min(rest.len())].find("operator") {
        // The sign of an operator can be one of these.
        let sign = at + "operator".len();
        let signs = rest[sign..].trim_start();
        let from = if signs.starts_with("()") {
            sign + 2
        } else {
            sign
        };
        open = from + rest[from..].find('(')?;
        if signs.starts_with("()") {
            open = sign + rest[sign..].match_indices('(').nth(1)?.0;
        }
    }
    if !rest[open..].starts_with('(') {
        return None;
    }
    let before = rest[..open].trim_end();
    let is_name = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | ':' | '~');
    let kind = match before.find("operator") {
        Some(at) => before[..at].trim_end_matches(is_name),
        None => before.trim_end_matches(is_name),
    };
    if before.is_empty() || (kind.len() == before.len() && !before.contains("operator")) {
        return None;
    }
    let inside = &rest[open + 1..];
    let end = end_of(inside, ')')?;
    let all = parts(&inside[..end]);
    found.parameters = all.into_iter().filter_map(name_of).collect();
    let after = inside[end + 1..].trim_start();
    // `auto f() -> int`, and constructors, which have no type at all.
    let words = kind.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'));
    let extra = [
        "",
        "static",
        "extern",
        "inline",
        "virtual",
        "explicit",
        "constexpr",
        "consteval",
        "friend",
        "void",
        "_Noreturn",
        "noreturn",
        "C",
    ];
    let has_type = kind.contains('*') || words.into_iter().any(|word| !extra.contains(&word));
    found.returns = has_type && !after.starts_with("-> void");
    Some(found)
}

fn after_attributes(code: &str) -> &str {
    let mut code = code.trim_start();
    while let Some(inside) = code.strip_prefix("[[") {
        let Some((_, rest)) = inside.split_once("]]") else {
            break;
        };
        code = rest.trim_start();
    }
    code
}

/// The place of the bracket that closes what is already open.
fn end_of(text: &str, close: char) -> Option<usize> {
    let mut depth = 0;
    for (at, letter) in text.char_indices() {
        if letter == close && depth == 0 {
            return Some(at);
        }
        match letter {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ';' => return None,
            _ => {}
        }
    }
    None
}

/// What is between the commas.
fn parts(text: &str) -> Vec<&str> {
    let mut all = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (at, letter) in text.char_indices() {
        match letter {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                all.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    all.push(&text[start..]);
    all
}

/// The name of a parameter, or `None` where it has none.
fn name_of(parameter: &str) -> Option<String> {
    let parameter = parameter.split('=').next()?.trim();
    let is_name = |letter: char| letter.is_alphanumeric() || letter == '_';
    // A pointer to a function has its name in brackets: `int (*compare)(int, int)`.
    let shown = match parameter.split_once("(*") {
        Some((_, inside)) => inside.split([')', '[']).next()?,
        None => parameter.split('[').next()?,
    };
    let shown = shown.trim_end();
    let start = shown.trim_end_matches(is_name).len();
    let name = &shown[start..];
    let before = shown[..start].trim();
    let is_alone = before.is_empty() && !parameter.contains("(*");
    let is_type = [
        "int", "char", "short", "long", "float", "double", "unsigned", "signed", "bool", "void",
        "const", "typename", "class", "auto",
    ];
    let qualifies = [
        "const", "volatile", "struct", "union", "enum", "unsigned", "signed",
    ];
    let is_only_type = is_type.contains(&name) || qualifies.contains(&before);
    (!name.is_empty() && !is_alone && !is_only_type).then(|| name.to_owned())
}

/// How the comments of a file are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// `@` or `\`.
    pub sign: char,
    /// `/**` with a star in each line, or `///`.
    pub is_block: bool,
    /// Whether the first sentence has a command of its own.
    pub has_brief: bool,
}

impl Style {
    /// The one that a text already has.
    pub fn of(text: &str) -> Self {
        let has = |sign: &str| text.matches(&format!("{sign}param")).count();
        let lines = |start: &str| {
            let lines = text.lines().map(str::trim_start);
            lines.filter(|line| line.starts_with(start)).count()
        };
        Self {
            sign: if has("\\") > has("@") { '\\' } else { '@' },
            is_block: lines("///") <= lines("/**"),
            has_brief: text.contains("@brief") || text.contains("\\brief"),
        }
    }
}

/// The comment as a snippet, whose places Tab goes through. Its lines start at the
/// column of the function, which the one who inserts it adds.
pub fn snippet(function: &Function, style: Style) -> String {
    let mut place = 0;
    let mut next = |words: &str| {
        place += 1;
        format!("${{{place}:{words}}}")
    };
    let sign = match style.sign {
        '\\' => "\\\\".to_owned(),
        sign => sign.to_string(),
    };
    let brief = match style.has_brief {
        true => format!("{sign}brief "),
        false => String::new(),
    };
    let mut lines = vec![brief + &next("What it does")];
    let has_more =
        !function.types.is_empty() || !function.parameters.is_empty() || function.returns;
    if has_more {
        lines.push(String::new());
    }
    for name in &function.types {
        lines.push(format!("{sign}tparam {name} {}", next("what it is")));
    }
    for name in &function.parameters {
        lines.push(format!("{sign}param {name} {}", next("what it is")));
    }
    if function.returns {
        lines.push(format!("{sign}return {}", next("what comes back")));
    }
    let start = if style.is_block { " *" } else { "///" };
    let lines = lines.into_iter().map(|line| match line.is_empty() {
        true => start.to_owned(),
        false => format!("{start} {line}"),
    });
    let lines = lines.collect::<Vec<_>>().join("\n");
    match style.is_block {
        true => format!("/**\n{lines}\n */"),
        false => lines,
    }
}

/// What Enter writes instead of a new line, as a snippet for the place of the range. Its
/// lines are where the line of the cursor starts.
pub fn on_enter(text: &str, cursor: usize) -> Option<(Range<usize>, String)> {
    let start = text[..cursor].rfind('\n').map_or(0, |at| at + 1);
    let end = text[cursor..]
        .find('\n')
        .map_or(text.len(), |at| cursor + at);
    let line = text[start..cursor].trim();
    if !line.starts_with(['/', '*']) {
        return None;
    }
    let rest = text[cursor..end].trim();
    let first = start + (text[start..cursor].len() - text[start..cursor].trim_start().len());
    let below = text.get(end + 1..).unwrap_or_default();
    // The spaces between two words don't start the next line.
    let after = &text[cursor..end];
    let here = cursor..cursor + (after.len() - after.trim_start_matches([' ', '\t']).len());
    let is_line = |line: &str| {
        let line = line.trim_start();
        (line.starts_with("///") && !line.starts_with("////")) || line.starts_with("//!")
    };
    if is_line(line) {
        let above = text[..start].lines().next_back().unwrap_or_default();
        let is_first = !is_line(above) && !below.lines().next().is_some_and(is_line);
        if line.len() > 3 {
            return Some((here, format!("\n{} $0", &line[..3])));
        }
        let function = read(below).filter(|_| is_first && rest.is_empty())?;
        let style = Style {
            is_block: false,
            ..Style::of(text)
        };
        return Some((first..end, snippet(&function, style)));
    }
    let open = text[..cursor].rfind("/*")?;
    if text[open + 2..cursor].contains("*/") {
        return None;
    }
    let is_start = open == first;
    let is_ours = line.starts_with("/**") || line.starts_with("/*!");
    // Others write comments without a star in each line.
    if is_start && !is_ours {
        return None;
    }
    let goes_on = below.trim_start().starts_with('*');
    if is_start && line.len() == 3 && matches!(rest, "" | "*/") && !goes_on {
        let style = Style {
            is_block: true,
            ..Style::of(text)
        };
        let new = match read(below) {
            Some(function) => snippet(&function, style),
            None => "/**\n * $0\n */".to_owned(),
        };
        return Some((first..end, format!("{line}{}", &new[3..])));
    }
    let gap = if is_start { " " } else { "" };
    Some((here, format!("\n{gap}* $0")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(code: &str) -> String {
        let Some(found) = read(code) else {
            return "none".to_owned();
        };
        let mut all = found
            .types
            .iter()
            .map(|it| format!("<{it}>"))
            .collect::<Vec<_>>();
        all.extend(found.parameters);
        if found.returns {
            all.push("->".to_owned());
        }
        all.join(" ")
    }

    #[test]
    fn reads_functions() {
        for (code, expected) in [
            ("int add(int a, int b);", "a b ->"),
            ("void clear(void) {", ""),
            (
                "static void draw(const struct Ship *ship, float at[2][3])\n{",
                "ship at",
            ),
            (
                "char *join(const char *const *parts, size_t count) {",
                "parts count ->",
            ),
            (
                "void sort(int *all, int (*compare)(const void *, const void *));",
                "all compare",
            ),
            ("int printf(const char *format, ...);", "format ->"),
            ("int add(int, unsigned long, struct Ship);", "->"),
            ("void *get(void);", "->"),
            (
                "template <typename T, int N = 3>\nT sum(const std::array<T, N> &all) {",
                "<T> <N> all ->",
            ),
            (
                "std::map<int, int> count(std::pair<int, int> from = {1, 2}, int b = f(1, 2));",
                "from b ->",
            ),
            ("explicit Ship(std::string name) : name(name) {", "name"),
            ("Ship::~Ship() {", ""),
            ("[[nodiscard]] bool empty() const;", "->"),
            ("bool operator==(const Ship &other) const;", "other ->"),
            ("int operator()(int a) const;", "a ->"),
            ("virtual void move(double x, double y) = 0;", "x y"),
            ("auto size() -> int;", "->"),
            ("struct Ship {", "none"),
            ("int count = 0;", "none"),
            ("#define A(b) b", "none"),
            ("int all[] = {f(1)};", "none"),
            ("", "none"),
            ("int add(int a,", "none"),
        ] {
            assert_eq!(told(code), expected, "{code}");
        }
    }

    fn enter(marked: &str) -> Option<String> {
        let cursor = marked.find('¦').unwrap();
        let text = marked.replace('¦', "");
        let (range, new) = on_enter(&text, cursor)?;
        Some(format!(
            "{}{new}{}",
            &text[..range.start],
            &text[range.end..]
        ))
    }

    #[test]
    fn goes_on_after_enter() {
        for (code, expected) in [
            (
                "/**¦\nvoid f(int a);",
                "/**\n * ${1:What it does}\n *\n * @param a ${2:what it is}\n */\nvoid f(int a);",
            ),
            ("/*!¦*/\nint a;", "/*!\n * $0\n */\nint a;"),
            (
                "///¦\nvoid f(void);",
                "/// ${1:What it does}\nvoid f(void);",
            ),
            ("/// One¦\n", "/// One\n/// $0\n"),
            ("/**\n * One¦ two\n */", "/**\n * One\n* $0two\n */"),
            ("/** One¦\n */", "/** One\n * $0\n */"),
        ] {
            assert_eq!(enter(code).as_deref(), Some(expected), "{code}");
        }
        for code in [
            "a¦",
            "// One¦",
            "////¦\nvoid f(void);",
            "///¦\nint a;",
            "/* One¦\n */",
            "/** One. */¦\nvoid f(void);",
            "/* a */\n*p = 1;¦",
            "*p = 1;¦",
        ] {
            assert_eq!(enter(code), None, "{code}");
        }
    }

    #[test]
    fn writes_like_the_file() {
        let function = read("int add(int a, int b);").unwrap();
        assert_eq!(
            snippet(&function, Style::of("")),
            "/**
 * ${1:What it does}
 *
 * @param a ${2:what it is}
 * @param b ${3:what it is}
 * @return ${4:what comes back}
 */"
        );
        let brief = Style::of("/** @brief A */");
        assert!(snippet(&function, brief).contains(" * @brief ${1:What it does}"));
        let style = Style::of("/// A\n/// \\param b c\n");
        let nothing = read("void f(void);").unwrap();
        assert_eq!(snippet(&nothing, style), "/// ${1:What it does}");
        assert!(snippet(&function, style).contains("\n/// \\\\param a "));
    }
}
