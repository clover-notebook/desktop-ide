//! Reads what a compiler writes with `-S`, for every processor and system.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use clover_profile::names;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Where a jump can go, with its number.
    Label { number: usize, is_loop: bool },
    Instruction {
        name: String,
        parts: String,
        /// Such as the text that is at an address.
        note: String,
        /// The line of the file that it comes from, counted from 1.
        source: Option<u32>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub lines: Vec<Line>,
    /// The first line of the file in it. Those of headers have none.
    pub source: Option<u32>,
}

impl Function {
    pub fn count(&self) -> usize {
        let is_instruction = |line: &&Line| matches!(line, Line::Instruction { .. });
        self.lines.iter().filter(is_instruction).count()
    }
}

enum Raw<'a> {
    Label(&'a str, bool),
    /// The number of the file and the line.
    Place(&'a str, u32),
    Instruction(&'a str, &'a str),
}

struct Block<'a> {
    label: &'a str,
    raw: Vec<Raw<'a>>,
}

/// Where the comment starts. Its sign depends on the processor.
fn comment(line: &str) -> usize {
    let mut is_text = false;
    let mut before = '\t';
    for (at, char) in line.char_indices() {
        match char {
            '"' if before != '\\' => is_text = !is_text,
            '#' | ';' | '/' | '@' if !is_text && before.is_whitespace() => {
                let rest = &line[at + 1..];
                let is_sign = match char {
                    '/' => rest.starts_with('/'),
                    // `#0.5` is a number on ARM, and `@` a comment only on older ones.
                    _ => rest.is_empty() || rest.starts_with([' ', '\t', '#']),
                };
                if is_sign {
                    return at;
                }
            }
            _ => {}
        }
        before = char;
    }
    line.len()
}

/// Labels that only the compiler knows.
fn is_inner(label: &str) -> bool {
    // On a Mac they have no dot, but there every name of a program begins with a line.
    let of_mac = [
        "LBB", "Lfunc_", "Ltmp", "Lloh", "LCPI", "LJTI", "LC", "ltmp", "Lset",
    ];
    let has_number = label.ends_with(|char: char| char.is_ascii_digit());
    label.starts_with(".L")
        || label.starts_with("l_.")
        || has_number && of_mac.iter().any(|start| label.starts_with(start))
        || label.bytes().all(|it| it.is_ascii_digit())
}

fn is_word(char: char) -> bool {
    char.is_alphanumeric() || matches!(char, '_' | '.' | '$' | '?')
}

/// Names of numbers that programs for Visual Studio share.
const NUMBERS: [&str; 3] = ["__real", "__xmm", "__ymm"];

/// Each word of an operand and what is between the words. Names in quotes are one word.
fn words(text: &str) -> Vec<&str> {
    let mut all = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if let Some((name, after)) = rest.strip_prefix('"').and_then(|it| it.split_once('"')) {
            all.push(name);
            rest = after;
            continue;
        }
        let is_other = |char: char| is_word(char) != is_word(first) || char == '"';
        let end = rest[first.len_utf8()..].find(is_other);
        let mut end = end.map_or(rest.len(), |end| end + first.len_utf8());
        if NUMBERS.contains(&&rest[..end]) && rest[end..].starts_with('@') {
            let after = &rest[end + 1..];
            end += 1 + after.find(|char| !is_word(char)).unwrap_or(after.len());
        }
        all.push(&rest[..end]);
        rest = &rest[end..];
    }
    all
}

/// What is in memory behind a label, as people would write it.
fn data(name: &str, value: &str, note: &str) -> Option<String> {
    match name {
        ".asciz" | ".string" | ".ascii" => {
            let text = value.trim_end_matches("\\000");
            let is_cut = text.chars().count() > 60;
            let short: String = text.chars().take(60).collect();
            Some(if is_cut {
                format!("{short}…\"")
            } else {
                text.to_owned()
            })
        }
        // Clang says which number it is: `# double 0.5`.
        ".quad" | ".long" | ".xword" | ".word" => {
            let number = note
                .trim()
                .strip_prefix("double ")
                .or(note.trim().strip_prefix("float "));
            number.map(|number| short_number(number.trim()))
        }
        _ => None,
    }
}

/// `0.5` for `0.50000000000000000`, and `1.0E+2` as `100`.
fn short_number(number: &str) -> String {
    match number.parse::<f64>() {
        Ok(value) if value.is_finite() => value.to_string(),
        _ => number.to_owned(),
    }
}

