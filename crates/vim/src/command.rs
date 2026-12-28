//! Reading the keys of one command, such as `"a2d3w`.

use crate::Shape;
use crate::key::{Key, write};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub register: Option<char>,
    pub count: Option<usize>,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Move(Motion),
    /// An operator over a motion. `v`, `V` or `<C-v>` between them forces a shape.
    Operate(&'static str, Option<Shape>, Motion),
    /// An operator twice, such as `dd`, for whole lines.
    Lines(&'static str),
    /// An operator on what is selected.
    Selected(&'static str),
    Act(&'static str, Option<char>),
}

/// A motion or a text object by its keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Motion {
    pub name: &'static str,
    /// After `f`, `'` and others like them.
    pub letter: Option<char>,
    /// What `/` looks for.
    pub text: Option<String>,
}

impl Motion {
    pub fn named(name: &'static str) -> Self {
        Motion {
            name,
            letter: None,
            text: None,
        }
    }
}

pub enum Parsed {
    More,
    Unknown,
    /// Text is needed first, after `:`, `/` or `?`.
    Prompt(char),
    Command(Command),
}

const OPERATORS: &[&str] = &[
    "d", "c", "y", ">", "<lt>", "=", "g~", "gu", "gU", "g?", "gc", "gq", "gw",
];

const MOTIONS: &[&str] = &[
    "h", "l", "j", "k", "<Left>", "<Right>", "<Down>", "<Up>", "<BS>", " ", "<C-h>", "<C-j>",
    "<C-n>", "<C-p>", "+", "-", "<CR>", "_", "0", "^", "$", "|", "<Home>", "<End>", "g0", "g^",
    "g$", "g_", "gj", "gk", "gm", "gM", "go", "w", "b", "e", "ge", "W", "B", "E", "gE", ";", ",",
    "n", "N", "*", "#", "g*", "g#", "%", "G", "gg", "H", "M", "L", "{", "}", "(", ")", "[[", "]]",
    "[]", "][", "[(", "[{", "])", "]}", "gn", "gN",
];

const MOTIONS_WITH_LETTER: &[&str] = &["f", "F", "t", "T", "'", "`", "g'", "g`"];

const OBJECTS: &[&str] = &[
    "iw", "aw", "iW", "aW", "ip", "ap", "is", "as", "i(", "a(", "i)", "a)", "ib", "ab", "i{", "a{",
    "i}", "a}", "iB", "aB", "i[", "a[", "i]", "a]", "i<lt>", "a<lt>", "i>", "a>", "i\"", "a\"",
    "i'", "a'", "i`", "a`", "ia", "aa",
];

const ACTIONS: &[&str] = &[
    "x",
    "X",
    "<Del>",
    "D",
    "C",
    "Y",
    "s",
    "S",
    "i",
    "<Insert>",
    "I",
    "a",
    "A",
    "o",
    "O",
    "gi",
    "gI",
    "R",
    "~",
    "J",
    "gJ",
    "p",
    "P",
    "gp",
    "gP",
    "]p",
    "[p",
    "u",
    "U",
    "<C-r>",
    ".",
    "@@",
    "@:",
    "Q",
    "v",
    "V",
    "<C-v>",
    "gv",
    "&",
    "g&",
    "ZZ",
    "ZQ",
    "zz",
    "zt",
    "zb",
    "z<CR>",
    "z.",
    "z-",
    "<C-d>",
    "<C-u>",
    "<C-f>",
    "<C-b>",
    "<C-e>",
    "<C-y>",
    "<PageDown>",
    "<PageUp>",
    "<C-o>",
    "<C-i>",
    "<Tab>",
    "g;",
    "g,",
    "gd",
    "gD",
    "gf",
    "gr",
    "gh",
    "K",
    "<C-]>",
    "<C-t>",
    "gt",
    "gT",
    "<C-a>",
    "<C-x>",
    "za",
    "zo",
    "zc",
    "zO",
    "zC",
    "zA",
    "zR",
    "zM",
    "]c",
    "[c",
    "]d",
    "[d",
    "<C-g>",
    "<C-^>",
];

const ACTIONS_WITH_LETTER: &[&str] = &["r", "m", "@", "<C-w>"];

const SELECTED: &[&str] = &[
    "x",
    "X",
    "<Del>",
    "D",
    "C",
    "Y",
    "s",
    "S",
    "R",
    "I",
    "A",
    "~",
    "u",
    "U",
    "J",
    "gJ",
    "p",
    "P",
    "gp",
    "gP",
    "o",
    "O",
    "v",
    "V",
    "<C-v>",
    "gv",
    "zz",
    "zt",
    "zb",
    "z<CR>",
    "z.",
    "z-",
    "<C-d>",
    "<C-u>",
    "<C-f>",
    "<C-b>",
    "<C-e>",
    "<C-y>",
    "<PageDown>",
    "<PageUp>",
    "<C-c>",
    "<C-a>",
    "<C-x>",
    "g<C-a>",
    "g<C-x>",
    "gd",
    "K",
    "gh",
    "za",
    "zo",
    "zc",
    "zR",
    "zM",
    "gr",
];

/// The commands that `.` repeats.
pub fn is_change(command: &Command) -> bool {
    match &command.what {
        What::Move(_) => false,
        What::Operate(name, ..) | What::Lines(name) | What::Selected(name) => *name != "y",
        What::Act(name, _) => [
            "x", "X", "<Del>", "D", "C", "s", "S", "i", "<Insert>", "I", "a", "A", "o", "O", "gi",
            "gI", "R", "~", "J", "gJ", "p", "P", "gp", "gP", "]p", "[p", "r", "<C-a>", "<C-x>",
            "g<C-a>", "g<C-x>", "&", "u", "U",
        ]
        .contains(name),
    }
}

enum Found {
    Name(&'static str, usize),
    More,
    None,
}

fn look_up(names: &[&'static str], keys: &[Key]) -> Found {
    for used in 1..=keys.len() {
        let typed = write(&keys[..used]);
        if let Some(name) = names.iter().find(|name| **name == typed) {
            return Found::Name(name, used);
        }
        if !names.iter().any(|name| name.starts_with(&typed)) {
            return Found::None;
        }
    }
    Found::More
}

/// Reads as far as the keys go. `typed` is the text of a prompt that was answered.
pub fn parse(keys: &[Key], typed: Option<&str>, is_visual: bool, is_recording: bool) -> Parsed {
    let mut rest = keys;
    let mut command = Command {
        register: None,
        count: None,
        what: What::Act("", None),
    };
    if let Some(early) = prefix(&mut rest, &mut command) {
        return early;
    }
    let done = |command: Command, what: What| Parsed::Command(Command { what, ..command });
    let mut is_known = false;
    match look_up(OPERATORS, rest) {
        Found::Name(name, _) if is_visual => return done(command, What::Selected(name)),
        Found::Name(name, used) => return operator(name, &rest[used..], typed, command),
        Found::More => is_known = true,
        Found::None => {}
    }
    if rest == [Key::Char(':')] {
        return Parsed::Prompt(':');
    }
    if rest == [Key::Char('q')] && is_recording {
        return done(command, What::Act("q", None));
    }
    let with_letter = |rest: &[Key], name: &'static str, used: usize| match rest.get(used) {
        None => Err(Parsed::More),
        Some(key) => as_letter(*key)
            .ok_or(Parsed::Unknown)
            .map(|letter| (name, letter)),
    };
    let letters: Vec<_> = ACTIONS_WITH_LETTER.iter().copied().chain(["q"]).collect();
    let actions = if is_visual { SELECTED } else { ACTIONS };
    match look_up(actions, rest) {
        Found::Name(name, _) => return done(command, What::Act(name, None)),
        Found::More => is_known = true,
        Found::None => {}
    }
    match look_up(&letters, rest) {
        Found::Name(name, used) => {
            return match with_letter(rest, name, used) {
                Ok((name, letter)) => done(command, What::Act(name, Some(letter))),
                Err(early) => early,
            };
        }
        Found::More => is_known = true,
        Found::None => {}
    }
    match motion(rest, typed, is_visual) {
        Ok(motion) => done(command, What::Move(motion)),
        Err(Parsed::Unknown) if is_known => Parsed::More,
        Err(early) => early,
    }
}

/// Registers and counts, which can come in any order.
fn prefix(rest: &mut &[Key], command: &mut Command) -> Option<Parsed> {
    let mut count: Option<usize> = None;
    loop {
        match rest {
            [] => return Some(Parsed::More),
            [Key::Char('"')] => return Some(Parsed::More),
            [Key::Char('"'), Key::Char(name), after @ ..] => {
                if !crate::registers::is_name(*name) {
                    return Some(Parsed::Unknown);
                }
                command.register = Some(*name);
                *rest = after;
            }
            [Key::Char(digit @ '0'..='9'), after @ ..] if *digit != '0' || count.is_some() => {
                let more = count.unwrap_or(0) * 10 + (*digit as usize - '0' as usize);
                count = Some(more.min(99_999));
                *rest = after;
            }
            _ => break,
        }
    }
    command.count = match (command.count, count) {
        (Some(first), Some(second)) => Some(first.saturating_mul(second).min(99_999)),
        (first, second) => first.or(second),
    };
    None
}

fn operator(name: &'static str, keys: &[Key], typed: Option<&str>, mut command: Command) -> Parsed {
    let mut rest = keys;
    let mut force = None;
    loop {
        if let Some(early) = prefix(&mut rest, &mut command) {
            return early;
        }
        force = match rest[0] {
            Key::Char('v') => Some(Shape::Char),
            Key::Char('V') => Some(Shape::Line),
            Key::Ctrl('v') => Some(Shape::Block),
            _ => break,
        };
        rest = &rest[1..];
    }
    // `dd`, and for longer ones either `guu` or `gugu`.
    let sign = crate::key::read(name);
    if rest == sign || rest[0] == sign[sign.len() - 1] {
        return Parsed::Command(Command {
            what: What::Lines(name),
            ..command
        });
    }
    let could_be_twice = sign.len() > 1 && rest == &sign[..1];
    match motion(rest, typed, true) {
        Ok(motion) => Parsed::Command(Command {
            what: What::Operate(name, force, motion),
            ..command
        }),
        Err(Parsed::Unknown) if could_be_twice => Parsed::More,
        Err(early) => early,
    }
}

fn motion(rest: &[Key], typed: Option<&str>, has_objects: bool) -> Result<Motion, Parsed> {
    if let [Key::Char(sign @ ('/' | '?'))] = rest {
        let name = if *sign == '/' { "/" } else { "?" };
        return match typed {
            Some(text) => Ok(Motion {
                text: Some(text.to_owned()),
                ..Motion::named(name)
            }),
            None => Err(Parsed::Prompt(*sign)),
        };
    }
    let mut is_known = false;
    for (names, has_letter) in [
        (MOTIONS, false),
        (OBJECTS, false),
        (MOTIONS_WITH_LETTER, true),
    ] {
        if names == OBJECTS && !has_objects {
            continue;
        }
        match look_up(names, rest) {
            Found::Name(name, _) if !has_letter => return Ok(Motion::named(name)),
            Found::Name(name, used) => {
                let letter = rest.get(used).ok_or(Parsed::More)?;
                let letter = as_letter(*letter).ok_or(Parsed::Unknown)?;
                return Ok(Motion {
                    letter: Some(letter),
                    ..Motion::named(name)
                });
            }
            Found::More => is_known = true,
            Found::None => {}
        }
    }
    Err(if is_known {
        Parsed::More
    } else {
        Parsed::Unknown
    })
}

fn as_letter(key: Key) -> Option<char> {
    match key {
        Key::Char(letter) | Key::Ctrl(letter) => Some(letter),
        Key::Enter => Some('\n'),
        Key::Tab => Some('\t'),
        Key::Left => Some('h'),
        Key::Down => Some('j'),
        Key::Up => Some('k'),
        Key::Right => Some('l'),
        _ => None,
    }
}