/// `file` is the one that the compiler got.
pub fn read(text: &str, file: &Path) -> Vec<Function> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut values: HashMap<&str, String> = HashMap::new();
    let mut own: HashSet<&str> = HashSet::new();
    let mut last_label = "";
    let mut is_for_debugger = false;
    for line in text.lines() {
        let at = comment(line);
        let note = line[at..].trim_start_matches(['#', ';', '/', '@']).trim();
        let mut code = line[..at].trim();
        if let Some(section) = code.strip_prefix(".section") {
            // On a Mac, its sums look like instructions.
            is_for_debugger = section.trim_start().starts_with("__DWARF");
        }
        if is_for_debugger {
            continue;
        }
        // A label can have something behind it in the same line.
        if let Some((label, rest)) = code.split_once(':')
            && !label.is_empty()
            && (label.chars().all(|char| is_word(char) || char == '@')
                || label.starts_with('"') && label.ends_with('"'))
        {
            let label = label.trim_matches('"');
            code = rest.trim();
            last_label = label;
            let is_loop = note.contains("Loop Header") || note.contains("Inner Loop");
            match blocks.last_mut() {
                Some(block) if is_inner(label) => block.raw.push(Raw::Label(label, is_loop)),
                _ => blocks.push(Block {
                    label,
                    raw: Vec::new(),
                }),
            }
        }
        if code.is_empty() {
            continue;
        }
        let (name, rest) = code.split_once(char::is_whitespace).unwrap_or((code, ""));
        let rest = rest.trim();
        if !name.starts_with('.') {
            if let Some(block) = blocks.last_mut() {
                block.raw.push(Raw::Instruction(name, rest));
            }
            continue;
        }
        match name {
            ".file" => {
                let number = rest.split_whitespace().next().unwrap_or_default();
                if names_file(rest, file) && number.bytes().all(|it| it.is_ascii_digit()) {
                    own.insert(number);
                }
            }
            ".loc" => {
                let mut parts = rest.split_whitespace();
                let place = parts
                    .next()
                    .zip(parts.next().and_then(|it| it.parse().ok()));
                if let (Some((number, line)), Some(block)) = (place, blocks.last_mut()) {
                    block.raw.push(Raw::Place(number, line));
                }
            }
            _ => {
                if let Some(value) = data(name, rest, note) {
                    values.entry(last_label).or_insert(value);
                }
            }
        }
    }
    let has_code = |block: &&Block| {
        let is_code = |raw: &Raw| matches!(raw, Raw::Instruction(..));
        block.raw.iter().any(is_code)
    };
    for block in &mut blocks {
        // The labels behind the code are those of texts and numbers.
        let is_code = |raw: &Raw| matches!(raw, Raw::Instruction(..));
        let end = block.raw.iter().rposition(is_code);
        block.raw.truncate(end.map_or(0, |end| end + 1));
    }
    let blocks = blocks.iter().filter(has_code);
    let mut functions: Vec<_> = blocks.map(|block| function(block, &values, &own)).collect();
    functions.sort_by_key(|it| (it.source.is_none(), it.source));
    functions
}

/// Whether the last text of a `.file` line is the name of this file.
fn names_file(line: &str, file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let last = line.split('"').skip(1).step_by(2).last();
    last.is_some_and(|last| last.rsplit(['/', '\\']).next() == Some(&name))
}

/// Leaves out what nobody writes in C++, such as how a list gets its memory.
fn short(name: &str) -> String {
    let mut name = name
        .replace("std::__1::", "std::")
        .replace("std::__cxx11::", "std::")
        .replace(" >", ">");
    for start in [
        ", std::allocator<",
        ", std::char_traits<",
        ", std::default_delete<",
    ] {
        while let Some(at) = name.find(start) {
            let inner = at + start.len();
            let mut open = 1;
            let end = name[inner..].find(|char| {
                open += i32::from(char == '<') - i32::from(char == '>');
                open == 0
            });
            let Some(end) = end else { break };
            name.replace_range(at..=inner + end, "");
        }
    }
    name.replace("std::basic_string<char>", "std::string")
        .replace("std::basic_string_view<char>", "std::string_view")
}

/// The name that people know, for one of the compiler.
fn known(name: &str) -> String {
    let name = name.strip_prefix("__imp_").unwrap_or(name);
    // Macs put one more line in front of every name.
    let inner = name.strip_prefix('_').filter(|rest| rest.starts_with("_Z"));
    let name = inner.unwrap_or(name);
    if name.starts_with("??_C@") {
        // The name of a text has the text in it, with signs that nobody can read.
        return "text".to_owned();
    }
    match name.starts_with("_Z") || name.starts_with('?') {
        true => short(&names::readable(name)),
        false => name.to_owned(),
    }
}

fn function(block: &Block, values: &HashMap<&str, String>, own: &HashSet<&str>) -> Function {
    // Only labels that something jumps to are worth a line.
    let labels = block.raw.iter().filter_map(|raw| match raw {
        Raw::Label(label, _) => Some(*label),
        _ => None,
    });
    let labels: HashSet<&str> = labels.collect();
    let mut wanted: HashSet<&str> = HashSet::new();
    for raw in &block.raw {
        if let Raw::Instruction(_, parts) = raw {
            wanted.extend(
                words(parts)
                    .into_iter()
                    .filter(|word| labels.contains(word)),
            );
        }
    }
    let shown = block.raw.iter().filter_map(|raw| match raw {
        Raw::Label(label, _) if wanted.contains(label) => Some(*label),
        _ => None,
    });
    let numbers: HashMap<&str, usize> = shown.zip(1..).collect();
    let mut lines = Vec::new();
    let mut source = None;
    for raw in &block.raw {
        match raw {
            Raw::Label(label, is_loop) => {
                if let Some(&number) = numbers.get(label) {
                    lines.push(Line::Label {
                        number,
                        is_loop: *is_loop,
                    });
                }
            }
            // What comes from a header belongs to the line before that uses it.
            Raw::Place(file, line) if own.contains(file) && *line > 0 => source = Some(*line),
            Raw::Place(..) => {}
            Raw::Instruction(name, parts) => {
                let mut note = String::new();
                let parts = words(parts).into_iter().map(|word| {
                    if let Some(number) = numbers.get(word) {
                        return format!("L{number}");
                    }
                    if let Some(value) = values.get(word) {
                        note.clone_from(value);
                    }
                    // `.L.str` and `.LC0` are only names of the compiler.
                    known(
                        word.strip_prefix(".L")
                            .unwrap_or(word)
                            .trim_start_matches('.'),
                    )
                });
                let parts: String = parts.collect();
                lines.push(Line::Instruction {
                    name: (*name).to_owned(),
                    // How a function of a library is found says nothing about this one.
                    parts: parts.replace('\t', " ").replace("@PLT", ""),
                    note,
                    source,
                });
            }
        }
    }
    // The first instructions can come from a header too.
    let first = lines.iter().find_map(|line| match line {
        Line::Instruction { source, .. } => *source,
        Line::Label { .. } => None,
    });
    for line in &mut lines {
        if let Line::Instruction { source, .. } = line {
            *source = source.or(first);
        }
    }
    let name = known(block.label);
    // Macs put a line in front of names from C too.
    let name = match block.label.strip_prefix('_') {
        Some(rest) if is_mac(block) => match rest.starts_with("_Z") {
            true => name,
            false => rest.to_owned(),
        },
        _ => name,
    };
    Function {
        name,
        lines,
        source: first,
    }
}

/// Only there, the labels of the compiler begin with an L and no dot.
fn is_mac(block: &Block) -> bool {
    block.raw.iter().any(|raw| match raw {
        Raw::Label(label, _) => label.starts_with('L'),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_as_people_write_them() {
        let list = "average(std::vector<double, std::allocator<double> > const&)";
        assert_eq!(short(list), "average(std::vector<double> const&)");
        let text =
            "f(std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> >)";
        assert_eq!(short(text), "f(std::string)");
        let nested =
            "g(std::map<int, a::B, std::less<int>, std::allocator<std::pair<int const, a::B> > >)";
        assert_eq!(short(nested), "g(std::map<int, a::B, std::less<int>>)");
        assert_eq!(short("operator<(A, B)"), "operator<(A, B)");
        assert_eq!(short("a::operator >(A, B)"), "a::operator>(A, B)");
    }

    const VISUAL_STUDIO: &str = r#"
	.globl	__real@4000000000000000         # -- Begin function ?twice@@YANAEBUTill@shop@@@Z
	.section	.rdata,"dr",discard,__real@4000000000000000
__real@4000000000000000:
	.quad	0x4000000000000000              # double 2
	.text
"?twice@@YANAEBUTill@shop@@@Z":         # @"?twice@@YANAEBUTill@shop@@@Z"
.Lfunc_begin1:
	.file	1 "C:/un été" "code.cpp"
	.loc	1 4 0 is_stmt 1                 # code.cpp:4:0
.seh_proc "?twice@@YANAEBUTill@shop@@@Z"
	lea	rcx, [rip + "??_C@_02DPKJAMEF@?$CFd?$AA@"]
	call	"?worth@Till@shop@@QEBANXZ"
	movsd	xmm1, qword ptr [rip + __real@4000000000000000] # xmm1 = [2.0E+0,0.0E+0]
	ret
	.section	.rdata,"dr",discard,"??_C@_02DPKJAMEF@?$CFd?$AA@"
"??_C@_02DPKJAMEF@?$CFd?$AA@":          # @"??_C@_02DPKJAMEF@?$CFd?$AA@"
	.asciz	"%d"
"#;

    #[test]
    fn reads_the_form_of_visual_studio() {
        let functions = read(VISUAL_STUDIO, Path::new("/x/code.cpp"));
        let names: Vec<_> = functions.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["twice(shop::Till const&)"]);
        let shown = functions[0].lines.iter().filter_map(|line| match line {
            Line::Instruction { parts, note, .. } => Some((parts.as_str(), note.as_str())),
            Line::Label { .. } => None,
        });
        let shown: Vec<_> = shown.collect();
        assert_eq!(shown[0], ("rcx, [rip + text]", "\"%d\""));
        assert_eq!(shown[1], ("shop::Till::worth() const", ""));
        assert_eq!(shown[2].1, "2");
        assert_eq!(shown.len(), 4);
    }

    const MAC: &str = r#"
	.globl	_half                           ; -- Begin function half
_half:                                  ; @half
Lfunc_begin0:
	.file	1 "/tmp/un été" "code.c"
	.loc	1 4 0                           ; code.c:4:0
	.cfi_startproc
; %bb.0:
	fmov	d1, #0.50000000
LBB0_1:                                 ; =>This Inner Loop Header: Depth=1
	.loc	1 5 31 prologue_end
	fmul	d0, d0, d1
	b.lt	LBB0_1
	adrp	x0, l_.str@PAGE
	ret
Lfunc_end0:
	.section	__TEXT,__cstring,cstring_literals
l_.str:                                 ; @.str
	.asciz	"a; b\n"
	.section	__DWARF,__debug_info,regular,debug
Lcu_begin0:
Lset0 = Ldebug_info_end0-Ldebug_info_start0 ; Length of Unit
	.long	Lset0
"#;

    #[test]
    fn reads_the_form_of_a_mac() {
        let functions = read(MAC, Path::new("/x/code.c"));
        assert_eq!(functions.len(), 1);
        let function = &functions[0];
        assert_eq!((function.name.as_str(), function.source), ("half", Some(4)));
        let one = |name: &str, parts: &str, note: &str, source| Line::Instruction {
            name: name.into(),
            parts: parts.into(),
            note: note.into(),
            source: Some(source),
        };
        let expected = [
            one("fmov", "d1, #0.50000000", "", 4),
            Line::Label {
                number: 1,
                is_loop: true,
            },
            one("fmul", "d0, d0, d1", "", 5),
            one("b.lt", "L1", "", 5),
            one("adrp", "x0, l_.str@PAGE", r#""a; b\n""#, 5),
            one("ret", "", "", 5),
        ];
        assert_eq!(function.lines, expected);
    }

    #[test]
    fn a_function_can_begin_with_an_l() {
        for name in ["List", "L2norm", "LAP", "l_x", "L2"] {
            assert!(!is_inner(name), "{name}");
        }
        for name in [".LBB0_1", "LBB0_12", "Ltmp3", "Lfunc_end1", ".L3", "Lloh1"] {
            assert!(is_inner(name), "{name}");
        }
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!(data(".quad", "0x3f", " double 0.5").as_deref(), Some("0.5"));
        assert_eq!(short_number("1.0E+2"), "100");
        assert_eq!(data(".quad", "0x3f", ""), None);
    }
}
